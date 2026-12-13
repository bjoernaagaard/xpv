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
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::catalog::{BookCatalog, Tier};
use crate::compare::CompareReport;
use crate::ir::{
    AreaPx, AxisDim, AxisSide, Deg, FigureKind, FindingId, MarkKind, Px, Ratio, RuleSource,
    ScaleKind, SizeMode,
};

/// Axis-aligned box in page coordinates (CSS pixels from the document origin).
#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize, JsonSchema)]
pub(crate) struct PageRect {
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) width: f64,
    pub(crate) height: f64,
}

const fn regular_weight() -> f64 {
    400.0
}

/// Text element measured directly from the rendered DOM/SVG tree, in page coordinates.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub(crate) struct MeasuredText {
    pub(crate) selector: String,
    pub(crate) text: String,
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) width: f64,
    pub(crate) height: f64,
    /// One `[x, y, width, height]` box per rendered line of the text run.
    #[serde(default)]
    pub(crate) lines: Vec<[f64; 4]>,
    /// Visible box left after every ancestor that hides overflow.
    #[serde(default)]
    pub(crate) clip: Option<PageRect>,
    /// Box on screen right now: `clip` further cut by scroll containers.
    #[serde(default)]
    pub(crate) visible: Option<PageRect>,
    pub(crate) font_size_px: Px,
    /// CSS font weight (400 regular, 700 bold); decides WCAG large-scale text.
    #[serde(default = "regular_weight")]
    pub(crate) font_weight: f64,
    pub(crate) color: String,
    pub(crate) background: String,
    pub(crate) rotation_deg: Deg,
    pub(crate) is_svg: bool,
    /// Whether the text sits inside `code`, `pre`, `kbd`, or `samp`.
    #[serde(default)]
    pub(crate) is_code: bool,
    /// Index into [`DomMetrics::figures`] of the chart or table holding this text.
    #[serde(default)]
    pub(crate) figure: Option<usize>,
}

/// One chart, table, or image found on the page, with the library that drew it.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub(crate) struct MeasuredFigure {
    /// `svg`, `canvas`, `table`, `img`, or `html`.
    pub(crate) kind: FigureKind,
    /// Drawing library, such as `vega`, `plotly`, `echarts`, `observable-plot`,
    /// `matplotlib`, `great-tables`, `html-table`, or the generic `svg`/`canvas`/`image`.
    pub(crate) backend: String,
    pub(crate) selector: String,
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) width: f64,
    pub(crate) height: f64,
    /// Value of the closest `data-xpv-case` attribute, naming a seeded lab case.
    #[serde(default)]
    pub(crate) label: Option<String>,
    /// Whether a canvas chart was re-rendered as an SVG twin for inspection.
    #[serde(default)]
    pub(crate) twin: bool,
    /// Text of the enclosing `figure > figcaption`.
    #[serde(default)]
    pub(crate) caption: Option<String>,
    /// Backend-read chart facts (axes, marks, legend, colors) when the library exposes them.
    #[serde(default, deserialize_with = "lenient_facts")]
    pub(crate) facts: Option<ChartFacts>,
    /// Catalog finding IDs evaluated against this figure based on its observed facts.
    #[serde(default)]
    pub(crate) applied_rules: Vec<FindingId>,
}

/// Reads figure facts without failing the whole report: a figure whose facts do not fit
/// [`ChartFacts`] keeps empty facts carrying the parse error.
fn lenient_facts<'de, D>(deserializer: D) -> std::result::Result<Option<ChartFacts>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(raw.map(|value| {
        serde_json::from_value(value).unwrap_or_else(|err| ChartFacts {
            error: Some(format!("xpv figure facts did not parse: {err}")),
            ..ChartFacts::default()
        })
    }))
}

/// One axis of a chart panel as read from its drawing library.
#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(default)]
pub(crate) struct AxisFacts {
    /// `x` or `y`.
    pub(crate) dim: AxisDim,
    /// `left`, `right`, `top`, or `bottom`.
    pub(crate) side: AxisSide,
    pub(crate) panel: usize,
    /// `linear`, `log`, `band`, `time`, or `unknown`.
    pub(crate) scale: ScaleKind,
    pub(crate) domain: Option<[f64; 2]>,
    /// Whether `domain` was read from tick labels rather than the scale.
    pub(crate) domain_from_ticks: bool,
    pub(crate) title: Option<String>,
    pub(crate) ticks: usize,
    pub(crate) labels: Vec<String>,
    pub(crate) grid: bool,
    pub(crate) grid_color: Option<String>,
    pub(crate) overlaying: Option<String>,
    pub(crate) matches: Option<String>,
}

