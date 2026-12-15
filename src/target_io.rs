//! Target URL detection and output paths shared by CLI and MCP inspections.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result};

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

/// Distinguishes concurrent requests even when the system clock returns the same time.
pub(crate) fn unique_temp_path(prefix: &str, suffix: &str) -> PathBuf {
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    std::env::temp_dir().join(format!(
        "{prefix}-{}-{stamp}-{sequence}{suffix}",
        std::process::id()
    ))
}
