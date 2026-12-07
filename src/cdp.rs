//! Minimal, zero-async, pure-Rust Chrome `DevTools` Protocol (CDP) client.
//!
//! Launches headless Chrome on an ephemeral localhost port, speaks HTTP/1.1 + RFC 6455
//! WebSocket directly over `std::net::TcpStream`, evaluates `probe.js`, and captures a PNG.

use std::fs;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result, anyhow, bail};
use base64::Engine as _;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::cli::Theme;

const PROBE_JS: &str = include_str!("probe.js");

/// Text element measured directly from the rendered DOM/SVG tree.
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
pub struct MeasuredText {
    pub selector: String,
    pub text: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub font_size_px: f64,
    pub color: String,
    pub background: String,
    pub rotation_deg: f64,
    pub is_svg: bool,
}

/// Distinct mark color extracted from rendered SVG geometry.
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
pub struct MeasuredColor {
    pub color: String,
    pub selector: String,
    pub area: f64,
}

/// Rendered HTML table metrics computed from live CSS styles.
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
pub struct MeasuredTable {
    pub selector: String,
    pub rows: usize,
    pub total_cells: usize,
    pub vertical_border_cells: usize,
    pub zebra_striping: bool,
    pub left_aligned_numbers: usize,
    pub total_numbers: usize,
    pub min_padding_px: f64,
    pub headers: Vec<String>,
}

/// Aggregate DOM, SVG, and table measurements returned by `probe.js`.
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
pub struct DomMetrics {
    pub viewport_width: u32,
    pub viewport_height: u32,
    pub scroll_width: u32,
    pub scroll_height: u32,
    pub svg_count: usize,
    pub canvas_count: usize,
    pub table_count: usize,
    pub mark_count: usize,
    pub content_area_ratio: f64,
    pub text_items: Vec<MeasuredText>,
    pub palette_colors: Vec<MeasuredColor>,
    pub tables: Vec<MeasuredTable>,
}

/// Full output of one headless Chrome inspection run.
#[derive(Debug)]
pub struct RenderResult {
    pub metrics: DomMetrics,
    pub png_bytes: Vec<u8>,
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
pub fn find_chrome() -> Result<PathBuf> {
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
        "no headless Chrome/Chromium binary found on PATH (checked: {}). Set XPV_CHROME to override.",
        candidates.join(", ")
    )
}

/// Renders `url` in headless Chrome at `(width, height)` under `theme`, runs `probe.js`,
/// and captures a PNG screenshot.
pub fn render_and_probe(url: &str, width: u32, height: u32, theme: Theme) -> Result<RenderResult> {
    let chrome = find_chrome()?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let profile_dir =
        std::env::temp_dir().join(format!("xpv-chrome-{}-{stamp}", std::process::id()));
    fs::create_dir_all(&profile_dir).with_context(|| {
        format!(
            "failed to create temp chrome profile {}",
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
        .with_context(|| format!("failed to launch headless Chrome at {}", chrome.display()))?;

    let _guard = ChromeGuard {
        child,
        profile_dir: profile_dir.clone(),
    };

    let port = wait_for_devtools_port(&profile_dir, Duration::from_secs(10))?;
    let ws_path = discover_page_ws_path(port, Duration::from_secs(5))?;
    let mut cdp = CdpSocket::connect(port, &ws_path)?;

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
    let scheme = match theme {
        Theme::Light => "light",
        Theme::Dark => "dark",
    };
    cdp.call(
        "Emulation.setEmulatedMedia",
        &json!({
            "features": [{"name": "prefers-color-scheme", "value": scheme}]
        }),
    )?;
    cdp.call("Page.navigate", &json!({ "url": url }))?;
    wait_for_ready(&mut cdp, Duration::from_secs(15))?;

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
        .ok_or_else(|| anyhow!("probe.js returned no value: {eval}"))?;
    let metrics: DomMetrics = serde_json::from_value(raw_value)
        .context("failed to deserialize DOM metrics from probe.js")?;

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
        .ok_or_else(|| anyhow!("Page.captureScreenshot missing base64 data"))?;
    let png_bytes = base64::engine::general_purpose::STANDARD
        .decode(b64)
        .context("failed to decode PNG screenshot from Chrome")?;

    Ok(RenderResult { metrics, png_bytes })
}

fn wait_for_devtools_port(profile_dir: &Path, timeout: Duration) -> Result<u16> {
    let active_port = profile_dir.join("DevToolsActivePort");
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Ok(content) = fs::read_to_string(&active_port)
            && let Some(first) = content.lines().next()
            && let Ok(port) = first.trim().parse::<u16>()
        {
            return Ok(port);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    bail!(
        "timed out waiting for Chrome DevToolsActivePort in {}",
        profile_dir.display()
    )
}

fn discover_page_ws_path(port: u16, timeout: Duration) -> Result<String> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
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
    bail!("timed out discovering Chrome page target on 127.0.0.1:{port}")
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
        return String::from_utf8(buf).context("non-UTF-8 HTTP body from Chrome");
    }
    let mut body = String::new();
    let _ = reader.read_to_string(&mut body);
    Ok(body)
}

fn wait_for_ready(cdp: &mut CdpSocket, timeout: Duration) -> Result<()> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        let res = cdp.call(
            "Runtime.evaluate",
            &json!({
                "expression": "document.readyState === 'complete' && window.location.href !== 'about:blank'",
                "returnByValue": true,
            }),
        )?;
        if res
            .get("result")
            .and_then(|r| r.get("value"))
            .and_then(Value::as_bool)
            == Some(true)
        {
            std::thread::sleep(Duration::from_millis(120));
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(60));
    }
    Ok(())
}

