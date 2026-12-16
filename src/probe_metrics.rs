//! Wire measurements returned by the browser probes, in page coordinates.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::ir::{
    AreaPx, AxisDim, AxisSide, Deg, FigureKind, FindingId, MarkKind, Px, Ratio, ScaleKind, SizeMode,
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

impl MeasuredFigure {
    /// Figure location shared by page and chart defects.
    pub(crate) fn location(&self) -> String {
        format!("{} [{}]", self.selector, self.backend)
    }

    /// Chart facts when the probe succeeded without an error.
    pub(crate) fn valid_facts(&self) -> Option<&ChartFacts> {
        self.facts.as_ref().filter(|facts| facts.error.is_none())
    }

    /// Whether the figure's chart adapter or facts parser reported an error.
    pub(crate) fn has_probe_error(&self) -> bool {
        self.facts
            .as_ref()
            .is_some_and(|facts| facts.error.is_some())
    }
}

/// Reads figure facts without failing the whole report: a figure whose facts do not fit
/// [`ChartFacts`] keeps empty facts carrying the parse error.
fn lenient_facts<'de, D>(deserializer: D) -> Result<Option<ChartFacts>, D::Error>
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
    /// True when the page exhibits interactive dashboard chrome (nav/header + controls/cards).
    #[serde(default)]
    pub(crate) dashboard_shell: bool,
    #[serde(default)]
    pub(crate) figures: Vec<MeasuredFigure>,
    pub(crate) text_items: Vec<MeasuredText>,
    pub(crate) palette_colors: Vec<MeasuredColor>,
    pub(crate) tables: Vec<MeasuredTable>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    #[test]
    fn lenient_facts_boundaries() {
        for (raw, expected) in [
            (json!(null), None),
            (json!({}), Some(None)),
            (
                json!({"error":"adapter failed"}),
                Some(Some("adapter failed")),
            ),
            (
                json!({"axes":false}),
                Some(Some("xpv figure facts did not parse")),
            ),
        ] {
            let facts = super::lenient_facts(raw.clone()).expect("figure errors stay local");
            let error = facts.as_ref().map(|f| {
                f.error
                    .as_deref()
                    .map(|s| s.split_once(':').map_or(s, |(prefix, _)| prefix))
            });
            assert_eq!(error, expected, "{raw}");
        }
    }
}
