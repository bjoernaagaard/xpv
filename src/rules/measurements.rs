//! Chart and table measurements shared by rendered rules.

use crate::color::{SrgbColor, looks_sequential, parse_css_color};
use crate::facts::DomView;
use crate::ir::{AreaPx, MarkKind, Ratio};
use crate::probe_metrics::{ChartFacts, MeasuredFigure, MeasuredTable, PageRect, TableColumn};
use regex::Regex;
use std::sync::LazyLock;

/// Shared chart evaluation context passed to chart-scoped rules.
#[derive(Debug)]
pub(super) struct ChartContext<'a> {
    pub(super) index: usize,
    pub(super) figure: &'a MeasuredFigure,
    pub(super) facts: &'a ChartFacts,
    pub(super) texts: &'a [&'a str],
    pub(super) dom: &'a DomView<'a>,
}

/// Shared table evaluation context passed to figure-table rules.
#[derive(Debug)]
pub(super) struct TableContext<'a> {
    pub(super) table: &'a MeasuredTable,
    pub(super) numeric_cols: Vec<&'a TableColumn>,
    pub(super) numeric_table: bool,
}

impl<'a> TableContext<'a> {
    /// Precomputes numeric column summary once per figure table.
    pub(super) fn new(table: &'a MeasuredTable) -> Self {
        let numeric_cols: Vec<_> = table
            .columns
            .iter()
            .skip(1)
            .filter(|c| c.numeric >= 3)
            .collect();
        let numeric_cells: usize = numeric_cols.iter().map(|c| c.numeric).sum();
        let body_cells: usize = table.columns.iter().skip(1).map(|c| c.texts.len()).sum();
        let numeric_table = numeric_cells >= 8 && numeric_cells * 2 >= body_cells;
        Self {
            table,
            numeric_cols,
            numeric_table,
        }
    }
}

/// One parsed chromatic palette entry belonging to a figure's categorical palette.
#[derive(Debug, Clone, Copy)]
pub(super) struct ChromaticEntry<'a> {
    pub(super) color: &'a str,
    pub(super) selector: &'a str,
    pub(super) rgb: SrgbColor,
    pub(super) area: AreaPx,
}

pub(super) static YEAR_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(19|20)\d{2}$").expect("year regex"));

pub(super) static MONTH_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)[a-z]*\.?( \d{2,4})?$|^(mon|tue|wed|thu|fri|sat|sun)[a-z]*$|^q[1-4]( \d{4})?$|^\d{4}-\d{2}(-\d{2})?$|^\d{4} ?q[1-4]$")
        .expect("month regex")
});

pub(super) static SOURCE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\bsource[sd]?\b|\bdata (from|by)\b|\bdata:|\bcourtesy\b|\bbased on\b")
        .expect("source regex")
});

pub(super) static CURRENCY_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(eur|usd|gbp|nok|sek|dkk|chf|euros?|dollars?|pounds?)\b|[€$£]")
        .expect("currency regex")
});

/// Whether any text string in `texts` matches `re`.
pub(super) fn any_text(texts: &[&str], re: &Regex) -> bool {
    texts.iter().any(|t| re.is_match(t))
}

/// Ties are allowed when a chart or table is ranked by value in either direction.
pub(super) fn is_value_sorted(values: &[f64]) -> bool {
    values.is_sorted() || values.is_sorted_by(|left, right| left >= right)
}

/// Whether a category label has a natural numeric or calendar ordering.
pub(super) fn is_ordinal_label(label: &str) -> bool {
    let t = label.trim();
    t.parse::<f64>().is_ok() || YEAR_RE.is_match(t) || MONTH_RE.is_match(t)
}

/// Fraction of rectangle `a` covered by its intersection with rectangle `b`.
pub(super) fn overlap_ratio(a: &PageRect, b: &PageRect) -> Ratio {
    let w = (a.x + a.width).min(b.x + b.width) - a.x.max(b.x);
    let h = (a.y + a.height).min(b.y + b.height) - a.y.max(b.y);
    if w <= 0.0 || h <= 0.0 {
        return Ratio(0.0);
    }
    Ratio((w * h) / (a.width * a.height).max(f64::EPSILON))
}

/// Panels occupying distinct screen regions (layered charts share the same plot rect).
pub(super) fn distinct_panels(facts: &ChartFacts) -> Vec<&PageRect> {
    let mut out: Vec<&PageRect> = Vec::new();
    for p in &facts.panels {
        if !out.iter().any(|q| overlap_ratio(p, q) > Ratio(0.9)) {
            out.push(p);
        }
    }
    out
}

/// Whether two panel indices refer to the same screen region.
pub(super) fn same_panel(facts: &ChartFacts, a: usize, b: usize) -> bool {
    if a == b {
        return true;
    }
    match (facts.panels.get(a), facts.panels.get(b)) {
        (Some(p), Some(q)) => overlap_ratio(p, q) > Ratio(0.9),
        _ => false,
    }
}

/// Year span shown on a time-like axis, from year tick labels or a year-valued domain.
pub(super) fn year_span(facts: &ChartFacts) -> Option<(usize, f64)> {
    for axis in &facts.axes {
        let years: Vec<f64> = axis
            .labels
            .iter()
            .filter(|l| YEAR_RE.is_match(l.trim()))
            .filter_map(|l| l.trim().parse().ok())
            .collect();
        if years.len() >= 2 && years.len() * 2 >= axis.labels.len() {
            let lo = years.iter().copied().fold(f64::MAX, f64::min);
            let hi = years.iter().copied().fold(f64::MIN, f64::max);
            return Some((years.len(), hi - lo));
        }
        if let Some([lo, hi]) = axis.domain
            && (1900.0..=2100.0).contains(&lo)
            && (1900.0..=2100.0).contains(&hi)
            && axis
                .title
                .as_deref()
                .is_some_and(|t| t.to_lowercase().contains("year"))
        {
            return Some((axis.labels.len(), (hi - lo).abs()));
        }
    }
    None
}

/// Whether an sRGB color is effectively achromatic (gray/black/white).
pub(super) fn is_neutral(rgb: SrgbColor) -> bool {
    let max_c = rgb.r.max(rgb.g).max(rgb.b);
    let min_c = rgb.r.min(rgb.g).min(rgb.b);
    (max_c - min_c) < 0.08
}

/// Extracts categorical chromatic palette entries for one figure (skipping heatmaps/ramps).
pub(super) fn extract_categorical_palette<'a>(
    dom: &'a DomView<'a>,
    figure: Option<usize>,
) -> Option<Vec<ChromaticEntry<'a>>> {
    let has_cells = figure
        .and_then(|i| dom.metrics.figures.get(i))
        .and_then(|f| f.facts.as_ref())
        .is_some_and(|f| f.mark_count(&MarkKind::Cell) > 0 || !f.continuous_colors.is_empty());
    if has_cells {
        return None;
    }
    let chromatic: Vec<ChromaticEntry<'a>> = dom
        .metrics
        .palette_colors
        .iter()
        .filter(|c| c.figure == figure)
        .filter_map(|c| {
            let rgb = parse_css_color(&c.color)?;
            (!is_neutral(rgb)).then_some(ChromaticEntry {
                color: c.color.as_str(),
                selector: c.selector.as_str(),
                rgb,
                area: c.area,
            })
        })
        .collect();
    let rgbs: Vec<SrgbColor> = chromatic.iter().map(|c| c.rgb).collect();
    if chromatic.len() > 16 || (chromatic.len() > 8 && looks_sequential(&rgbs)) {
        return None;
    }
    Some(chromatic)
}
