//! Exports `xpv`'s v2 rule catalog as a `schema_version: 2` sidecar index JSON
//! consumable by `xpd find --index` and `$XDG_DATA_HOME/xpd/indexes.d/`.

use std::fs;
use std::path::Path;

use anyhow::{Context as _, Result};
use serde::Serialize;

use crate::catalog::RuleCatalog;
use crate::target_io::ensure_parent_dir;

pub(crate) const SIDECAR_SCHEMA_VERSION: u32 = 2;
pub(crate) const SIDECAR_PACKAGE: &str = "xpv";

#[derive(Debug, Serialize)]
struct SidecarEntry {
    kind: &'static str,
    package: &'static str,
    name: String,
    summary: String,
    parameters: &'static [&'static str],
    members: &'static [&'static str],
    rules: &'static [&'static str],
}

#[derive(Debug, Serialize)]
struct SidecarIndex {
    schema_version: u32,
    package: &'static str,
    version: &'static str,
    entries: Vec<SidecarEntry>,
}

fn build_sidecar_payload() -> Result<(String, usize)> {
    let index = build_sidecar_index()?;
    let count = index.entries.len();
    let json = serde_json::to_string_pretty(&index)
        .context("xpv sidecar failed to serialize index JSON")?;
    Ok((json, count))
}

/// Builds the full `xpv` sidecar index JSON string.
pub(crate) fn build_sidecar_json() -> Result<String> {
    build_sidecar_payload().map(|(json, _)| json)
}

fn build_sidecar_index() -> Result<SidecarIndex> {
    let catalog = RuleCatalog::load_embedded()?;
    let mut entries = Vec::with_capacity(catalog.rules.len());
    for rule in &catalog.rules {
        entries.push(SidecarEntry {
            kind: "rule",
            package: SIDECAR_PACKAGE,
            name: format!("{SIDECAR_PACKAGE}/rule/{}", rule.id),
            summary: format!(
                "[{}|{}] {} Fix: {}",
                rule.severity.as_str(),
                rule.group,
                rule.invariant,
                rule.fix
            ),
            parameters: &[],
            members: &[],
            rules: &[],
        });
    }
    Ok(SidecarIndex {
        schema_version: SIDECAR_SCHEMA_VERSION,
        package: SIDECAR_PACKAGE,
        version: env!("CARGO_PKG_VERSION"),
        entries,
    })
}

/// Writes the `xpv` sidecar index JSON to `path`, creating parent directories when needed,
/// and returns the number of entries written.
pub(crate) fn write_sidecar_file(path: &Path) -> Result<usize> {
    let (json, count) = build_sidecar_payload()?;
    ensure_parent_dir(path)?;
    fs::write(path, &json)
        .with_context(|| format!("xpv sidecar failed to write {}", path.display()))?;
    Ok(count)
}
