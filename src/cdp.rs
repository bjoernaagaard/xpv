//! Minimal, zero-async, pure-Rust Chrome `DevTools` Protocol (CDP) client.
//!
//! Launches headless Chrome on an ephemeral localhost port, speaks HTTP/1.1 + RFC 6455
//! WebSocket directly over `std::net::TcpStream`, evaluates `probe.js`, and captures a PNG.

use std::fs;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, anyhow, bail};
use base64::Engine as _;
use serde_json::{Value, json};

use crate::report::{DomMetrics, RenderTheme, unique_temp_path};

/// Installed before any page script: records every Vega `View` so canvas-rendered charts
/// can be re-rendered as SVG for inspection.
const HOOK_JS: &str = include_str!("probe_hook.js");
const PROBE_JS: &str = concat!(
    include_str!("probe_facts.js"),
    "\n",
    include_str!("probe.js")
);
/// Resolves once fonts are loaded and the DOM and resource list have been quiet for 500 ms
/// (charts drawn by async libraries such as vega-embed or `ECharts`), capped at 10 s.
const SETTLE_JS: &str = r"(async () => {
  if (document.fonts && document.fonts.ready) { await document.fonts.ready; }
  let last = performance.now();
  const obs = new MutationObserver(() => { last = performance.now(); });
  obs.observe(document.documentElement, { subtree: true, childList: true, attributes: true, characterData: true });
  let resources = performance.getEntriesByType('resource').length;
  const start = performance.now();
  while (performance.now() - start < 10000) {
    await new Promise((r) => setTimeout(r, 100));
    const now = performance.getEntriesByType('resource').length;
    if (now !== resources) { resources = now; last = performance.now(); }
    if (performance.now() - last >= 500) break;
  }
  obs.disconnect();
  await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
  return true;
})()";

/// Full output of one headless Chrome inspection run.
#[derive(Debug)]
pub(crate) struct RenderResult {
    pub(crate) metrics: DomMetrics,
    pub(crate) png_bytes: Vec<u8>,
}

struct ChromeGuard {
    child: Child,
    profile_dir: PathBuf,
}

impl Drop for ChromeGuard {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = fs::remove_dir_all(&self.profile_dir);
    }
}

/// Locates an installed Chrome/Chromium executable on the host.
pub(crate) fn find_chrome() -> Result<PathBuf> {
    if let Ok(explicit) = std::env::var("XPV_CHROME") {
        let path = PathBuf::from(&explicit);
        if path.exists() {
            return Ok(path);
        }
    }
    let candidates = [
        "chrome",
        "google-chrome",
        "google-chrome-stable",
        "chromium",
        "chromium-browser",
    ];
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            for name in candidates {
                let candidate = dir.join(name);
                if candidate.is_file() {
                    return Ok(candidate);
                }
            }
        }
    }
    bail!(
        "xpv cdp found no headless Chrome/Chromium binary on PATH (checked: {}). Set XPV_CHROME to override.",
        candidates.join(", ")
    )
}

/// Renders `url` in headless Chrome at `(width, height)` under `theme`, runs `probe.js`,
/// and captures a PNG screenshot.
pub(crate) fn render_and_probe(
    url: &str,
    width: u32,
    height: u32,
    theme: RenderTheme,
) -> Result<RenderResult> {
    let mut guard = launch_chrome(width, height)?;
    let port = wait_for_devtools_port(
        &mut guard.child,
        &guard.profile_dir,
        Duration::from_secs(10),
    )?;
    let ws_path = discover_page_ws_path(&mut guard.child, port, Duration::from_secs(5))?;
    let mut cdp = CdpSocket::connect(port, &ws_path)?;

    configure_and_navigate(&mut cdp, url, width, height, theme)?;
    let metrics = evaluate_dom_probe(&mut cdp)?;
    let png_bytes = capture_png_screenshot(&mut cdp)?;
    Ok(RenderResult { metrics, png_bytes })
}