/// One drawn bar (or histogram bin) in page coordinates.
#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(default)]
pub(crate) struct BarFacts {
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) width: f64,
    pub(crate) height: f64,
    pub(crate) fill: Option<String>,
    pub(crate) opacity: Option<f64>,
    /// Category tick label nearest the bar, when the band axis has labels.
    pub(crate) label: Option<String>,
    /// Data value, when the library exposes it.
    pub(crate) value: Option<f64>,
    pub(crate) panel: Option<usize>,
}

/// Point marks of a chart.
#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(default)]
pub(crate) struct PointFacts {
    pub(crate) count: usize,
    pub(crate) min_opacity: f64,
    /// Points whose centre lies on the plot's edge.
    pub(crate) edge_touching: usize,
    /// `diameter` or `area` when a size channel is mapped.
    pub(crate) size_mode: Option<SizeMode>,
    pub(crate) sizes_vary: bool,
}

/// One drawn line series.
#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(default)]
pub(crate) struct LineFacts {
    pub(crate) color: Option<String>,
    pub(crate) width: Px,
    pub(crate) curved: bool,
    /// Page y of the last point; smaller is higher on screen.
    pub(crate) end_y: f64,
    /// Absolute segment angles in degrees (0 flat, 90 vertical).
    pub(crate) slopes: Vec<f64>,
    pub(crate) points: usize,
}

/// One legend entry.
#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(default)]
pub(crate) struct LegendEntry {
    pub(crate) text: String,
    pub(crate) color: Option<String>,
}

/// A categorical legend and its box.
#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(default)]
pub(crate) struct LegendFacts {
    pub(crate) entries: Vec<LegendEntry>,
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) width: f64,
    pub(crate) height: f64,
}

/// Text a canvas library draws without DOM nodes, read from its options.
#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(default)]
pub(crate) struct VirtualText {
    pub(crate) text: String,
    pub(crate) font_size_px: Px,
    pub(crate) color: String,
    pub(crate) rotation_deg: Deg,
    pub(crate) role: String,
    /// Page box of the drawn text, when the library exposes it.
    pub(crate) x: Option<f64>,
    pub(crate) y: Option<f64>,
    pub(crate) width: Option<f64>,
    pub(crate) height: Option<f64>,
}

/// Backend-neutral facts about one chart, filled by `probe_facts.js` adapters.
#[expect(
    clippy::struct_excessive_bools,
    reason = "mirrors the probe's JSON; each flag is an independent observation"
)]
#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(default)]
pub(crate) struct ChartFacts {
    pub(crate) title: Option<String>,
    /// Data rectangle of each panel.
    pub(crate) panels: Vec<PageRect>,
    pub(crate) axes: Vec<AxisFacts>,
    /// Count of data marks by kind (`bar`, `line`, `point`, `area`, `arc`, `cell`, `box`, ...).
    pub(crate) marks: std::collections::BTreeMap<MarkKind, usize>,
    pub(crate) bars: Vec<BarFacts>,
    pub(crate) points: PointFacts,
    pub(crate) lines: Vec<LineFacts>,
    pub(crate) legend: Option<LegendFacts>,
    pub(crate) direct_labels: bool,
    pub(crate) frame: bool,
    pub(crate) background: Option<String>,
    pub(crate) pattern: bool,
    pub(crate) continuous_colors: Vec<String>,
    /// Whether `continuous_colors` is in scale order (gradient stops) rather than unordered.
    pub(crate) continuous_ordered: bool,
    pub(crate) animated: bool,
    pub(crate) three_d: bool,
    pub(crate) gauge: bool,
    pub(crate) projection: Option<String>,
    pub(crate) error_bars: usize,
    /// Bar series stacked or overlaid on shared numeric bins (histograms), from options.
    pub(crate) overlaid_bar_groups: usize,
    /// Observations per group for box and violin plots, when known.
    pub(crate) group_sizes: Vec<usize>,
    /// Text the chart draws on canvas (titles, labels, legend entries).
    pub(crate) texts: Vec<String>,
    pub(crate) virtual_texts: Vec<VirtualText>,
    /// Adapter failure message, when reading the backend threw.
    pub(crate) error: Option<String>,
}

