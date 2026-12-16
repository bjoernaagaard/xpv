//! Chart and table measurements shared by rendered rules.

use crate::color::{SrgbColor, looks_sequential, parse_css_color};
use crate::facts::DomView;
use crate::ir::{AreaPx, MarkKind, Ratio};
use crate::probe_metrics::{ChartFacts, MeasuredFigure, MeasuredTable, PageRect, TableColumn};
use regex::Regex;
use std::sync::LazyLock;

#[derive(Debug)]
pub(super) struct ChartContext<'a> {
    pub(super) index: usize,
    pub(super) figure: &'a MeasuredFigure,
    pub(super) facts: &'a ChartFacts,
    pub(super) texts: &'a [&'a str],
    pub(super) distinct_panels: Vec<&'a PageRect>,
    pub(super) year_span: Option<f64>,
    pub(super) dom: &'a DomView<'a>,
}

impl<'a> ChartContext<'a> {
    pub(super) fn new(
        index: usize,
        figure: &'a MeasuredFigure,
        facts: &'a ChartFacts,
        dom: &'a DomView<'a>,
    ) -> Self {
        Self {
            index,
            figure,
            facts,
            texts: &dom.figure_texts[index],
            distinct_panels: distinct_panels(facts),
            year_span: year_span(facts),
            dom,
        }
    }
}

#[derive(Debug)]
pub(super) struct TableContext<'a> {
    pub(super) table: &'a MeasuredTable,
    pub(super) numeric_cols: Vec<&'a TableColumn>,
    pub(super) numeric_table: bool,
}

impl<'a> TableContext<'a> {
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

#[derive(Debug, Clone, Copy)]
pub(super) struct ChromaticEntry<'a> {
    pub(super) color: &'a str,
    pub(super) selector: &'a str,
    pub(super) rgb: SrgbColor,
    pub(super) area: AreaPx,
}

static YEAR_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(19|20)\d{2}$").expect("year regex"));

static MONTH_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)[a-z]*\.?( \d{1,4})?$|^(mon|tue|wed|thu|fri|sat|sun)[a-z]*$|^q[1-4]( \d{4})?$|^\d{4} ?q[1-4]$|^\d{4}-W\d{2}$")
        .expect("month regex")
});

/// ISO dates, UTC/local timestamps (`2026-12-15 13:00`, `2026-12-15T13:00:00Z`),
/// short month-day timestamps (`12-15 13:00`), slash dates (`16/12/2026`), and clock times (`13:00`).
static TEMPORAL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^(?:\d{4}-\d{2}(?:-\d{2})?(?:[T ]\d{2}:\d{2}(?::\d{2})?(?:\.\d+)?(?:Z| ?UTC|[+-]\d{2}:?\d{2})?)?|\d{2}-\d{2}[T ]\d{2}:\d{2}(?::\d{2})?|\d{1,2}/\d{1,2}/\d{2,4}(?:[T ]\d{2}:\d{2}(?::\d{2})?)?|\d{1,2}:\d{2}(?::\d{2})?(?: ?(?:Z|UTC|am|pm))?)$",
    )
    .expect("temporal regex")
});

/// Parenthesized or bracketed unit expression inside a chart title, such as `(EUR/MWh)` or `(MW)`.
static TITLE_UNIT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)[\(\[]\s*(?:[^()\[\]]*[/€$£%°][^()\[\]]*|(?:MWh|GWh|TWh|kWh|Wh|MW|GW|TW|kW|W|Hz|kHz|MHz|GHz|EUR|USD|GBP|CHF|NOK|SEK|DKK|JPY|CNY|kg|mg|km|cm|mm|ms|ns|us|bps|ppm|ppb|bar|Pa|kPa|MPa|mol|K|m|g|s|L|t|kt|Mt|Gt|index|ratio|count|share|rate|pct))\s*[\)\]]",
    )
    .expect("title unit regex")
});

pub(super) static CURRENCY_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(eur|usd|gbp|nok|sek|dkk|chf|euros?|dollars?|pounds?)\b|[€$£]")
        .expect("currency regex")
});

pub(super) fn any_text(texts: &[&str], re: &Regex) -> bool {
    texts.iter().any(|t| re.is_match(t))
}

/// Ties are allowed when a chart or table is ranked by value in either direction.
pub(super) fn is_value_sorted(values: &[f64]) -> bool {
    values.is_sorted() || values.is_sorted_by(|left, right| left >= right)
}

/// Repeated categories are common in grouped bars, but a single category has no order.
pub(super) fn is_alphabetical<'a>(labels: impl Iterator<Item = &'a str>) -> bool {
    let mut distinct = false;
    labels.map(str::to_lowercase).is_sorted_by(|left, right| {
        distinct |= left != right;
        left <= right
    }) && distinct
}