fn launch_chrome(width: u32, height: u32) -> Result<ChromeGuard> {
    let chrome = find_chrome()?;
    let profile_dir = unique_temp_path("xpv-chrome", "");
    fs::create_dir_all(&profile_dir).with_context(|| {
        format!(
            "xpv cdp failed to create temp chrome profile {}",
            profile_dir.display()
        )
    })?;

    let child = Command::new(&chrome)
        .args([
            "--headless=new",
            "--disable-gpu",
            "--no-sandbox",
            "--disable-dev-shm-usage",
            "--hide-scrollbars",
            "--mute-audio",
            "--no-first-run",
            "--no-default-browser-check",
            "--remote-debugging-port=0",
            &format!("--window-size={width},{height}"),
            &format!("--user-data-dir={}", profile_dir.display()),
            "about:blank",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| {
            format!(
                "xpv cdp failed to launch headless Chrome at {}",
                chrome.display()
            )
        })?;

    Ok(ChromeGuard { child, profile_dir })
}

fn configure_and_navigate(
    cdp: &mut CdpSocket,
    url: &str,
    width: u32,
    height: u32,
    theme: RenderTheme,
) -> Result<()> {
    cdp.call("Page.enable", &json!({}))?;
    cdp.call(
        "Emulation.setDeviceMetricsOverride",
        &json!({
            "width": width,
            "height": height,
            "deviceScaleFactor": 1,
            "mobile": false,
        }),
    )?;
    cdp.call(
        "Emulation.setEmulatedMedia",
        &json!({
            "features": [{"name": "prefers-color-scheme", "value": theme.as_str()}]
        }),
    )?;
    cdp.call(
        "Page.addScriptToEvaluateOnNewDocument",
        &json!({ "source": HOOK_JS }),
    )?;
    let nav = cdp.call("Page.navigate", &json!({ "url": url }))?;
    check_navigate_result(url, &nav)?;
    cdp.wait_for_event("Page.loadEventFired", Duration::from_secs(15))?;
    cdp.call(
        "Runtime.evaluate",
        &json!({
            "expression": SETTLE_JS,
            "returnByValue": true,
            "awaitPromise": true,
        }),
    )?;
    Ok(())
}

/// Validates a CDP `Page.navigate` response, rejecting Chrome error pages (`errorText`).
pub(crate) fn check_navigate_result(url: &str, nav: &Value) -> Result<()> {
    if let Some(error_text) = nav
        .get("errorText")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        bail!("xpv cdp navigation to {url} failed: {error_text}");
    }
    Ok(())
}

fn evaluate_dom_probe(cdp: &mut CdpSocket) -> Result<DomMetrics> {
    let eval = cdp.call(
        "Runtime.evaluate",
        &json!({
            "expression": PROBE_JS,
            "returnByValue": true,
            "awaitPromise": true,
        }),
    )?;
    let raw_value = eval
        .get("result")
        .and_then(|r| r.get("value"))
        .cloned()
        .ok_or_else(|| anyhow!("xpv cdp probe.js returned no value: {eval}"))?;
    serde_json::from_value(raw_value).context("xpv cdp failed to deserialize DOM metrics")
}

fn capture_png_screenshot(cdp: &mut CdpSocket) -> Result<Vec<u8>> {
    let shot = cdp.call(
        "Page.captureScreenshot",
        &json!({
            "format": "png",
            "fromSurface": true,
        }),
    )?;
    let b64 = shot
        .get("data")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("xpv cdp Page.captureScreenshot missing base64 data"))?;
    base64::engine::general_purpose::STANDARD
        .decode(b64)
        .context("xpv cdp failed to decode PNG screenshot from Chrome")
}

fn ensure_chrome_alive(child: &mut Child) -> Result<()> {
    if let Some(status) = child.try_wait()? {
        bail!("xpv cdp headless Chrome exited early with status {status}");
    }
    Ok(())
}

