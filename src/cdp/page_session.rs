//! One Chrome page session. Commands are serialized, but load events can precede replies.

use std::fs;
use std::io;
use std::net::TcpStream;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
use serde::Serialize;
use serde_json::{Value, json};
use tungstenite::{Message, WebSocket, client::client_with_config, protocol::WebSocketConfig};

use super::ChromeGuard;

/// Maximum wait for headless Chrome to publish `DevToolsActivePort` and accept a WebSocket.
const ATTACH_TIMEOUT: Duration = Duration::from_secs(10);
/// Socket write timeout for outgoing CDP commands.
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);
/// Maximum wait for Chrome's initial `about:blank` page target to appear.
const INITIAL_PAGE_TIMEOUT: Duration = Duration::from_secs(5);
/// Maximum wait for `Page.loadEventFired` after `Page.navigate`.
const NAVIGATE_TIMEOUT: Duration = Duration::from_secs(15);
/// Maximum wait for a single CDP command reply.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(20);
/// Sleep interval between readiness polls while Chrome starts up.
const POLL_INTERVAL: Duration = Duration::from_millis(50);

#[derive(Serialize)]
struct CdpRequest<'a> {
    id: u64,
    method: &'a str,
    params: &'a Value,
    #[serde(rename = "sessionId", skip_serializing_if = "Option::is_none")]
    session_id: Option<&'a str>,
}

pub(super) struct PageSession {
    socket: WebSocket<TcpStream>,
    next_id: u64,
    session_id: Option<String>,
    navigation: NavigationState,
}

#[derive(Default)]
struct NavigationState {
    loaded: bool,
    committed_loaders: Vec<(String, String)>,
}

impl NavigationState {
    /// Track top-level navigation commits and load events while discarding subframe chatter.
    fn record_page_event(&mut self, msg: &Value) {
        match msg["method"].as_str() {
            Some("Page.frameNavigated") => {
                let frame = &msg["params"]["frame"];
                if frame.get("parentId").is_none_or(Value::is_null)
                    && let (Some(frame_id), Some(loader_id)) = (
                        frame.get("id").and_then(Value::as_str),
                        frame.get("loaderId").and_then(Value::as_str),
                    )
                {
                    self.committed_loaders
                        .push((frame_id.to_owned(), loader_id.to_owned()));
                    self.loaded = false;
                }
            }
            Some("Page.loadEventFired") => {
                self.loaded = true;
            }
            _ => {}
        }
    }

    fn is_loaded(&self, url: &str, nav: &Value) -> Result<bool> {
        let Some(frame_id) = nav
            .get("frameId")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        else {
            bail!("xpv cdp Page.navigate to {url} returned no frameId");
        };
        let Some(loader_id) = nav
            .get("loaderId")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        else {
            return Ok(true);
        };
        // A load event has no loader ID. It belongs only to the latest top-level commit.
        match self
            .committed_loaders
            .iter()
            .rev()
            .position(|(f, l)| f == frame_id && l == loader_id)
        {
            None => Ok(false),
            Some(0) => Ok(self.loaded),
            Some(_) => bail!("xpv cdp navigation to {url} was superseded before loading"),
        }
    }
}

impl PageSession {
    /// Chrome writes the browser WebSocket path below the ephemeral port.
    pub(super) fn attach(guard: &mut ChromeGuard) -> Result<Self> {
        let endpoint = guard.profile_dir.path().join("DevToolsActivePort");
        let deadline = Instant::now() + ATTACH_TIMEOUT;
        let mut last_connect_err = None;
        loop {
            if let Some(status) = guard.child.try_wait()? {
                bail!(
                    "xpv cdp headless Chrome exited early with status {status}. If sandboxing is unavailable in a trusted environment, set XPV_CHROME_NO_SANDBOX=1"
                );
            }
            if let Ok(contents) = fs::read_to_string(&endpoint)
                && let Some((port, path)) = contents.split_once('\n')
                && let Ok(port) = port.trim().parse::<u16>()
                && path.starts_with("/devtools/browser/")
            {
                match Self::connect(port, path.trim()) {
                    Ok(session) => return Ok(session),
                    Err(err) => last_connect_err = Some(err),
                }
            }
            if Instant::now() >= deadline {
                if let Some(err) = last_connect_err {
                    return Err(err.context("xpv cdp timed out attaching to Chrome DevTools"));
                }
                bail!("xpv cdp timed out waiting for {}", endpoint.display());
            }
            std::thread::sleep(POLL_INTERVAL);
        }
    }

