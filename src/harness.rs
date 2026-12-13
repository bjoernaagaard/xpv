//! Target rendering harness turning `.py`, `.ts`/`.tsx`/`.js`/`.jsx`, `.png`, `.svg`, `.html`,
//! or `http(s)://` URLs into a URL ready for headless Chrome CDP inspection.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context as _, Result, bail};
use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};

use crate::report::{is_http_url, unique_temp_path};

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
pub(crate) fn path_to_file_url(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let encoded: String = raw
        .split('/')
        .map(|segment| utf8_percent_encode(segment, FILE_URL_PATH_ENCODE_SET).to_string())
        .collect::<Vec<_>>()
        .join("/");
    if encoded.starts_with('/') {
        format!("file://{encoded}")
    } else {
        format!("file:///{encoded}")
    }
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
import io, runpy, sys, contextlib

path = sys.argv[1]
buf = io.StringIO()
with contextlib.redirect_stdout(buf):
    ns = runpy.run_path(path, run_name="__main__")
out = buf.getvalue()
low = out.lower()
if "<html" in low or "<!doctype" in low or "<svg" in low or "<table" in low:
    sys.stdout.write(out)
    sys.exit(0)

for val in reversed(list(ns.values())):
    cls = type(val).__name__
    mod = getattr(type(val), "__module__", "")
    if hasattr(val, "to_html") and ("plotly" in mod or "altair" in mod or "styler" in cls.lower()):
        try:
            html = val.to_html(include_plotlyjs="cdn") if "plotly" in mod else val.to_html()
            sys.stdout.write(html)
            sys.exit(0)
        except Exception:
            pass
    if hasattr(val, "as_raw_html"):
        try:
            sys.stdout.write(val.as_raw_html())
            sys.exit(0)
        except Exception:
            pass

try:
    import matplotlib.pyplot as plt
    nums = plt.get_fignums()
    if nums:
        fig = plt.figure(nums[-1])
        svg = io.StringIO()
        fig.savefig(svg, format="svg", bbox_inches="tight")
        sys.stdout.write(f"<!doctype html><html><body style='margin:0;background:#fff'>{svg.getvalue()}</body></html>")
        sys.exit(0)
except Exception:
    pass

sys.stdout.write(f"<!doctype html><html><body style='margin:16px;font-family:monospace;white-space:pre-wrap'>{out}</body></html>")
"#;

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
        Some("py") => render_python(&abs),
        Some("js" | "mjs" | "ts") => render_node(&abs),
        Some("tsx" | "jsx") => render_tsx_preview(&abs),
        _ => Ok(PreparedTarget {
            url: path_to_file_url(&abs),
            temp_file: None,
        }),
    }
}

fn render_python(abs: &Path) -> Result<PreparedTarget> {
    let output = Command::new("python3")
        .args(["-c", PY_RENDER_SHIM, &abs.display().to_string()])
        .output()
        .with_context(|| format!("failed to execute python3 harness on {}", abs.display()))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!(
            "python3 harness failed on {} (exit {:?}): {}",
            abs.display(),
            output.status.code(),
            stderr.trim()
        );
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let html = wrap_if_fragment(&stdout);
    write_temp_html("py", &html)
}

fn render_node(abs: &Path) -> Result<PreparedTarget> {
    let output = Command::new("node")
        .arg(abs)
        .output()
        .with_context(|| format!("failed to execute node harness on {}", abs.display()))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!(
            "node harness failed on {} (exit {:?}): {}",
            abs.display(),
            output.status.code(),
            stderr.trim()
        );
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let html = wrap_if_fragment(&stdout);
    write_temp_html("ts", &html)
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
    let html = format!(
        "<!doctype html><html><body style='margin:24px;font-family:sans-serif;background:#fff;color:#111'><p>Static TSX component inspected: {}</p></body></html>",
        abs.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("component.tsx")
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
    fs::write(&path, html)
        .with_context(|| format!("failed to write temporary HTML {}", path.display()))?;
    Ok(PreparedTarget {
        url: path_to_file_url(&path),
        temp_file: Some(path),
    })
}