fn wait_for_devtools_port(child: &mut Child, profile_dir: &Path, timeout: Duration) -> Result<u16> {
    let active_port = profile_dir.join("DevToolsActivePort");
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        ensure_chrome_alive(child)?;
        if let Ok(content) = fs::read_to_string(&active_port)
            && let Some(first) = content.lines().next()
            && let Ok(port) = first.trim().parse::<u16>()
        {
            return Ok(port);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    bail!(
        "xpv cdp timed out waiting for Chrome DevToolsActivePort in {}",
        profile_dir.display()
    )
}

fn discover_page_ws_path(child: &mut Child, port: u16, timeout: Duration) -> Result<String> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        ensure_chrome_alive(child)?;
        if let Ok(body) = http_get(port, "/json/list")
            && let Ok(targets) = serde_json::from_str::<Vec<Value>>(&body)
        {
            for target in targets {
                if target.get("type").and_then(Value::as_str) == Some("page")
                    && let Some(ws_url) = target.get("webSocketDebuggerUrl").and_then(Value::as_str)
                    && let Some(idx) = ws_url.find("/devtools/")
                {
                    return Ok(ws_url[idx..].to_string());
                }
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    bail!("xpv cdp timed out discovering Chrome page target on 127.0.0.1:{port}")
}

fn http_get(port: u16, path: &str) -> Result<String> {
    let mut stream = TcpStream::connect(("127.0.0.1", port))?;
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
    )?;
    stream.flush()?;
    let mut reader = BufReader::new(stream);
    let mut content_len: Option<usize> = None;
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line)?;
        if n == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((k, v)) = line.split_once(':')
            && k.trim().eq_ignore_ascii_case("content-length")
            && let Ok(parsed) = v.trim().parse::<usize>()
        {
            content_len = Some(parsed);
        }
    }
    if let Some(len) = content_len {
        let mut buf = vec![0u8; len];
        reader.read_exact(&mut buf)?;
        return String::from_utf8(buf).context("xpv cdp received non-UTF-8 HTTP body");
    }
    let mut body = String::new();
    reader
        .read_to_string(&mut body)
        .context("xpv cdp failed reading HTTP response body")?;
    Ok(body)
}

struct CdpSocket {
    stream: TcpStream,
    next_id: u64,
    pending_events: Vec<Value>,
}

impl CdpSocket {
    fn connect(port: u16, path: &str) -> Result<Self> {
        let mut stream = TcpStream::connect(("127.0.0.1", port))?;
        stream.set_read_timeout(Some(Duration::from_secs(20)))?;
        stream.set_write_timeout(Some(Duration::from_secs(10)))?;
        write!(
            stream,
            "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n"
        )?;
        stream.flush()?;

        let mut header_buf = Vec::new();
        let mut byte = [0u8; 1];
        while !header_buf.ends_with(b"\r\n\r\n") {
            stream.read_exact(&mut byte)?;
            header_buf.push(byte[0]);
            if header_buf.len() > 16_384 {
                bail!("xpv cdp WebSocket handshake header exceeded 16 KiB");
            }
        }
        let status = String::from_utf8_lossy(&header_buf);
        if !status.lines().next().unwrap_or_default().contains("101") {
            bail!(
                "xpv cdp WebSocket upgrade rejected: {}",
                status.lines().next().unwrap_or_default().trim()
            );
        }
        Ok(Self {
            stream,
            next_id: 1,
            pending_events: Vec::new(),
        })
    }

    fn call(&mut self, method: &str, params: &Value) -> Result<Value> {
        let id = self.next_id;
        self.next_id += 1;
        let payload = serde_json::to_vec(&json!({
            "id": id,
            "method": method,
            "params": params,
        }))?;
        self.send_text_frame(&payload)?;

        loop {
            let text = self.read_text_frame()?;
            let msg: Value = serde_json::from_str(&text)
                .with_context(|| format!("xpv cdp received invalid JSON: {text}"))?;
            if msg.get("id").and_then(Value::as_u64) == Some(id) {
                if let Some(err) = msg.get("error") {
                    bail!("xpv cdp {method} failed: {err}");
                }
                return Ok(msg.get("result").cloned().unwrap_or(Value::Null));
            }
            if msg.get("method").is_some() {
                self.pending_events.push(msg);
            }
        }
    }