    fn connect(port: u16, path: &str) -> Result<Self> {
        let stream = TcpStream::connect(("127.0.0.1", port))?;
        stream.set_read_timeout(Some(COMMAND_TIMEOUT))?;
        stream.set_write_timeout(Some(WRITE_TIMEOUT))?;
        // A single screenshot or DOM report can span many WebSocket frames.
        let config = WebSocketConfig::default()
            .max_frame_size(Some(256 << 20))
            .max_message_size(Some(256 << 20));
        let url = format!("ws://127.0.0.1:{port}{path}");
        let (socket, _) = client_with_config(url, stream, Some(config))
            .context("xpv cdp browser WebSocket handshake failed")?;
        let mut browser = Self {
            socket,
            next_id: 1,
            session_id: None,
            navigation: NavigationState::default(),
        };
        let page = browser.initial_page()?;
        let attached = browser.call(
            "Target.attachToTarget",
            &json!({
                "targetId": page["targetId"], "flatten": true
            }),
        )?;
        browser.session_id = Some(
            attached["sessionId"]
                .as_str()
                .context("xpv cdp missing page session ID")?
                .to_owned(),
        );
        Ok(browser)
    }

    // Chrome can publish DevToolsActivePort before the initial about:blank tab exists.
    fn initial_page(&mut self) -> Result<Value> {
        let deadline = Instant::now() + INITIAL_PAGE_TIMEOUT;
        loop {
            let mut targets = self.call("Target.getTargets", &json!({}))?;
            if let Some(page) = targets["targetInfos"]
                .as_array_mut()
                .and_then(|targets| targets.iter_mut().find(|t| t["type"] == "page"))
            {
                return Ok(page.take());
            }
            if Instant::now() >= deadline {
                bail!("xpv cdp timed out waiting for Chrome page target");
            }
            std::thread::sleep(POLL_INTERVAL);
        }
    }

    /// Retain only the events needed by navigation, even on pages with many subframes.
    fn receive(&mut self, deadline: Instant) -> Result<Value> {
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                bail!("xpv cdp timed out waiting for Chrome");
            }
            self.socket.get_ref().set_read_timeout(Some(remaining))?;
            match self.socket.read() {
                Ok(Message::Text(text)) => {
                    let msg: Value =
                        serde_json::from_str(&text).context("xpv cdp received invalid JSON")?;
                    if msg["sessionId"].as_str() == self.session_id.as_deref() {
                        self.navigation.record_page_event(&msg);
                        return Ok(msg);
                    }
                }
                Ok(Message::Close(_)) => bail!("xpv cdp WebSocket closed unexpectedly"),
                Ok(_) => {}
                Err(tungstenite::Error::Io(err)) if err.kind() == io::ErrorKind::Interrupted => {}
                Err(tungstenite::Error::Io(err))
                    if matches!(
                        err.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
                {
                    bail!("xpv cdp timed out waiting for Chrome");
                }
                Err(err) => return Err(err.into()),
            }
        }
    }

    /// Wait for the matching reply while accepting interleaved page events.
    pub(super) fn call(&mut self, method: &str, params: &Value) -> Result<Value> {
        let id = self.next_id;
        self.next_id += 1;
        let payload = serde_json::to_string(&CdpRequest {
            id,
            method,
            params,
            session_id: self.session_id.as_deref(),
        })
        .context("xpv cdp failed to serialize request")?;
        self.socket.send(Message::text(payload))?;
        let deadline = Instant::now() + COMMAND_TIMEOUT;
        loop {
            let mut msg = self
                .receive(deadline)
                .with_context(|| format!("xpv cdp waiting for {method}"))?;
            if msg["id"] == id {
                if let Some(err) = msg.get("error") {
                    bail!("xpv cdp {method} failed: {err}");
                }
                return Ok(msg["result"].take());
            }
        }
    }

    /// Navigates the page to `url`, ignoring stale `about:blank` load events and returning
    /// immediately for same-document navigations (where Chrome omits `loaderId`).
    pub(super) fn navigate(&mut self, url: &str) -> Result<()> {
        self.navigation = NavigationState::default();
        let nav = self.call("Page.navigate", &json!({ "url": url }))?;
        check_navigate_result(url, &nav)?;
        let deadline = Instant::now() + NAVIGATE_TIMEOUT;
        while !self.navigation.is_loaded(url, &nav)? {
            self.receive(deadline)
                .context("xpv cdp waiting for Page.loadEventFired")?;
        }
        Ok(())
    }
}

