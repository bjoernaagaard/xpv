//! Prepare a local document, image, script, or HTTP URL for headless Chrome.

use std::borrow::Cow;
use std::fs;
use std::io::{Read, Write as _};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};

use crate::target_io::{TargetKind, is_http_url, read_inline_image};

const MAX_SCRIPT_OUTPUT: u64 = 64 * 1024 * 1024;
const MAX_EMBEDDED_IMAGE_BYTES: u64 = 20 * 1024 * 1024;

/// Maximum runtime for a `.py`/`.ts`/`.js`/`.mjs` harness subprocess before it is killed.
const SCRIPT_TIMEOUT: Duration = Duration::from_secs(30);
/// Poll interval while waiting for a harness subprocess to exit.
const SCRIPT_POLL_INTERVAL: Duration = Duration::from_millis(25);

/// WHATWG / Node `url.pathToFileURL` path percent-encode set (excluding `/`).
const FILE_URL_PATH_ENCODE_SET: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'[')
    .add(b'\\')
    .add(b']')
    .add(b'^')
    .add(b'`')
    .add(b'{')
    .add(b'|')
    .add(b'}')
    .add(b'~');

/// Encodes an absolute filesystem path as a WHATWG `file://` URL.
fn path_to_file_url(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let normalized: Cow<'_, str> = if (cfg!(windows) || !raw.starts_with('/')) && raw.contains('\\')
    {
        Cow::Owned(raw.replace('\\', "/"))
    } else {
        raw
    };
    let encoded = utf8_percent_encode(&normalized, FILE_URL_PATH_ENCODE_SET);
    let prefix = if normalized.starts_with('/') {
        "file://"
    } else {
        "file:///"
    };
    format!("{prefix}{encoded}")
}

/// Escapes HTML metacharacters before interpolating untrusted text into preview markup.
fn escape_html(raw: &str) -> String {
    let mut escaped = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            _ => escaped.push(ch),
        }
    }
    escaped
}

/// Resolved render target, cleaning up any temporary generated HTML on drop.
#[derive(Debug)]
pub(crate) struct PreparedTarget {
    pub(crate) url: String,
    _temp_file: Option<tempfile::NamedTempFile>,
}

const PY_RENDER_SHIM: &str = r#"
import contextlib, html, io, runpy, sys

path = sys.argv[1]
buf = io.StringIO()
with contextlib.redirect_stdout(buf):
    ns = runpy.run_path(path, run_name="__main__")
out = buf.getvalue()
low = out.lower()
if "<html" in low or "<!doctype" in low or "<svg" in low or "<table" in low:
    sys.stdout.write(out)
    sys.exit(0)

export_errors = []
for val in reversed(list(ns.values())):
    if isinstance(val, type):
        continue
    cls = type(val).__name__
    mod = getattr(type(val), "__module__", "")
    if hasattr(val, "to_html") and ("plotly" in mod or "altair" in mod or "styler" in cls.lower()):
        try:
            if "plotly" in mod:
                rendered = val.to_html(include_plotlyjs="cdn", config={"displayModeBar": False})
            elif "altair" in mod:
                rendered = val.to_html(embed_options={"actions": False})
            else:
                rendered = val.to_html()
            sys.stdout.write(rendered)
            sys.exit(0)
        except Exception as exc:
            export_errors.append(f"{mod}.{cls}.to_html() failed: {exc}")
    if hasattr(val, "as_raw_html"):
        try:
            sys.stdout.write(val.as_raw_html())
            sys.exit(0)
        except Exception as exc:
            export_errors.append(f"{mod}.{cls}.as_raw_html() failed: {exc}")

plt = sys.modules.get("matplotlib.pyplot")
if plt is not None:
    nums = plt.get_fignums()
    if nums:
        try:
            fig = plt.figure(nums[-1])
            svg = io.StringIO()
            fig.savefig(svg, format="svg", bbox_inches="tight")
            sys.stdout.write(
                f"<!doctype html><html><body style='margin:0;background:#fff'>{svg.getvalue()}</body></html>"
            )
            sys.exit(0)
        except Exception as exc:
            export_errors.append(f"matplotlib savefig() failed: {exc}")

if export_errors:
    sys.stderr.write(
        "xpv python render shim failed to export figure:\n" + "\n".join(export_errors) + "\n"
    )
    sys.exit(1)

sys.stdout.write(
    f"<!doctype html><html><body style='margin:16px;font-family:monospace;white-space:pre-wrap'>{html.escape(out)}</body></html>"
)
"#;

#[derive(Clone, Copy)]
struct ScriptHarness {
    runtime: &'static str,
    args: &'static [&'static str],
    env: &'static [(&'static str, &'static str)],
    prefix: &'static str,
}

const PYTHON_HARNESS: ScriptHarness = ScriptHarness {
    runtime: "python3",
    args: &["-c", PY_RENDER_SHIM],
    env: &[("MPLBACKEND", "Agg")],
    prefix: "py",
};

const NODE_HARNESS: ScriptHarness = ScriptHarness {
    runtime: "node",
    args: &[],
    env: &[],
    prefix: "ts",
};

