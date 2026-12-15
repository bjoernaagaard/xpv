//! One Chrome page session. Commands are serialized, but load events can precede replies.

use std::fs;
use std::net::TcpStream;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
use serde_json::{Value, json};
use tungstenite::{Message, WebSocket, client::client_with_config, protocol::WebSocketConfig};

use super::ChromeGuard;

const COMMAND_TIMEOUT: Duration = Duration::from_secs(20);

pub(super) struct PageSession {
    socket: WebSocket<TcpStream>,
    next_id: u64,
    session_id: Option<String>,
    loaded: bool,
}

impl PageSession {
    /// Chrome writes the browser WebSocket path below the ephemeral port.
    pub(super) fn attach(guard: &mut ChromeGuard) -> Result<Self> {
        let endpoint = guard.profile_dir.join("DevToolsActivePort");
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(status) = guard.child.try_wait()? {
                bail!("xpv cdp headless Chrome exited early with status {status}");
            }
            if let Ok(contents) = fs::read_to_string(&endpoint)
                && let Some((port, path)) = contents.split_once('\n')
                && let Ok(port) = port.trim().parse::<u16>()
                && path.starts_with("/devtools/browser/")
            {
                return Self::connect(port, path.trim());
            }
            if Instant::now() >= deadline {
                bail!("xpv cdp timed out waiting for {}", endpoint.display());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn connect(port: u16, path: &str) -> Result<Self> {
        let stream = TcpStream::connect(("127.0.0.1", port))?;
        stream.set_read_timeout(Some(COMMAND_TIMEOUT))?;
        stream.set_write_timeout(Some(Duration::from_secs(10)))?;
        // A single screenshot or DOM report can span many WebSocket frames.
        let config = WebSocketConfig::default()
            .max_frame_size(None)
            .max_message_size(None);
        let url = format!("ws://127.0.0.1:{port}{path}");
        let (socket, _) = client_with_config(url, stream, Some(config))
            .context("xpv cdp browser WebSocket handshake failed")?;
        let mut browser = Self {
            socket,
            next_id: 1,
            session_id: None,
            loaded: false,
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
        let deadline = Instant::now() + Duration::from_secs(5);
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
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Retain only the event needed by navigation, even on pages with many subframes.
    fn receive(&mut self, deadline: Instant) -> Result<Value> {
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                bail!("xpv cdp timed out waiting for Chrome");
            }
            self.socket.get_ref().set_read_timeout(Some(remaining))?;
            match self.socket.read()? {
                Message::Text(text) => {
                    let msg: Value =
                        serde_json::from_str(&text).context("xpv cdp received invalid JSON")?;
                    if msg["sessionId"].as_str() == self.session_id.as_deref() {
                        if msg["method"] == "Page.loadEventFired" {
                            self.loaded = true;
                        }
                        return Ok(msg);
                    }
                }
                Message::Close(_) => bail!("xpv cdp WebSocket closed unexpectedly"),
                _ => {}
            }
        }
    }

    /// Wait for the matching reply while accepting interleaved page events.
    pub(super) fn call(&mut self, method: &str, params: &Value) -> Result<Value> {
        let id = self.next_id;
        self.next_id += 1;
        let mut request = json!({ "id": id, "method": method, "params": params });
        if let Some(session) = &self.session_id {
            request["sessionId"] = json!(session);
        }
        self.socket.send(Message::text(request.to_string()))?;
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

    /// Ignore load events from the initial blank page.
    pub(super) fn navigate(&mut self, url: &str) -> Result<()> {
        self.loaded = false;
        let nav = self.call("Page.navigate", &json!({ "url": url }))?;
        super::check_navigate_result(url, &nav)?;
        let deadline = Instant::now() + Duration::from_secs(15);
        while !self.loaded {
            self.receive(deadline)
                .context("xpv cdp waiting for Page.loadEventFired")?;
        }
        Ok(())
    }
}