/// Validates a CDP `Page.navigate` response, rejecting Chrome error pages (`errorText`).
fn check_navigate_result(url: &str, nav: &Value) -> Result<()> {
    if let Some(error_text) = nav
        .get("errorText")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        bail!("xpv cdp navigation to {url} failed: {error_text}");
    }
    Ok(())
}

#[cfg(test)]
mod navigation_tests {
    use super::{NavigationState, check_navigate_result, json};

    #[test]
    fn navigation_error_text_boundary_table() {
        let url = "file:///tmp/chart.html";
        for (case, response, expected) in [
            ("absent", json!({"frameId":"1"}), None),
            ("empty", json!({"errorText":""}), None),
            ("null", json!({"errorText":null}), None),
            (
                "missing file",
                json!({"errorText":"net::ERR_FILE_NOT_FOUND"}),
                Some("net::ERR_FILE_NOT_FOUND"),
            ),
            (
                "connection refused",
                json!({"errorText":"net::ERR_CONNECTION_REFUSED"}),
                Some("net::ERR_CONNECTION_REFUSED"),
            ),
        ] {
            let result = check_navigate_result(url, &response);
            if let Some(reason) = expected {
                let error = result.expect_err(case).to_string();
                assert!(
                    error.contains(url) && error.contains(reason),
                    "{case}: {error}"
                );
            } else {
                result.expect(case);
            }
        }
    }

    #[test]
    fn navigation_completion_boundaries() {
        let commit = |frame| json!({"method":"Page.frameNavigated","params":{"frame":frame}});
        let blank = commit(json!({"id":"main","loaderId":"blank","url":"about:blank"}));
        let chart = commit(json!({"id":"main","loaderId":"chart"}));
        let child = commit(json!({"id":"child","loaderId":"other","parentId":"main"}));
        let load = json!({"method":"Page.loadEventFired"});
        let nav = json!({"frameId":"main","loaderId":"chart"});
        for (case, response, events, expected) in [
            (
                "same document",
                &json!({"frameId":"main"}),
                vec![],
                Some(true),
            ),
            ("no frame", &json!({}), vec![], None),
            ("stale load", &nav, vec![&blank, &load], Some(false)),
            (
                "new commit needs load",
                &nav,
                vec![&blank, &load, &chart],
                Some(false),
            ),
            ("events before reply", &nav, vec![&chart, &load], Some(true)),
            (
                "subframe does not reset",
                &nav,
                vec![&chart, &load, &child],
                Some(true),
            ),
            (
                "superseded before load",
                &nav,
                vec![&chart, &blank, &load],
                None,
            ),
        ] {
            let mut state = NavigationState::default();
            for event in events {
                state.record_page_event(event);
            }
            assert_eq!(
                state.is_loaded("file:///chart.html", response).ok(),
                expected,
                "{case}"
            );
        }
    }
}