/// Prepares a file path or HTTP URL for headless Chrome rendering.
pub(crate) fn prepare_target(target: &str) -> Result<PreparedTarget> {
    if is_http_url(target) {
        return Ok(PreparedTarget {
            url: target.to_string(),
            _temp_file: None,
        });
    }
    let abs = fs::canonicalize(Path::new(target))
        .with_context(|| format!("target path does not exist: {target}"))?;
    match TargetKind::from_path(&abs) {
        TargetKind::Image(mime) => {
            // A separate file:// origin would taint the probe's pixel canvas.
            let img_url = match read_inline_image(&abs, MAX_EMBEDDED_IMAGE_BYTES)? {
                Some(bytes) => format!("data:image/{mime};base64,{}", STANDARD.encode(bytes)),
                None => escape_html(&path_to_file_url(&abs)),
            };
            let html = format!(
                "<!doctype html><html><body style='margin:0;background:#fff'><img src=\"{img_url}\" style='display:block;max-width:100%'/></body></html>",
            );
            write_temp_html("img", &html)
        }
        TargetKind::Python => render_script(&abs, PYTHON_HARNESS),
        TargetKind::Node => render_script(&abs, NODE_HARNESS),
        TargetKind::Jsx => render_tsx_preview(&abs),
        TargetKind::Document => Ok(PreparedTarget {
            url: path_to_file_url(&abs),
            _temp_file: None,
        }),
    }
}

fn render_tsx_preview(abs: &Path) -> Result<PreparedTarget> {
    let source = fs::read_to_string(abs)
        .with_context(|| format!("failed to read TSX component {}", abs.display()))?;
    if let (Some(start), Some(end)) = (source.find("<svg"), source.rfind("</svg>"))
        && start < end
    {
        let fragment = &source[start..end + 6];
        let html = wrap_if_fragment(fragment);
        return write_temp_html("tsx", &html);
    }
    let name = abs
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("component.tsx");
    let html = format!(
        "<!doctype html><html><body style='margin:24px;font-family:sans-serif;background:#fff;color:#111'><p>Static TSX component inspected: {}</p></body></html>",
        escape_html(name)
    );
    write_temp_html("tsx", &html)
}

fn wrap_if_fragment(content: &str) -> String {
    let lower = content.to_ascii_lowercase();
    if lower.contains("<!doctype") || lower.contains("<html") {
        content.to_string()
    } else {
        format!(
            "<!doctype html><html><body style='margin:0;background:#fff'>{content}</body></html>"
        )
    }
}

fn write_temp_html(prefix: &str, html: &str) -> Result<PreparedTarget> {
    let mut file = tempfile::Builder::new()
        .prefix(&format!("xpv-{prefix}-"))
        .suffix(".html")
        .tempfile()?;
    file.write_all(html.as_bytes())
        .context("failed to write temporary HTML")?;
    Ok(PreparedTarget {
        url: path_to_file_url(file.path()),
        _temp_file: Some(file),
    })
}

fn spawn_pipe_reader(
    pipe: impl Read + Send + 'static,
    stream: &'static str,
) -> impl FnOnce() -> Result<Vec<u8>> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let mut limited = pipe.take(MAX_SCRIPT_OUTPUT + 1);
        let result = limited.read_to_end(&mut bytes).map(|_| bytes);
        let _ = tx.send(result);
    });
    move || {
        let bytes = rx.recv_timeout(Duration::from_secs(2)).with_context(|| {
            format!("harness {stream} did not close; a background child may still hold it open")
        })??;
        if u64::try_from(bytes.len())? > MAX_SCRIPT_OUTPUT {
            bail!("harness {stream} exceeds {MAX_SCRIPT_OUTPUT} bytes");
        }
        Ok(bytes)
    }
}

fn wait_with_timeout(child: &mut Child, timeout: Duration) -> Result<Option<ExitStatus>> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(Some(status));
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(None);
        }
        thread::sleep(SCRIPT_POLL_INTERVAL);
    }
}

fn render_script(path: &Path, harness: ScriptHarness) -> Result<PreparedTarget> {
    let mut cmd = Command::new(harness.runtime);
    cmd.env_remove("XPV_MCP_AUTH_TOKEN")
        .args(harness.args)
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for &(key, value) in harness.env {
        cmd.env(key, value);
    }
    let mut child = cmd.spawn().with_context(|| {
        format!(
            "failed to execute {} harness on {}",
            harness.runtime,
            path.display()
        )
    })?;
    let read_stdout = spawn_pipe_reader(
        child.stdout.take().context("missing stdout pipe")?,
        "stdout",
    );
    let read_stderr = spawn_pipe_reader(
        child.stderr.take().context("missing stderr pipe")?,
        "stderr",
    );
    let Some(status) = wait_with_timeout(&mut child, SCRIPT_TIMEOUT)? else {
        bail!(
            "{} harness timed out after {}s on {}",
            harness.runtime,
            SCRIPT_TIMEOUT.as_secs(),
            path.display()
        );
    };
    let stdout = read_stdout()?;
    let stderr = read_stderr()?;
    if !status.success() {
        let stderr = String::from_utf8_lossy(&stderr);
        bail!(
            "{} harness failed on {} (exit {:?}): {}",
            harness.runtime,
            path.display(),
            status.code(),
            stderr.trim()
        );
    }
    write_temp_html(
        harness.prefix,
        &wrap_if_fragment(&String::from_utf8_lossy(&stdout)),
    )
}

#[cfg(test)]
mod file_url_tests;