struct CdpSocket {
    stream: TcpStream,
    next_id: u64,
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
                bail!("Chrome DevTools WebSocket handshake header exceeded 16 KiB");
            }
        }
        let status = String::from_utf8_lossy(&header_buf);
        if !status.lines().next().unwrap_or_default().contains("101") {
            bail!(
                "Chrome DevTools WebSocket upgrade rejected: {}",
                status.lines().next().unwrap_or_default().trim()
            );
        }
        Ok(Self { stream, next_id: 1 })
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
                .with_context(|| format!("invalid JSON from CDP: {text}"))?;
            if msg.get("id").and_then(Value::as_u64) == Some(id) {
                if let Some(err) = msg.get("error") {
                    bail!("CDP {method} failed: {err}");
                }
                return Ok(msg.get("result").cloned().unwrap_or(Value::Null));
            }
        }
    }

    fn send_text_frame(&mut self, payload: &[u8]) -> Result<()> {
        let mask: [u8; 4] = [0x37, 0xfa, 0x21, 0x3d];
        let mut header = Vec::with_capacity(14);
        header.push(0x81);
        let len = payload.len();
        if len < 126 {
            header.push(0x80 | (len as u8));
        } else if u16::try_from(len).is_ok() {
            header.push(0x80 | 0x7e);
            header.extend_from_slice(&(len as u16).to_be_bytes());
        } else {
            header.push(0x80 | 0x7f);
            header.extend_from_slice(&(len as u64).to_be_bytes());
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
            let mut data = vec![0u8; usize::try_from(len).context("WebSocket frame too large")?];
            self.stream.read_exact(&mut data)?;
            if let Some(k) = mask_key {
                for (i, b) in data.iter_mut().enumerate() {
                    *b ^= k[i & 3];
                }
            }
            match opcode {
                0x8 => bail!("Chrome DevTools WebSocket closed unexpectedly"),
                0x9 => {
                    self.send_pong(&data)?;
                }
                0xA => {}
                _ => {
                    assembled.extend_from_slice(&data);
                    if fin {
                        return String::from_utf8(assembled)
                            .context("non-UTF-8 WebSocket frame from Chrome");
                    }
                }
            }
        }
    }

    fn send_pong(&mut self, payload: &[u8]) -> Result<()> {
        let mask: [u8; 4] = [0x11, 0x22, 0x33, 0x44];
        let mut frame = Vec::with_capacity(6 + payload.len());
        frame.push(0x8a);
        frame.push(0x80 | (payload.len().min(125) as u8));
        frame.extend_from_slice(&mask);
        for (i, b) in payload.iter().take(125).enumerate() {
            frame.push(b ^ mask[i & 3]);
        }
        self.stream.write_all(&frame)?;
        self.stream.flush()?;
        Ok(())
    }
}