    fn wait_for_event(&mut self, expected_method: &str, timeout: Duration) -> Result<()> {
        if let Some(pos) = self
            .pending_events
            .iter()
            .position(|ev| ev.get("method").and_then(Value::as_str) == Some(expected_method))
        {
            self.pending_events.remove(pos);
            return Ok(());
        }
        let deadline = Instant::now() + timeout;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                bail!("xpv cdp timed out waiting for event '{expected_method}'");
            }
            self.stream.set_read_timeout(Some(remaining))?;
            let text = self
                .read_text_frame()
                .with_context(|| format!("xpv cdp timed out waiting for '{expected_method}'"))?;
            let msg: Value = serde_json::from_str(&text)
                .with_context(|| format!("xpv cdp received invalid JSON: {text}"))?;
            if msg.get("method").and_then(Value::as_str) == Some(expected_method) {
                self.stream
                    .set_read_timeout(Some(Duration::from_secs(20)))?;
                return Ok(());
            }
            if msg.get("method").is_some() {
                self.pending_events.push(msg);
            }
        }
    }

    fn send_text_frame(&mut self, payload: &[u8]) -> Result<()> {
        let mask: [u8; 4] = [0x37, 0xfa, 0x21, 0x3d];
        let mut header = Vec::with_capacity(14);
        header.push(0x81);
        let len = payload.len();
        if let Ok(short) = u8::try_from(len)
            && short < 126
        {
            header.push(0x80 | short);
        } else if let Ok(med) = u16::try_from(len) {
            header.push(0x80 | 0x7e);
            header.extend_from_slice(&med.to_be_bytes());
        } else {
            let wide = u64::try_from(len).context("xpv cdp WebSocket frame length exceeds u64")?;
            header.push(0x80 | 0x7f);
            header.extend_from_slice(&wide.to_be_bytes());
        }
        header.extend_from_slice(&mask);
        let masked: Vec<u8> = payload
            .iter()
            .enumerate()
            .map(|(i, b)| b ^ mask[i & 3])
            .collect();
        self.stream.write_all(&header)?;
        self.stream.write_all(&masked)?;
        self.stream.flush()?;
        Ok(())
    }

    fn read_text_frame(&mut self) -> Result<String> {
        let mut assembled = Vec::new();
        loop {
            let (fin, opcode, data) = self.read_raw_frame()?;
            match opcode {
                0x8 => bail!("xpv cdp WebSocket closed unexpectedly"),
                0x9 => self.send_pong(&data)?,
                0xA => {}
                _ => {
                    assembled.extend_from_slice(&data);
                    if fin {
                        return String::from_utf8(assembled)
                            .context("xpv cdp received non-UTF-8 WebSocket frame");
                    }
                }
            }
        }
    }

    fn read_raw_frame(&mut self) -> Result<(bool, u8, Vec<u8>)> {
        let mut head = [0u8; 2];
        self.stream.read_exact(&mut head)?;
        let fin = (head[0] & 0x80) != 0;
        let opcode = head[0] & 0x0f;
        let masked = (head[1] & 0x80) != 0;
        let mut len = u64::from(head[1] & 0x7f);
        if len == 126 {
            let mut ext = [0u8; 2];
            self.stream.read_exact(&mut ext)?;
            len = u64::from(u16::from_be_bytes(ext));
        } else if len == 127 {
            let mut ext = [0u8; 8];
            self.stream.read_exact(&mut ext)?;
            len = u64::from_be_bytes(ext);
        }
        let mask_key = if masked {
            let mut k = [0u8; 4];
            self.stream.read_exact(&mut k)?;
            Some(k)
        } else {
            None
        };
        let mut data =
            vec![0u8; usize::try_from(len).context("xpv cdp WebSocket frame too large")?];
        self.stream.read_exact(&mut data)?;
        if let Some(k) = mask_key {
            for (i, b) in data.iter_mut().enumerate() {
                *b ^= k[i & 3];
            }
        }
        Ok((fin, opcode, data))
    }

    fn send_pong(&mut self, payload: &[u8]) -> Result<()> {
        let mask: [u8; 4] = [0x11, 0x22, 0x33, 0x44];
        let capped = &payload[..payload.len().min(125)];
        let len_byte =
            u8::try_from(capped.len()).context("xpv cdp pong payload length exceeds 125")?;
        let mut frame = Vec::with_capacity(6 + capped.len());
        frame.push(0x8a);
        frame.push(0x80 | len_byte);
        frame.extend_from_slice(&mask);
        for (i, b) in capped.iter().enumerate() {
            frame.push(b ^ mask[i & 3]);
        }
        self.stream.write_all(&frame)?;
        self.stream.flush()?;
        Ok(())
    }
}
