//! Headless Chrome rendering, DOM measurement and PNG capture.

mod page_session;
use page_session::PageSession;

use std::fs;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

use anyhow::{Context as _, Result, anyhow, bail};
use base64::Engine as _;
use serde_json::{Value, json};

use crate::probe_metrics::DomMetrics;
use crate::report::RenderTheme;
use crate::target_io::unique_temp_path;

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
    let mut cdp = PageSession::attach(&mut guard)?;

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
    cdp: &mut PageSession,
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
    cdp.navigate(url)?;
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

fn evaluate_dom_probe(cdp: &mut PageSession) -> Result<DomMetrics> {
    let mut eval = cdp.call(
        "Runtime.evaluate",
        &json!({
            "expression": PROBE_JS,
            "returnByValue": true,
            "awaitPromise": true,
        }),
    )?;
    if eval.pointer("/result/value").is_none() {
        bail!("xpv cdp probe.js returned no value: {eval}");
    }
    serde_json::from_value(eval["result"]["value"].take())
        .context("xpv cdp failed to deserialize DOM metrics")
}

fn capture_png_screenshot(cdp: &mut PageSession) -> Result<Vec<u8>> {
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

#[cfg(test)]
mod navigation_tests {
    use super::{check_navigate_result, json};

    #[test]
    fn navigation_error_text_boundary_table() {
        let url = "file:///tmp/chart.html";
        for (case, response, expected) in [
            ("absent", json!({"frameId":"1"}), None),
            ("empty", json!({"errorText":""}), None),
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
}