impl ChartFacts {
    /// Returns the number of drawn marks of a given [`MarkKind`].
    pub(crate) fn mark_count(&self, kind: &MarkKind) -> usize {
        self.marks.get(kind).copied().unwrap_or(0)
    }
}

/// One body column of a table.
#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(default)]
pub(crate) struct TableColumn {
    pub(crate) header: String,
    pub(crate) texts: Vec<String>,
    pub(crate) numeric: usize,
    pub(crate) blanks: usize,
    pub(crate) decimals: Vec<usize>,
    pub(crate) values: Vec<f64>,
    pub(crate) left_aligned: usize,
}

/// A row labelled as a total and whether its style differs from data rows.
#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(default)]
pub(crate) struct TotalRow {
    pub(crate) label: String,
    pub(crate) set_apart: bool,
}

/// Distinct mark color extracted from rendered SVG geometry.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub(crate) struct MeasuredColor {
    pub(crate) color: String,
    pub(crate) selector: String,
    pub(crate) area: AreaPx,
    #[serde(default)]
    pub(crate) figure: Option<usize>,
}

/// Rendered HTML table metrics computed from live CSS styles.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub(crate) struct MeasuredTable {
    pub(crate) selector: String,
    #[serde(default)]
    pub(crate) figure: Option<usize>,
    pub(crate) rows: usize,
    pub(crate) total_cells: usize,
    pub(crate) vertical_border_cells: usize,
    pub(crate) zebra_striping: bool,
    pub(crate) left_aligned_numbers: usize,
    pub(crate) total_numbers: usize,
    pub(crate) min_padding_px: Px,
    /// Smallest top plus bottom cell padding.
    #[serde(default)]
    pub(crate) min_row_padding_px: Px,
    /// Smallest right padding plus left padding between two neighbouring cells.
    #[serde(default)]
    pub(crate) min_column_gap_px: Px,
    pub(crate) headers: Vec<String>,
    /// `<caption>` or great-tables title text.
    #[serde(default)]
    pub(crate) caption: Option<String>,
    /// Heading (or a paragraph ending in a colon) right before the table.
    #[serde(default)]
    pub(crate) heading_before: Option<String>,
    /// Source notes, footers, and the paragraph right after the table.
    #[serde(default)]
    pub(crate) notes: Vec<String>,
    #[serde(default)]
    pub(crate) header_rows: usize,
    /// Header cells spanning more than one column.
    #[serde(default)]
    pub(crate) spanners: usize,
    /// Most header cells sharing one `prefix:` or `prefix - `.
    #[serde(default)]
    pub(crate) header_prefix_repeats: usize,
    #[serde(default)]
    pub(crate) group_rows: usize,
    #[serde(default)]
    pub(crate) data_rows: usize,
    #[serde(default)]
    pub(crate) columns: Vec<TableColumn>,
    #[serde(default)]
    pub(crate) total_row: Option<TotalRow>,
}

/// Aggregate DOM, SVG, and table measurements returned by `probe.js`.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub(crate) struct DomMetrics {
    pub(crate) viewport_width: u32,
    pub(crate) viewport_height: u32,
    pub(crate) scroll_width: u32,
    pub(crate) scroll_height: u32,
    pub(crate) svg_count: usize,
    pub(crate) canvas_count: usize,
    /// Chart-sized SVG or canvas surfaces, with layered surfaces at one position counted once.
    #[serde(default)]
    pub(crate) view_count: usize,
    pub(crate) table_count: usize,
    pub(crate) mark_count: usize,
    pub(crate) content_area_ratio: Ratio,
    #[serde(default)]
    pub(crate) figures: Vec<MeasuredFigure>,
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
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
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

/// Summarizes defect counts across Wilke severity tiers.
/// `evaluated` defaults to `applied > 0`; callers that rendered a page narrow it to the page.
pub(crate) fn summarize_defects(defects: &[VisualDefect], applied: usize) -> LookSummary {
    let wrong = defects.iter().filter(|d| d.tier == Tier::Wrong).count();
    let bad = defects.iter().filter(|d| d.tier == Tier::Bad).count();
    let ugly = defects.iter().filter(|d| d.tier == Tier::Ugly).count();
    LookSummary {
        wrong,
        bad,
        ugly,
        total: defects.len(),
        applied,
        evaluated: applied > 0,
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
