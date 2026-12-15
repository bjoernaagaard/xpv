//! Target rendering harness turning `.py`, `.ts`/`.tsx`/`.js`/`.mjs`/`.jsx`, `.png`, `.svg`,
//! `.html`, or `http(s)://` URLs into a URL ready for headless Chrome CDP inspection.

use std::borrow::Cow;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};

use crate::target_io::{is_http_url, unique_temp_path};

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
    temp_file: Option<PathBuf>,
}

impl Drop for PreparedTarget {
    fn drop(&mut self) {
        if let Some(path) = &self.temp_file {
            let _ = fs::remove_file(path);
        }
    }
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
            rendered = val.to_html(include_plotlyjs="cdn") if "plotly" in mod else val.to_html()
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
            temp_file: None,
        });
    }
    let abs = fs::canonicalize(Path::new(target))
        .with_context(|| format!("target path does not exist: {target}"))?;
    let ext = abs
        .extension()
        .and_then(|s| s.to_str())
        .map(str::to_ascii_lowercase);

    match ext.as_deref() {
        Some("png" | "jpg" | "jpeg" | "webp") => {
            let img_url = path_to_file_url(&abs);
            let html = format!(
                "<!doctype html><html><body style='margin:0;background:#fff'><img src=\"{img_url}\" style='display:block;max-width:100%'/></body></html>",
            );
            write_temp_html("img", &html)
        }
        Some("py") => render_script(&abs, PYTHON_HARNESS),
        Some("js" | "mjs" | "cjs" | "ts" | "mts" | "cts") => render_script(&abs, NODE_HARNESS),
        Some("tsx" | "jsx") => render_tsx_preview(&abs),
        _ => Ok(PreparedTarget {
            url: path_to_file_url(&abs),
            temp_file: None,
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
    let path = unique_temp_path(&format!("xpv-{prefix}"), ".html");
    if let Err(err) = fs::write(&path, html) {
        let _ = fs::remove_file(&path);
        return Err(err)
            .with_context(|| format!("failed to write temporary HTML {}", path.display()));
    }
    Ok(PreparedTarget {
        url: path_to_file_url(&path),
        temp_file: Some(path),
    })
}

fn spawn_pipe_reader<R: Read + Send + 'static>(pipe: Option<R>) -> JoinHandle<io::Result<Vec<u8>>> {
    thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut reader) = pipe {
            reader.read_to_end(&mut buf)?;
        }
        Ok(buf)
    })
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
    cmd.args(harness.args)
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
    let stdout_handle = spawn_pipe_reader(child.stdout.take());
    let stderr_handle = spawn_pipe_reader(child.stderr.take());
    let status = wait_with_timeout(&mut child, SCRIPT_TIMEOUT)?;
    let stdout = stdout_handle
        .join()
        .map_err(|_| anyhow::anyhow!("{} harness stdout reader panicked", harness.runtime))??;
    let stderr = stderr_handle
        .join()
        .map_err(|_| anyhow::anyhow!("{} harness stderr reader panicked", harness.runtime))??;

    let Some(status) = status else {
        bail!(
            "{} harness timed out after {}s on {}",
            harness.runtime,
            SCRIPT_TIMEOUT.as_secs(),
            path.display()
        );
    };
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
