//! Shared domain value types, defect ranking, and filesystem helpers for `xpv`.
//!
//! Kept free of `clap` and CLI formatting so AST analyzers, CDP probes, `look`,
//! and `mcp` form a strict acyclic dependency graph beneath `cli`.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result, bail};
use serde::{Deserialize, Serialize};

use crate::catalog::{BookCatalog, Tier};
use crate::compare::CompareReport;

/// Text element measured directly from the rendered DOM/SVG tree.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub(crate) struct MeasuredText {
    pub(crate) selector: String,
    pub(crate) text: String,
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) width: f64,
    pub(crate) height: f64,
    pub(crate) font_size_px: f64,
    pub(crate) color: String,
    pub(crate) background: String,
    pub(crate) rotation_deg: f64,
    pub(crate) is_svg: bool,
}

/// Distinct mark color extracted from rendered SVG geometry.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub(crate) struct MeasuredColor {
    pub(crate) color: String,
    pub(crate) selector: String,
    pub(crate) area: f64,
}

/// Rendered HTML table metrics computed from live CSS styles.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub(crate) struct MeasuredTable {
    pub(crate) selector: String,
    pub(crate) rows: usize,
    pub(crate) total_cells: usize,
    pub(crate) vertical_border_cells: usize,
    pub(crate) zebra_striping: bool,
    pub(crate) left_aligned_numbers: usize,
    pub(crate) total_numbers: usize,
    pub(crate) min_padding_px: f64,
    pub(crate) headers: Vec<String>,
}

/// Aggregate DOM, SVG, and table measurements returned by `probe.js`.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub(crate) struct DomMetrics {
    pub(crate) viewport_width: u32,
    pub(crate) viewport_height: u32,
    pub(crate) scroll_width: u32,
    pub(crate) scroll_height: u32,
    pub(crate) svg_count: usize,
    pub(crate) canvas_count: usize,
    pub(crate) table_count: usize,
    pub(crate) mark_count: usize,
    pub(crate) content_area_ratio: f64,
    pub(crate) text_items: Vec<MeasuredText>,
    pub(crate) palette_colors: Vec<MeasuredColor>,
    pub(crate) tables: Vec<MeasuredTable>,
}

/// Output serialization format for CLI commands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum OutputFormat {
    #[default]
    Text,
    Json,
}

/// Color theme emulated during headless Chrome rendering.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum RenderTheme {
    #[default]
    Light,
    Dark,
}

impl RenderTheme {
    /// Returns the CSS `prefers-color-scheme` keyword (`"light"` or `"dark"`).
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }
}

impl FromStr for RenderTheme {
    type Err = anyhow::Error;

    fn from_str(raw: &str) -> Result<Self> {
        match raw {
            "light" => Ok(Self::Light),
            "dark" => Ok(Self::Dark),
            other => bail!("invalid theme '{other}': expected 'light' or 'dark'"),
        }
    }
}

/// Domain request for inspecting one visual target via `xpv look` or MCP `look_inspect`.
#[derive(Debug, Clone)]
pub(crate) struct LookRequest {
    pub(crate) target: String,
    pub(crate) viewport: String,
    pub(crate) theme: RenderTheme,
    pub(crate) screenshot: Option<PathBuf>,
    pub(crate) compare: Option<PathBuf>,
    pub(crate) session: Option<PathBuf>,
    pub(crate) checklist: bool,
    pub(crate) static_only: bool,
}

/// One ranked visual or data-integrity defect emitted by `xpv look`.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct VisualDefect {
    pub(crate) rule_id: String,
    pub(crate) tier: Tier,
    pub(crate) source: String,
    pub(crate) location: String,
    pub(crate) measured: String,
    pub(crate) fix: String,
    pub(crate) citation: String,
}

/// Static rule descriptor for constructing a [`VisualDefect`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct DefectRule<'a> {
    pub(crate) rule_id: &'a str,
    pub(crate) tier: Tier,
    pub(crate) source: &'a str,
    pub(crate) fix: &'a str,
}

impl VisualDefect {
    /// Constructs a defect with its canonical 19-book citation resolved by `rule.rule_id`.
    pub(crate) fn from_catalog(
        catalog: &BookCatalog,
        rule: DefectRule<'_>,
        location: impl Into<String>,
        measured: impl Into<String>,
    ) -> Self {
        Self {
            rule_id: rule.rule_id.to_string(),
            tier: rule.tier,
            source: rule.source.to_string(),
            location: location.into(),
            measured: measured.into(),
            fix: rule.fix.to_string(),
            citation: catalog.short_citation(rule.rule_id),
        }
    }
}

/// Defect totals grouped by Wilke severity tier (`wrong`, `bad`, `ugly`).
#[derive(Debug, Clone, Serialize)]
pub(crate) struct LookSummary {
    pub(crate) wrong: usize,
    pub(crate) bad: usize,
    pub(crate) ugly: usize,
    pub(crate) total: usize,
}

/// One 19-book judgment checklist question included when `--checklist` is enabled.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct ChecklistItem {
    pub(crate) id: String,
    pub(crate) tier: Tier,
    pub(crate) principle: String,
    pub(crate) text: String,
    pub(crate) look: String,
    pub(crate) citation: String,
}

/// Top-level JSON report emitted by `xpv look` and MCP `look_inspect`.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct LookReport {
    pub(crate) schema_version: u32,
    pub(crate) target: String,
    pub(crate) viewport: String,
    pub(crate) theme: RenderTheme,
    pub(crate) screenshot_path: Option<String>,
    pub(crate) dom_metrics: Option<DomMetrics>,
    pub(crate) defects: Vec<VisualDefect>,
    pub(crate) summary: LookSummary,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) compare: Option<CompareReport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) checklist: Option<Vec<ChecklistItem>>,
}

/// Removes duplicate `(rule_id, location)` defects while preserving first-seen order.
pub(crate) fn dedup_defects(defects: Vec<VisualDefect>) -> Vec<VisualDefect> {
    let mut seen = BTreeSet::new();
    defects
        .into_iter()
        .filter(|defect| seen.insert((defect.rule_id.clone(), defect.location.clone())))
        .collect()
}

/// Sorts defects worst-first (`wrong` -> `bad` -> `ugly`), then by `rule_id` and `location`.
pub(crate) fn sort_defects(defects: &mut [VisualDefect]) {
    defects.sort_by(|left, right| {
        left.tier
            .cmp(&right.tier)
            .then_with(|| left.rule_id.cmp(&right.rule_id))
            .then_with(|| left.location.cmp(&right.location))
    });
}

/// Summarizes defect counts across Wilke severity tiers.
pub(crate) fn summarize_defects(defects: &[VisualDefect]) -> LookSummary {
    let wrong = defects.iter().filter(|d| d.tier == Tier::Wrong).count();
    let bad = defects.iter().filter(|d| d.tier == Tier::Bad).count();
    let ugly = defects.iter().filter(|d| d.tier == Tier::Ugly).count();
    LookSummary {
        wrong,
        bad,
        ugly,
        total: defects.len(),
    }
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
    target.starts_with("http://") || target.starts_with("https://")
}

/// Builds a PID- and nanosecond-stamped temporary path under `std::env::temp_dir()`.
pub(crate) fn unique_temp_path(prefix: &str, suffix: &str) -> PathBuf {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    std::env::temp_dir().join(format!("{prefix}-{}-{stamp}{suffix}", std::process::id()))
}