/// Whether a label is a recognizable date, timestamp, clock time, or calendar period.
pub(super) fn is_temporal_label(label: &str) -> bool {
    let t = label.trim();
    YEAR_RE.is_match(t) || MONTH_RE.is_match(t) || TEMPORAL_RE.is_match(t)
}

/// Whether a category label has a natural numeric or calendar/temporal ordering.
pub(super) fn is_ordinal_label(label: &str) -> bool {
    let t = label.trim();
    t.parse::<f64>().is_ok() || is_temporal_label(t)
}

/// Whether a figure title already names a quantitative unit (e.g. `(EUR/MWh)`, `(MW)`, `(%)`).
pub(super) fn has_title_unit(title: &str) -> bool {
    TITLE_UNIT_RE.is_match(title)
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
fn distinct_panels(facts: &ChartFacts) -> Vec<&PageRect> {
    let mut out: Vec<&PageRect> = Vec::new();
    for p in &facts.panels {
        if !out.iter().any(|q| overlap_ratio(p, q) > Ratio(0.9)) {
            out.push(p);
        }
    }
    out
}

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
fn year_span(facts: &ChartFacts) -> Option<f64> {
    for axis in &facts.axes {
        let mut count = 0;
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for year in axis
            .labels
            .iter()
            .map(|l| l.trim())
            .filter(|l| YEAR_RE.is_match(l))
            .filter_map(|l| l.parse::<f64>().ok())
        {
            count += 1;
            lo = lo.min(year);
            hi = hi.max(year);
        }
        if count >= 2 && count * 2 >= axis.labels.len() {
            return Some(hi - lo);
        }
        if let Some([lo, hi]) = axis.domain
            && (1900.0..=2100.0).contains(&lo)
            && (1900.0..=2100.0).contains(&hi)
            && axis.title.as_deref().is_some_and(|t| {
                t.as_bytes()
                    .windows(4)
                    .any(|w| w.eq_ignore_ascii_case(b"year"))
            })
        {
            return Some((hi - lo).abs());
        }
    }
    None
}

pub(super) fn is_neutral(rgb: SrgbColor) -> bool {
    let max_c = rgb.r.max(rgb.g).max(rgb.b);
    let min_c = rgb.r.min(rgb.g).min(rgb.b);
    (max_c - min_c) < 0.08
}

/// Extracts categorical chromatic palette entries for one figure (skipping heatmaps/ramps
/// and figures whose chart adapter failed).
pub(super) fn extract_categorical_palette<'a>(
    dom: &'a DomView<'a>,
    figure: Option<usize>,
) -> Option<Vec<ChromaticEntry<'a>>> {
    if let Some(fig) = figure.and_then(|i| dom.metrics.figures.get(i)) {
        if fig.has_probe_error() {
            return None;
        }
        if fig
            .valid_facts()
            .is_some_and(|f| f.mark_count(&MarkKind::Cell) > 0 || !f.continuous_colors.is_empty())
        {
            return None;
        }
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

#[cfg(test)]
mod tests {
    use super::{ChartFacts, PageRect, Ratio, overlap_ratio, year_span};
    use serde_json::json;

    #[test]
    fn rectangle_coverage_boundaries() {
        let a = PageRect {
            x: 0.0,
            y: 0.0,
            width: 10.0,
            height: 10.0,
        };
        for (case, x, y, width, expected) in [
            ("same", 0.0, 0.0, 10.0, 1.0),
            ("quarter", 5.0, 5.0, 10.0, 0.25),
            ("contained", 0.0, 0.0, 2.0, 0.2),
            ("touching", 10.0, 0.0, 10.0, 0.0),
            ("empty", 0.0, 0.0, 0.0, 0.0),
        ] {
            let b = PageRect { x, y, width, ..a };
            assert_eq!(overlap_ratio(&a, &b), Ratio(expected), "{case}");
        }
    }

    #[test]
    fn year_span_boundaries() {
        for (case, axis, expected) in [
            ("one year", json!({"labels":["2000"]}), None),
            (
                "half years",
                json!({"labels":[" 2025","q","1990","r"]}),
                Some(35.0),
            ),
            (
                "minority",
                json!({"labels":["2000","2001","a","b","c"]}),
                None,
            ),
            (
                "year domain",
                json!({"title":"YEAR","domain":[2100,1900]}),
                Some(200.0),
            ),
            (
                "outside",
                json!({"title":"Year","domain":[1899,2000]}),
                None,
            ),
            (
                "not years",
                json!({"title":"Count","domain":[1990,2020]}),
                None,
            ),
        ] {
            let facts: ChartFacts = serde_json::from_value(json!({"axes":[axis]})).expect(case);
            assert_eq!(year_span(&facts), expected, "{case}");
        }
    }
}
