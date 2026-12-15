//! Headless Chrome rendering, DOM measurement and PNG capture.

mod page_session;
use page_session::PageSession;

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

use anyhow::{Context as _, Result, anyhow, bail};
use base64::Engine as _;
use serde_json::{Value, json};

use crate::probe_metrics::DomMetrics;
use crate::report::RenderTheme;

/// Installed before any page script: captures Vega `View` instances for SVG twin inspection
/// and records `Canvas2D`/`Path2D` draw calls for ESM-bundled canvas charting libraries.
const HOOK_JS: &str = include_str!("probe_hook.js");
const PROBE_JS: &str = concat!(
    "(async () => {\n",
    include_str!("probe_facts.js"),
    "\n",
    include_str!("probe.js"),
    "\nreturn measureDom();\n})()"
);
/// Resolves once fonts are loaded and the DOM, canvas, and resources have been quiet for 500 ms
/// (charts drawn by async libraries such as vega-embed or `ECharts`), capped at 10 s.
const SETTLE_JS: &str = r"(async () => {
  const deadline = performance.now() + 10000;
  const delay = (ms) => new Promise(resolve => setTimeout(resolve, Math.min(ms, Math.max(0, deadline - performance.now()))));
  if (document.fonts) await Promise.race([document.fonts.ready, delay(10000)]);
  let last = performance.now();
  const obs = new MutationObserver(() => { last = performance.now(); });
  obs.observe(document.documentElement, { subtree: true, childList: true, attributes: true, characterData: true });
  let resources = performance.getEntriesByType('resource').length;
  while (performance.now() < deadline) {
    await delay(100);
    const now = performance.getEntriesByType('resource').length;
    if (now !== resources) { resources = now; last = performance.now(); }
    const drawn = window.__xpvCanvasActivity?.drawAt ?? 0;
    if (performance.now() - Math.max(last, drawn) >= 500) break;
  }
  obs.disconnect();
  const animations = document.getAnimations().filter((a) =>
    a.playState === 'running' && Number.isFinite(a.effect?.getComputedTiming().endTime)
  );
  if (animations.length) {
    await Promise.race([
      Promise.allSettled(animations.map((a) => a.finished)),
      delay(1000),
    ]);
  }
  await Promise.race([
    new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))),
    delay(10000),
  ]);
  return true;
})()";

const CHROME_BINARIES: &[&str] = &[
    "chrome",
    "google-chrome",
    "google-chrome-stable",
    "chromium",
    "chromium-browser",
];

const MACOS_CHROME_BUNDLES: &[&str] = &[
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    "/Applications/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing",
    "/Applications/Chromium.app/Contents/MacOS/Chromium",
];

/// Full output of one headless Chrome inspection run.
#[derive(Debug)]
pub(crate) struct RenderResult {
    pub(crate) metrics: DomMetrics,
    pub(crate) png_bytes: Vec<u8>,
}

struct ChromeGuard {
    child: Child,
    profile_dir: tempfile::TempDir,
}

impl Drop for ChromeGuard {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Locates an installed Chrome/Chromium executable on the host.
pub(crate) fn find_chrome() -> Result<PathBuf> {
    if let Ok(explicit) = std::env::var("XPV_CHROME")
        && !explicit.trim().is_empty()
    {
        let path = PathBuf::from(&explicit);
        if path.is_file() {
            return Ok(path);
        }
        bail!(
            "xpv cdp XPV_CHROME does not point to an existing file: {}",
            path.display()
        );
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            for name in CHROME_BINARIES {
                let candidate = dir.join(name);
                if candidate.is_file() {
                    return Ok(candidate);
                }
            }
        }
    }
    if cfg!(target_os = "macos") {
        for bundle in MACOS_CHROME_BUNDLES {
            let candidate = PathBuf::from(bundle);
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    bail!(
        "xpv cdp found no headless Chrome/Chromium binary on PATH (checked: {}). Set XPV_CHROME to override.",
        CHROME_BINARIES.join(", ")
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
    let mut profile = tempfile::Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        profile.permissions(std::fs::Permissions::from_mode(0o700));
    }
    let profile_dir = profile
        .prefix("xpv-chrome-")
        .tempdir()
        .context("xpv cdp failed to create temporary Chrome profile")?;

    let mut command = Command::new(&chrome);
    if std::env::var_os("XPV_CHROME_NO_SANDBOX").is_some_and(|v| !v.is_empty() && v != "0") {
        command.arg("--no-sandbox");
    }
    let child = command
        .env_remove("XPV_MCP_AUTH_TOKEN")
        .args([
            "--headless=new",
            "--disable-gpu",
            "--disable-background-networking",
            "--disable-component-update",
            "--disable-sync",
            "--no-pings",
            "--disable-dev-shm-usage",
            "--hide-scrollbars",
            "--mute-audio",
            "--no-first-run",
            "--no-default-browser-check",
            "--remote-debugging-port=0",
            &format!("--window-size={width},{height}"),
            &format!("--user-data-dir={}", profile_dir.path().display()),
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
    evaluate_js(cdp, "settle script", SETTLE_JS)?;
    Ok(())
}

fn evaluate_js(cdp: &mut PageSession, label: &str, expression: &str) -> Result<Value> {
    let eval = cdp.call(
        "Runtime.evaluate",
        &json!({
            "expression": expression,
            "returnByValue": true,
            "awaitPromise": true,
        }),
    )?;
    if let Some(details) = eval.get("exceptionDetails") {
        let message = details
            .pointer("/exception/description")
            .or_else(|| details.get("text"))
            .and_then(Value::as_str)
            .unwrap_or("unknown JS exception");
        bail!("xpv cdp {label} threw JS exception: {message}");
    }
    Ok(eval)
}

fn evaluate_dom_probe(cdp: &mut PageSession) -> Result<DomMetrics> {
    let mut eval = evaluate_js(cdp, "probe.js", PROBE_JS)?;
    let Some(value) = eval.pointer_mut("/result/value").map(Value::take) else {
        bail!("xpv cdp probe.js returned no value: {eval}");
    };
    serde_json::from_value(value).context("xpv cdp failed to deserialize DOM metrics")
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
