//! Target URL detection and output paths shared by CLI and MCP inspections.

use std::fs;
use std::io::Read as _;
use std::path::Path;

use anyhow::{Context as _, Result};

pub(crate) const SUPPORTED_TARGETS_HINT: &str = "Local file (.html, .py, .ts/.tsx/.js/.jsx/.mjs/.cjs/.mts/.cts, .png/.jpg/.jpeg/.webp) or http(s):// URL.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TargetKind {
    Python,
    Node,
    Jsx,
    Image(&'static str),
    Document,
}

impl TargetKind {
    pub(crate) fn from_path(path: &Path) -> Self {
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        match ext.to_ascii_lowercase().as_str() {
            "py" => Self::Python,
            "ts" | "js" | "mjs" | "cjs" | "mts" | "cts" => Self::Node,
            "tsx" | "jsx" => Self::Jsx,
            "png" => Self::Image("png"),
            "jpg" | "jpeg" => Self::Image("jpeg"),
            "webp" => Self::Image("webp"),
            _ => Self::Document,
        }
    }
}

/// Return None for oversized images, including files that grow during the read.
pub(crate) fn read_inline_image(path: &Path, limit: u64) -> Result<Option<Vec<u8>>> {
    let file =
        fs::File::open(path).with_context(|| format!("failed to open {}", path.display()))?;
    if file.metadata()?.len() > limit {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    let mut limited = file.take(limit + 1);
    limited.read_to_end(&mut bytes)?;
    Ok((limited.limit() > 0).then_some(bytes))
}

/// Creates the parent directory of `path` when it has a non-empty parent component.
pub(crate) fn ensure_parent_dir(path: &Path) -> Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).with_context(|| {
            format!("xpv failed to create parent directory {}", parent.display())
        })?;
    }
    Ok(())
}

/// Whether `target` uses an `http://` or `https://` URL scheme.
pub(crate) fn is_http_url(target: &str) -> bool {
    target.split_once("://").is_some_and(|(scheme, _)| {
        scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn http_url_scheme_boundaries() {
        for (target, expected) in [
            ("http://example.org", true),
            ("HtTpS://localhost:3000/chart", true),
            ("https:/missing-slash", false),
            ("file:///tmp/chart.html", false),
            ("./http://chart", false),
            ("httpsx://example.org", false),
            ("", false),
        ] {
            assert_eq!(super::is_http_url(target), expected, "{target:?}");
        }
    }
}
