//! Typed inspection requests and CLI themes, ranked defects, and the schema v1 look report.

use std::collections::BTreeSet;
use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::catalog::{BookCatalog, Tier};
use crate::compare::CompareReport;
use crate::ir::{FindingId, RuleSource, Viewport};
use crate::probe_metrics::DomMetrics;

/// Color theme emulated during headless Chrome rendering.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema, clap::ValueEnum,
)]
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

/// Domain request for inspecting one visual target via `xpv look` or MCP `look_inspect`.
#[derive(Debug, Clone)]
pub(crate) struct LookRequest {
    pub(crate) target: String,
    pub(crate) viewport: Viewport,
    pub(crate) theme: RenderTheme,
    pub(crate) screenshot: Option<PathBuf>,
    pub(crate) compare: Option<PathBuf>,
    pub(crate) session: Option<PathBuf>,
    pub(crate) checklist: bool,
    pub(crate) static_only: bool,
}

/// One ranked visual or data-integrity defect emitted by `xpv look`.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub(crate) struct VisualDefect {
    pub(crate) rule_id: FindingId,
    pub(crate) tier: Tier,
    pub(crate) source: RuleSource,
    pub(crate) location: String,
    pub(crate) measured: String,
    pub(crate) fix: String,
    pub(crate) citation: String,
    /// Index into `dom_metrics.figures` of the chart or table the defect belongs to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) figure: Option<usize>,
}

/// Static rule descriptor for constructing a [`VisualDefect`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct DefectRule<'a> {
    pub(crate) rule_id: FindingId,
    pub(crate) source: RuleSource,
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
            rule_id: rule.rule_id,
            tier: catalog.tier_for(rule.rule_id),
            source: rule.source,
            location: location.into(),
            measured: measured.into(),
            fix: rule.fix.to_string(),
            citation: catalog.citation_for(rule.rule_id),
            figure: None,
        }
    }

    /// Attributes the defect to one figure of the page.
    #[must_use]
    pub(crate) const fn in_figure(mut self, figure: Option<usize>) -> Self {
        self.figure = figure;
        self
    }
}

/// Defect totals grouped by Wilke severity tier (`wrong`, `bad`, `ugly`).
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub(crate) struct LookSummary {
    pub(crate) wrong: usize,
    pub(crate) bad: usize,
    pub(crate) ugly: usize,
    pub(crate) total: usize,
    /// Number of catalog findings whose preconditions held; 0 means the target was not evaluated.
    pub(crate) applied: usize,
    /// Whether any rule applied to the inspected surface: the rendered page when rendering ran,
    /// otherwise the static source.
    pub(crate) evaluated: bool,
}

/// One 19-book judgment checklist question included when `--checklist` is enabled.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub(crate) struct ChecklistItem {
    pub(crate) id: String,
    pub(crate) tier: Tier,
    pub(crate) principle: String,
    pub(crate) text: String,
    pub(crate) look: String,
    pub(crate) citation: String,
}

/// Top-level JSON report emitted by `xpv look` and MCP `look_inspect`.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub(crate) struct LookReport {
    pub(crate) schema_version: u32,
    pub(crate) target: String,
    pub(crate) viewport: String,
    pub(crate) theme: RenderTheme,
    pub(crate) screenshot_path: Option<String>,
    pub(crate) dom_metrics: Option<DomMetrics>,
    /// Figure locations and errors from adapters or fact deserialization.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) probe_errors: Vec<String>,
    pub(crate) defects: Vec<VisualDefect>,
    /// Union of catalog finding IDs evaluated across this page and its figures.
    pub(crate) applied_rules: Vec<FindingId>,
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
        .filter(|defect| seen.insert((defect.rule_id, defect.location.clone())))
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

/// Static findings count toward the union even when the rendered page went unevaluated.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RuleCoverage {
    pub(crate) applied: usize,
    pub(crate) evaluated: bool,
}

/// Summarizes defect counts across Wilke severity tiers.
pub(crate) fn summarize_defects(defects: &[VisualDefect], coverage: RuleCoverage) -> LookSummary {
    let wrong = defects.iter().filter(|d| d.tier == Tier::Wrong).count();
    let bad = defects.iter().filter(|d| d.tier == Tier::Bad).count();
    let ugly = defects.iter().filter(|d| d.tier == Tier::Ugly).count();
    LookSummary {
        wrong,
        bad,
        ugly,
        total: defects.len(),
        applied: coverage.applied,
        evaluated: coverage.evaluated,
    }
}
