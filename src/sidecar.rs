//! Exports `xpv`'s 19-book catalog as a `schema_version: 2` sidecar index JSON
//! consumable by `xpd find --index` and `$XDG_DATA_HOME/xpd/indexes.d/`.

use std::fs;
use std::io::Write as _;

use anyhow::{Context as _, Result};
use serde::Serialize;

use crate::catalog::Catalog;
use crate::cli::SidecarArgs;

#[derive(Debug, Serialize)]
struct SidecarEntry {
    kind: &'static str,
    package: &'static str,
    name: String,
    summary: String,
    parameters: Vec<String>,
    members: Vec<String>,
    rules: Vec<String>,
}

#[derive(Debug, Serialize)]
struct SidecarIndex {
    schema_version: u32,
    package: &'static str,
    version: &'static str,
    entries: Vec<SidecarEntry>,
}

/// Builds the full `xpv` sidecar index JSON string.
pub fn build_sidecar_json() -> Result<String> {
    let catalog = Catalog::load()?;
    let mut entries = Vec::with_capacity(catalog.rules.len());
    for rule in &catalog.rules {
        let cite = catalog.short_citation(&rule.id);
        entries.push(SidecarEntry {
            kind: "rule",
            package: "xpv",
            name: format!("xpv/rule/{}", rule.id),
            summary: format!("{} ({cite}): {}", rule.principle, rule.text),
            parameters: Vec::new(),
            members: Vec::new(),
            rules: Vec::new(),
        });
    }
    let index = SidecarIndex {
        schema_version: 2,
        package: "xpv",
        version: env!("CARGO_PKG_VERSION"),
        entries,
    };
    serde_json::to_string_pretty(&index).context("failed to serialize xpv sidecar index")
}

/// Runs `xpv sidecar`.
pub fn run_sidecar(args: &SidecarArgs) -> Result<()> {
    let json = build_sidecar_json()?;
    if let Some(path) = &args.out {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, &json)
            .with_context(|| format!("failed to write sidecar index {}", path.display()))?;
    } else {
        let mut out = anstream::stdout().lock();
        writeln!(out, "{json}")?;
    }
    Ok(())
}
