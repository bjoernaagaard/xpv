//! Chart and table rules over backend-neutral figure facts read by `probe_facts.js`.
//!
//! Each rule names one catalog finding id. A rule stays silent when its facts are
//! missing, so a backend that exposes less (a raster image, a canvas) raises fewer
//! findings instead of wrong ones.

use std::collections::{BTreeMap, BTreeSet};

use regex::Regex;
use std::sync::LazyLock;

use crate::catalog::{BookCatalog, Tier};
use crate::color::{contrast_ratio, oklab_distance, oklch, parse_css_color};
use crate::ir::{
    AxisDim, AxisSide, Deg, FigureKind, FindingId, MarkKind, Px, RuleSource, ScaleKind, SizeMode,
};
use crate::report::{
    AxisFacts, ChartFacts, DefectRule, DomMetrics, MeasuredFigure, MeasuredTable, PageRect,
    TableColumn, VisualDefect,
};

#[expect(clippy::expect_used, reason = "compile-time constant regex")]
static CURRENCY_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(eur|usd|gbp|nok|sek|dkk|chf|euros?|dollars?|pounds?)\b|[€$£]")
        .expect("currency regex")
});
#[expect(clippy::expect_used, reason = "compile-time constant regex")]
static DEFLATED_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(real|constant|inflation|deflated|adjusted)\b|\b(19|20)\d{2} (prices|euros?|dollars?|eur|usd)\b")
        .expect("deflated regex")
});
#[expect(clippy::expect_used, reason = "compile-time constant regex")]
static INTERVAL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)confidence|interval|standard (error|deviation)|\b(se|sd|ci|iqr)\b|±|percentile|quantile")
        .expect("interval regex")
});
#[expect(clippy::expect_used, reason = "compile-time constant regex")]
static SOURCE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\bsource[sd]?\b|\bdata (from|by)\b|\bdata:|\bcourtesy\b|\bbased on\b")
        .expect("source regex")
});
#[expect(clippy::expect_used, reason = "compile-time constant regex")]
static MISSING_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\bn/?a\b|missing|no data|not available|not published|no published")
        .expect("missing regex")
});
#[expect(clippy::expect_used, reason = "compile-time constant regex")]
static IDENTIFIER_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^([a-z][a-z0-9]*(_[a-z0-9]+)+|[a-z]+[A-Z][A-Za-z0-9]*)$")
        .expect("identifier regex")
});
#[expect(clippy::expect_used, reason = "compile-time constant regex")]
static PROJECTION_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)mercator|equirectangular|miller|natural earth|robinson")
        .expect("projection regex")
});
#[expect(clippy::expect_used, reason = "compile-time constant regex")]
static DENSITY_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\bdensity\b|\bdistribution\b|\bkde\b").expect("density regex")
});
#[expect(clippy::expect_used, reason = "compile-time constant regex")]
static NONNEGATIVE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)generation|load|demand|capacity|consumption|hours|count|share|volume|\b[GMkT]W\b|\bMWh\b|%")
        .expect("non-negative quantity regex")
});
#[expect(clippy::expect_used, reason = "compile-time constant regex")]
static YEAR_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(19|20)\d{2}$").expect("year regex"));
#[expect(clippy::expect_used, reason = "compile-time constant regex")]
static MONTH_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)[a-z]*\.?( \d{2,4})?$|^(mon|tue|wed|thu|fri|sat|sun)[a-z]*$|^q[1-4]( \d{4})?$|^\d{4}-\d{2}(-\d{2})?$|^\d{4} ?q[1-4]$")
        .expect("month regex")
});

/// Collects defects and applied rule IDs for one figure, all attributed to it.
struct FigureFindings<'a> {
    catalog: &'a BookCatalog,
    figure: usize,
    location: String,
    defects: Vec<VisualDefect>,
    applied: BTreeSet<FindingId>,
}

impl FigureFindings<'_> {
    fn apply(&mut self, rule_id: FindingId) {
        self.applied.insert(rule_id);
    }

    fn push(&mut self, rule_id: FindingId, tier: Tier, fix: &str, measured: String) {
        self.apply(rule_id);
        self.defects.push(
            VisualDefect::from_catalog(
                self.catalog,
                DefectRule {
                    rule_id,
                    tier,
                    source: RuleSource::Figure,
                    fix,
                },
                self.location.clone(),
                measured,
            )
            .in_figure(Some(self.figure)),
        );
    }
}

/// Output of evaluating all figures on a page: defects plus per-figure applied rule IDs.
pub(crate) struct FigureAnalysis {
    pub(crate) defects: Vec<VisualDefect>,
    pub(crate) applied_by_figure: Vec<BTreeSet<FindingId>>,
}

/// Evaluates every chart and table figure on the page against the catalog findings.
pub(crate) fn analyze_figures(metrics: &DomMetrics, catalog: &BookCatalog) -> FigureAnalysis {
    let mut defects = Vec::new();
    let mut applied_by_figure = Vec::with_capacity(metrics.figures.len());
    for (index, figure) in metrics.figures.iter().enumerate() {
        let mut out = FigureFindings {
            catalog,
            figure: index,
            location: format!("{} [{}]", figure.selector, figure.backend),
            defects: Vec::new(),
            applied: BTreeSet::new(),
        };
        if figure.kind == FigureKind::Table {
            for table in metrics.tables.iter().filter(|t| t.figure == Some(index)) {
                check_table(table, &mut out);
            }
        } else if let Some(facts) = &figure.facts {
            let texts = figure_texts(metrics, figure, facts, index);
            check_chart(figure, facts, &texts, &mut out);
            if facts.continuous_colors.is_empty() && mark(facts, &MarkKind::Cell) > 0 {
                let sampled: Vec<String> = metrics
                    .palette_colors
                    .iter()
                    .filter(|c| c.figure == Some(index))
                    .map(|c| c.color.clone())
                    .collect();
                check_continuous_colors(&sampled, StopOrder::Unordered, &mut out);
            }
        }
        defects.extend(out.defects);
        applied_by_figure.push(out.applied);
    }
    FigureAnalysis {
        defects,
        applied_by_figure,
    }
}

/// Every string drawn in or attached to a figure: DOM text, canvas text, and caption.
fn figure_texts(
    metrics: &DomMetrics,
    figure: &MeasuredFigure,
    facts: &ChartFacts,
    index: usize,
) -> Vec<String> {
    let mut texts: Vec<String> = metrics
        .text_items
        .iter()
        .filter(|t| t.figure == Some(index))
        .map(|t| t.text.clone())
        .collect();
    texts.extend(facts.texts.iter().cloned());
    texts.extend(facts.title.iter().cloned());
    texts.extend(figure.caption.iter().cloned());
    texts
}

fn any_text(texts: &[String], re: &Regex) -> bool {
    texts.iter().any(|t| re.is_match(t))
}

fn check_chart(
    figure: &MeasuredFigure,
    facts: &ChartFacts,
    texts: &[String],
    out: &mut FigureFindings<'_>,
) {
    check_integrity(facts, texts, out);
    check_uncertainty(facts, texts, out);
    check_ink(facts, out);
    check_form(facts, texts, out);
    check_words(figure, facts, texts, out);
    check_layout(facts, out);
}

fn mark(facts: &ChartFacts, kind: &MarkKind) -> usize {
    facts.mark_count(kind)
}

/// Value axis of a bar chart: the non-band axis of the panel holding the bars.
fn value_axis(facts: &ChartFacts) -> Option<&AxisFacts> {
    let has_band = |dim: AxisDim| {
        facts
            .axes
            .iter()
            .any(|a| a.dim == dim && a.scale == ScaleKind::Band)
    };
    let dim = if has_band(AxisDim::Y) && !has_band(AxisDim::X) {
        AxisDim::X
    } else {
        AxisDim::Y
    };
    facts
        .axes
        .iter()
        .find(|a| a.dim == dim && a.scale != ScaleKind::Band && a.side != AxisSide::Right)
}

fn check_bar_axis(facts: &ChartFacts, out: &mut FigureFindings<'_>) {
    let bars = mark(facts, &MarkKind::Bar) + mark(facts, &MarkKind::Area);
    if bars > 0
        && let Some(axis) = value_axis(facts)
    {
        out.apply(FindingId::LogScaleBars);
        if axis.scale == ScaleKind::Log {
            out.push(
                FindingId::LogScaleBars,
                Tier::Bad,
                "Draw bars on a linear axis from zero, or switch to dots on the log scale.",
                format!("{bars} bars on a log {} axis", axis.dim),
            );
        } else if let Some([lo, hi]) = axis.domain {
            out.apply(FindingId::NonZeroBaseline);
            let span = (hi - lo).abs().max(f64::EPSILON);
            if lo.min(hi) > span * 0.01 || lo.max(hi) < -span * 0.01 {
                out.push(
                    FindingId::NonZeroBaseline,
                    Tier::Wrong,
                    "Start the bar axis at zero, or show the values as dots.",
                    format!("{bars} bars on a {} axis from {lo} to {hi}", axis.dim),
                );
            }
        }
    }
}

fn check_integrity(facts: &ChartFacts, texts: &[String], out: &mut FigureFindings<'_>) {
    check_bar_axis(facts, out);
    let lefts: Vec<&AxisFacts> = facts
        .axes
        .iter()
        .filter(|a| a.dim == AxisDim::Y && a.side == AxisSide::Left)
        .collect();
    if !lefts.is_empty() {
        out.apply(FindingId::DualAxis);
    }
    if let Some(right) = facts
        .axes
        .iter()
        .find(|a| a.dim == AxisDim::Y && a.side == AxisSide::Right)
        && lefts
            .iter()
            .any(|l| same_panel(facts, l.panel, right.panel))
    {
        out.push(
            FindingId::DualAxis,
            Tier::Wrong,
            "Split the two measures into aligned panels with their own axes.",
            format!(
                "left and right y axes ({:?} and {:?})",
                lefts[0].title.as_deref().unwrap_or("untitled"),
                right.title.as_deref().unwrap_or("untitled")
            ),
        );
    }
    if !facts.marks.is_empty() || facts.three_d {
        out.apply(FindingId::ExtraDimensions);
    }
    if facts.three_d {
        out.push(
            FindingId::ExtraDimensions,
            Tier::Bad,
            "Draw the data in two dimensions; drop perspective and depth.",
            "chart uses a 3D scene".to_string(),
        );
    }
    let diameter_scaled = facts.points.size_mode == Some(SizeMode::Diameter)
        || facts.points.size_exponent.is_some_and(|e| e > 0.75);
    if facts.points.sizes_vary {
        out.apply(FindingId::DistortedSize);
        if diameter_scaled {
            out.push(
                FindingId::DistortedSize,
                Tier::Wrong,
                "Scale marker area, not diameter, with the value (sizemode area or sqrt scale).",
                "marker diameter grows with the value".to_string(),
            );
        }
    }
    if let Some(proj) = &facts.projection
        && mark(facts, &MarkKind::Geo) > 0
    {
        out.apply(FindingId::NonEqualAreaChoropleth);
        if PROJECTION_RE.is_match(proj) {
            out.push(
                FindingId::NonEqualAreaChoropleth,
                Tier::Wrong,
                "Use an equal-area projection (Equal Earth, Albers) for shaded regions.",
                format!("choropleth on a {proj} projection"),
            );
        }
    }
    check_money_and_context(facts, texts, out);
}

fn same_panel(facts: &ChartFacts, a: usize, b: usize) -> bool {
    if a == b {
        return true;
    }
    match (facts.panels.get(a), facts.panels.get(b)) {
        (Some(p), Some(q)) => overlap_ratio(p, q) > 0.9,
        _ => false,
    }
}

/// Panels that occupy distinct screen regions (layered charts repeat the same plot rect).
fn distinct_panels(facts: &ChartFacts) -> Vec<&PageRect> {
    let mut out: Vec<&PageRect> = Vec::new();
    for p in &facts.panels {
        if !out.iter().any(|q| overlap_ratio(p, q) > 0.9) {
            out.push(p);
        }
    }
    out
}

fn overlap_ratio(a: &PageRect, b: &PageRect) -> f64 {
    let w = (a.x + a.width).min(b.x + b.width) - a.x.max(b.x);
    let h = (a.y + a.height).min(b.y + b.height) - a.y.max(b.y);
    if w <= 0.0 || h <= 0.0 {
        return 0.0;
    }
    (w * h) / (a.width * a.height).max(f64::EPSILON)
}

/// Year span shown on a time-like axis, from year tick labels or a year-valued domain.
fn year_span(facts: &ChartFacts) -> Option<(usize, f64)> {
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

fn check_money_and_context(facts: &ChartFacts, texts: &[String], out: &mut FigureFindings<'_>) {
    let span = year_span(facts);
    let money_titles: Vec<&str> = facts
        .axes
        .iter()
        .filter_map(|a| a.title.as_deref())
        .chain(facts.title.as_deref())
        .filter(|t| CURRENCY_RE.is_match(t))
        .collect();
    if let Some((_, years)) = span {
        out.apply(FindingId::MissingContext);
        if years >= 5.0 && !money_titles.is_empty() {
            out.apply(FindingId::UndeflatedMoney);
            if !any_text(texts, &DEFLATED_RE) {
                out.push(FindingId::UndeflatedMoney, Tier::Wrong, "Deflate money to constant prices and say so in the axis title (for example \"2025 euros\").", format!("money ({}) over {years:.0} years in nominal units", money_titles[0]));
            }
        }
        let data_marks = facts.bars.len() + facts.points.count;
        if years <= 3.0 && (1..=3).contains(&data_marks) {
            out.push(
                FindingId::MissingContext,
                Tier::Wrong,
                "Show the years before and after, so the change has a baseline.",
                format!("{data_marks} values over {years:.0} years"),
            );
        }
    }
}

fn check_uncertainty(facts: &ChartFacts, texts: &[String], out: &mut FigureFindings<'_>) {
    if facts.error_bars > 0 {
        out.apply(FindingId::UnlabeledErrorBars);
        out.apply(FindingId::DynamitePlot);
        if !any_text(texts, &INTERVAL_RE) {
            out.push(FindingId::UnlabeledErrorBars, Tier::Bad, "State what the bars show (95% confidence interval, standard error, standard deviation).", format!("{} error bars without a stated meaning", facts.error_bars));
        }
        if !facts.bars.is_empty() {
            out.push(
                FindingId::DynamitePlot,
                Tier::Bad,
                "Show the estimate as a dot with its interval, or show the observations.",
                format!(
                    "{} error bars on {} bars",
                    facts.error_bars,
                    facts.bars.len()
                ),
            );
        }
    }
    if let Some(min) = facts.group_sizes.iter().min()
        && mark(facts, &MarkKind::Violin) > 0
    {
        out.apply(FindingId::SparseViolin);
        if *min < 15 {
            out.push(
                FindingId::SparseViolin,
                Tier::Bad,
                "Show the points (strip or beeswarm) when a group has fewer than 15 observations.",
                format!("violin over {min} observations"),
            );
        }
    }
    if facts.points.count >= 1000 {
        out.apply(FindingId::OverplottedScatter);
        if facts.points.min_opacity > 0.75 {
            out.push(
                FindingId::OverplottedScatter,
                Tier::Bad,
                "Use transparency, smaller points, binning, or a 2D density for dense scatter plots.",
                format!("{} opaque points", facts.points.count),
            );
        }
    }
    check_histograms(facts, out);
    check_density_bounds(facts, texts, out);
}

/// A density over a quantity that cannot be negative, drawn below zero.
fn check_density_bounds(facts: &ChartFacts, texts: &[String], out: &mut FigureFindings<'_>) {
    let density = mark(facts, &MarkKind::Area) + facts.lines.len() > 0
        && texts
            .iter()
            .chain(facts.axes.iter().filter_map(|a| a.title.as_ref()))
            .any(|t| DENSITY_RE.is_match(t));
    if !density {
        return;
    }
    if let Some(axis) = facts
        .axes
        .iter()
        .find(|a| a.dim == AxisDim::X && a.domain.is_some() && a.title.is_some())
        && let (Some([lo, _]), Some(title)) = (axis.domain, axis.title.as_deref())
        && NONNEGATIVE_RE.is_match(title)
        && !CURRENCY_RE.is_match(title)
    {
        out.apply(FindingId::KdeBoundaryLeak);
        if lo < 0.0 {
            out.push(
                FindingId::KdeBoundaryLeak,
                Tier::Wrong,
                "Bound the density at the physical limit (reflect or truncate at zero).",
                format!("density of \"{title}\" drawn down to {lo}"),
            );
        }
    }
}

/// Two or more bar colours whose bins share x positions: stacked or overlaid histograms.
fn check_histograms(facts: &ChartFacts, out: &mut FigureFindings<'_>) {
    let drawn: Vec<_> = facts.bars.iter().filter(|b| b.width > 0.5).collect();
    let fills: BTreeSet<&str> = drawn.iter().filter_map(|b| b.fill.as_deref()).collect();
    if facts.overlaid_bar_groups >= 2 {
        out.push(
            FindingId::StackedOrOverlappingHistogram,
            Tier::Bad,
            "Compare distributions with density lines, small multiples, or mirrored histograms.",
            format!(
                "{} bar series stacked or overlaid on shared bins",
                facts.overlaid_bar_groups
            ),
        );
        return;
    }
    if drawn.len() < 10 {
        return;
    }
    let mut contiguous = 0;
    let mut groups: BTreeMap<(usize, Option<&str>), Vec<_>> = BTreeMap::new();
    for b in &drawn {
        groups
            .entry((b.panel.unwrap_or(0), b.fill.as_deref()))
            .or_default()
            .push(*b);
    }
    for group in groups.values_mut() {
        group.sort_by(|a, b| a.x.total_cmp(&b.x));
        contiguous += group
            .windows(2)
            .filter(|w| (w[1].x - (w[0].x + w[0].width)).abs() < 1.5)
            .count();
    }
    if contiguous * 3 >= drawn.len() {
        out.apply(FindingId::StackedOrOverlappingHistogram);
    }
    if fills.len() < 2 {
        return;
    }
    let shared = drawn.iter().enumerate().any(|(i, a)| {
        drawn.iter().skip(i + 1).any(|b| {
            let overlap = (a.x + a.width).min(b.x + b.width) - a.x.max(b.x);
            a.panel == b.panel && a.fill != b.fill && overlap > 0.5 * a.width.min(b.width)
        })
    });
    if shared && contiguous * 3 >= drawn.len() {
        out.push(
            FindingId::StackedOrOverlappingHistogram,
            Tier::Bad,
            "Compare distributions with density lines, small multiples, or mirrored histograms.",
            format!("{} histogram groups share bins", fills.len()),
        );
    }
}

fn check_ink(facts: &ChartFacts, out: &mut FigureFindings<'_>) {
    out.apply(FindingId::DefaultTemplate);
    if let Some(bg) = facts.background.as_deref().and_then(parse_css_color) {
        let (l, c, _) = oklch(bg);
        if l < 0.97 && l > 0.3 && c < 0.1 {
            out.push(
                FindingId::DefaultTemplate,
                Tier::Ugly,
                "Use a white plot background and drop the software's default styling.",
                format!(
                    "tinted plot background {}",
                    facts.background.as_deref().unwrap_or_default()
                ),
            );
        }
    }
    if !facts.panels.is_empty() || facts.frame {
        out.apply(FindingId::BoxedFrame);
    }
    if facts.frame {
        out.push(
            FindingId::BoxedFrame,
            Tier::Ugly,
            "Remove the box around the plot; keep only the axis lines that carry scales.",
            "plot drawn inside a full frame".to_string(),
        );
    }
    check_grid(facts, out);
    if !facts.bars.is_empty() || mark(facts, &MarkKind::Area) > 0 || facts.pattern {
        out.apply(FindingId::PatternFill);
    }
    if facts.pattern {
        out.push(
            FindingId::PatternFill,
            Tier::Ugly,
            "Use flat fills told apart by colour or direct labels, not hatching.",
            "hatched or patterned fills".to_string(),
        );
    }
    if !facts.marks.is_empty() || facts.gauge {
        out.apply(FindingId::DecorativeGauge);
    }
    if facts.gauge {
        out.push(
            FindingId::DecorativeGauge,
            Tier::Ugly,
            "Show the number with a reference value or a bullet bar instead of a gauge.",
            "gauge indicator".to_string(),
        );
    }
    let boxes = mark(facts, &MarkKind::Box);
    if boxes > 0 || (mark(facts, &MarkKind::Rule) > 0 && mark(facts, &MarkKind::Point) > 0) {
        out.apply(FindingId::HeavyBoxPlot);
    }
    if boxes > 0 {
        out.push(
            FindingId::HeavyBoxPlot,
            Tier::Ugly,
            "Draw a quartile plot: whisker lines with a gap or dot for the middle half.",
            format!("{boxes} filled boxes"),
        );
    }
    if facts.lines.iter().any(|l| l.points >= 3) {
        out.apply(FindingId::ThickLine);
    }
    let widest = facts
        .lines
        .iter()
        .filter(|l| l.points >= 3)
        .map(|l| l.width.value())
        .fold(0.0, f64::max);
    if widest > 4.0 {
        out.push(
            FindingId::ThickLine,
            Tier::Ugly,
            "Thin the data lines to 1.5-2.5px.",
            format!("{widest:.1}px data line"),
        );
    }
    check_redundant_color(facts, out);
    check_compound_colors(facts, out);
}

/// The same category drawn in different colours in different panels.
fn check_compound_colors(facts: &ChartFacts, out: &mut FigureFindings<'_>) {
    if distinct_panels(facts).len() < 2 {
        return;
    }
    let mut colours: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    let mut panels: BTreeSet<usize> = BTreeSet::new();
    for bar in &facts.bars {
        if let (Some(label), Some(fill)) = (bar.label.as_deref(), bar.fill.as_deref()) {
            colours.entry(label).or_default().insert(fill);
            panels.insert(bar.panel.unwrap_or(0));
        }
    }
    if panels.len() < 2 {
        return;
    }
    out.apply(FindingId::InconsistentCompoundColors);
    if let Some((label, fills)) = colours.iter().find(|(_, f)| f.len() > 1) {
        out.push(
            FindingId::InconsistentCompoundColors,
            Tier::Bad,
            "Keep each category's colour identical across all panels.",
            format!("\"{label}\" drawn in {} colours across panels", fills.len()),
        );
    }
}

fn check_grid(facts: &ChartFacts, out: &mut FigureFindings<'_>) {
    let x_grid = facts.axes.iter().any(|a| a.dim == AxisDim::X && a.grid);
    let y_grid = facts.axes.iter().any(|a| a.dim == AxisDim::Y && a.grid);
    if x_grid || y_grid {
        out.apply(FindingId::HeavyGrid);
    }
    let dark_grid = facts.axes.iter().filter(|a| a.grid).find_map(|a| {
        let c = parse_css_color(a.grid_color.as_deref()?)?;
        let white = parse_css_color("#ffffff")?;
        (contrast_ratio(c, white) > 2.5).then(|| a.grid_color.clone().unwrap_or_default())
    });
    if (x_grid && y_grid) || dark_grid.is_some() {
        let what = dark_grid.map_or_else(
            || "grid lines in both directions".to_string(),
            |c| format!("dark grid lines ({c})"),
        );
        out.push(
            FindingId::HeavyGrid,
            Tier::Ugly,
            "Keep only faint grid lines in the direction the reader compares.",
            what,
        );
    }
}

fn check_redundant_color(facts: &ChartFacts, out: &mut FigureFindings<'_>) {
    let mut by_panel: BTreeMap<usize, Vec<&str>> = BTreeMap::new();
    for bar in &facts.bars {
        if let Some(fill) = bar.fill.as_deref() {
            by_panel
                .entry(bar.panel.unwrap_or(0))
                .or_default()
                .push(fill);
        }
    }
    if facts.legend.is_some() {
        return;
    }
    if by_panel.values().any(|fills| fills.len() >= 3) {
        out.apply(FindingId::RedundantColor);
    }
    for fills in by_panel.values() {
        let distinct: BTreeSet<&str> = fills.iter().copied().collect();
        if fills.len() >= 3 && distinct.len() == fills.len() {
            out.push(
                FindingId::RedundantColor,
                Tier::Ugly,
                "Use one colour for all bars; the axis already names each category.",
                format!("{} bars in {} colours", fills.len(), distinct.len()),
            );
            return;
        }
    }
}

fn check_form(facts: &ChartFacts, texts: &[String], out: &mut FigureFindings<'_>) {
    if mark(facts, &MarkKind::Arc) >= 2 || !facts.bars.is_empty() {
        out.apply(FindingId::PieChart);
    }
    if mark(facts, &MarkKind::Arc) >= 2 {
        out.push(
            FindingId::PieChart,
            Tier::Bad,
            "Show the shares as sorted bars or a table.",
            format!("pie with {} wedges", mark(facts, &MarkKind::Arc)),
        );
    }
    let data_marks = facts.bars.len() + facts.points.count;
    let summaries =
        mark(facts, &MarkKind::Rule) + mark(facts, &MarkKind::Box) + mark(facts, &MarkKind::Violin);
    if data_marks > 0
        && facts.lines.is_empty()
        && mark(facts, &MarkKind::Cell) == 0
        && facts.error_bars == 0
        && summaries == 0
    {
        out.apply(FindingId::SmallDataChart);
        if (1..=4).contains(&data_marks) {
            out.push(
                FindingId::SmallDataChart,
                Tier::Ugly,
                "Write four or fewer numbers as text or a small table.",
                format!("{data_marks} values drawn"),
            );
        }
    }
    if facts.animated || distinct_panels(facts).len() >= 2 {
        out.apply(FindingId::AnimationInsteadOfMultiples);
    }
    if facts.animated {
        out.push(
            FindingId::AnimationInsteadOfMultiples,
            Tier::Bad,
            "Show the frames side by side as small multiples on shared scales.",
            "animated frames or timeline".to_string(),
        );
    }
    check_free_facets(facts, out);
    let order = if facts.continuous_ordered {
        StopOrder::Scale
    } else {
        StopOrder::Unordered
    };
    check_continuous_colors(&facts.continuous_colors, order, out);
    if facts.lines.iter().any(|l| l.points >= 3) {
        out.apply(FindingId::SmoothedData);
    }
    if facts.lines.iter().any(|l| l.curved && l.points >= 3) {
        out.push(
            FindingId::SmoothedData,
            Tier::Bad,
            "Connect observations with straight segments and show the points.",
            "spline-smoothed line".to_string(),
        );
    }
    check_excess_ticks(facts, out);
    check_alphabetical(facts, out);
    check_zero_missing(facts, texts, out);
}

fn check_excess_ticks(facts: &ChartFacts, out: &mut FigureFindings<'_>) {
    if !facts.axes.is_empty() {
        out.apply(FindingId::ExcessTicks);
    }
    for axis in &facts.axes {
        let length = facts.panels.get(axis.panel).map_or(0.0, |p| {
            if axis.dim == AxisDim::X {
                p.width
            } else {
                p.height
            }
        });
        let per_100 = if length > 0.0 {
            axis_ticks(axis) * 100.0 / length
        } else {
            0.0
        };
        if axis_ticks(axis) > 30.0 || per_100 > 6.0 {
            out.push(
                FindingId::ExcessTicks,
                Tier::Ugly,
                "Label fewer ticks (5-10 per axis) at round values.",
                format!(
                    "{} ticks on the {} axis ({per_100:.1} per 100px)",
                    axis.ticks, axis.dim
                ),
            );
            break;
        }
    }
}

fn axis_ticks(axis: &AxisFacts) -> f64 {
    f64::from(u32::try_from(axis.ticks).unwrap_or(u32::MAX))
}

fn check_free_facets(facts: &ChartFacts, out: &mut FigureFindings<'_>) {
    let mut domains: BTreeMap<usize, [f64; 2]> = BTreeMap::new();
    for axis in facts
        .axes
        .iter()
        .filter(|a| a.dim == AxisDim::Y && a.side == AxisSide::Left && a.overlaying.is_none())
    {
        if let Some(d) = axis.domain {
            domains.entry(axis.panel).or_insert(d);
        }
    }
    if facts.panels.len() < 2 || domains.len() < 2 {
        return;
    }
    out.apply(FindingId::FreeFacetScales);
    let list: Vec<[f64; 2]> = domains.into_values().collect();
    let first = list[0];
    let span = (first[1] - first[0]).abs().max(f64::EPSILON);
    if list
        .iter()
        .any(|d| ((d[0] - first[0]).abs() + (d[1] - first[1]).abs()) / span > 0.1)
    {
        out.push(
            FindingId::FreeFacetScales,
            Tier::Bad,
            "Share the value scale across panels so equal heights mean equal values.",
            format!("{} panels with different y ranges", list.len()),
        );
    }
}

/// A rainbow scale: hue sweeps widely while lightness does not change monotonically.
/// Whether colour stops come in scale order (gradient stops) or as an unordered set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StopOrder {
    Scale,
    Unordered,
}

fn check_continuous_colors(stops: &[String], order: StopOrder, out: &mut FigureFindings<'_>) {
    let colors: Vec<(f64, f64, f64)> = stops
        .iter()
        .filter_map(|c| parse_css_color(c))
        .map(oklch)
        .collect();
    if colors.len() < 5 {
        return;
    }
    out.apply(FindingId::RainbowColorscale);
    if is_ordered_lightness_scale(&colors, order) {
        return;
    }
    out.push(
        FindingId::RainbowColorscale,
        Tier::Bad,
        "Use a perceptually ordered scale such as viridis or a single-hue ramp.",
        format!(
            "{} colour stops sweep hue without ordered lightness",
            colors.len()
        ),
    );
}

fn is_ordered_lightness_scale(colors: &[(f64, f64, f64)], order: StopOrder) -> bool {
    let ordered = order == StopOrder::Scale;
    let chromatic: Vec<&(f64, f64, f64)> = colors.iter().filter(|c| c.1 > 0.04).collect();
    if chromatic.len() < 4 {
        return true;
    }
    let mut seq: Vec<(f64, f64, f64)> = colors.to_vec();
    if !ordered {
        seq.sort_by(|a, b| a.0.total_cmp(&b.0));
    }
    let hues: Vec<f64> = seq.iter().filter(|c| c.1 > 0.04).map(|c| c.2).collect();
    let mut travel = 0.0;
    for w in hues.windows(2) {
        let d = (w[1] - w[0]).rem_euclid(360.0);
        travel += d.min(360.0 - d);
    }
    if ordered {
        let lightness: Vec<f64> = seq.iter().map(|c| c.0).collect();
        let total: f64 = lightness.windows(2).map(|w| (w[1] - w[0]).abs()).sum();
        let net = (lightness[lightness.len() - 1] - lightness[0]).abs();
        return travel < 200.0 || total <= net * 1.3 + 0.05;
    }
    let mut net_hue = 0.0;
    for w in hues.windows(2) {
        let d = (w[1] - w[0] + 540.0).rem_euclid(360.0) - 180.0;
        net_hue += d;
    }
    travel < 200.0 || travel <= f64::abs(net_hue) * 1.3 + 20.0
}

fn is_ordinal_label(label: &str) -> bool {
    let t = label.trim();
    t.parse::<f64>().is_ok() || YEAR_RE.is_match(t) || MONTH_RE.is_match(t)
}

fn check_alphabetical(facts: &ChartFacts, out: &mut FigureFindings<'_>) {
    let mut bars: Vec<_> = facts.bars.iter().filter(|b| b.label.is_some()).collect();
    if bars.len() < 5
        || bars
            .iter()
            .any(|b| is_ordinal_label(b.label.as_deref().unwrap_or_default()))
    {
        return;
    }
    out.apply(FindingId::AlphabeticalOrder);
    let horizontal = bars.iter().all(|b| b.width > b.height) && bars.iter().any(|b| b.width > 0.0);
    if bars.iter().all(|b| b.width > 0.0) {
        if horizontal {
            bars.sort_by(|a, b| a.y.total_cmp(&b.y));
        } else {
            bars.sort_by(|a, b| a.x.total_cmp(&b.x));
        }
    }
    let labels: Vec<String> = bars
        .iter()
        .map(|b| b.label.clone().unwrap_or_default().to_lowercase())
        .collect();
    let values: Vec<f64> = bars
        .iter()
        .map(|b| {
            b.value
                .unwrap_or(if horizontal { b.width } else { b.height })
        })
        .collect();
    let alphabetical = labels.windows(2).all(|w| w[0] < w[1]);
    let monotonic =
        values.windows(2).all(|w| w[0] >= w[1]) || values.windows(2).all(|w| w[0] <= w[1]);
    if alphabetical && !monotonic {
        out.push(
            FindingId::AlphabeticalOrder,
            Tier::Bad,
            "Sort the bars by value unless the categories have a natural order.",
            format!("{} bars in alphabetical order", bars.len()),
        );
    }
}

fn check_zero_missing(facts: &ChartFacts, texts: &[String], out: &mut FigureFindings<'_>) {
    if !facts.axes.iter().any(|a| a.scale == ScaleKind::Band) {
        return;
    }
    if facts.bars.iter().any(|b| {
        b.label
            .as_deref()
            .is_some_and(|l| l.trim().parse::<f64>().is_ok())
    }) {
        return;
    }
    let zero = facts
        .bars
        .iter()
        .filter(|b| {
            b.value
                .map_or(b.width > 2.0 && b.height < 0.5, |v| v == 0.0)
        })
        .count();
    if zero > 0 {
        out.apply(FindingId::ZeroMissingAmbiguity);
    }
    if zero > 0 && !any_text(texts, &MISSING_RE) {
        out.push(
            FindingId::ZeroMissingAmbiguity,
            Tier::Wrong,
            "Mark missing values explicitly (n/a) so they differ from a zero bar.",
            format!("{zero} empty bars without a missing-value note"),
        );
    }
}

fn check_words(
    figure: &MeasuredFigure,
    facts: &ChartFacts,
    texts: &[String],
    out: &mut FigureFindings<'_>,
) {
    check_legends(facts, out);
    if facts.axes.iter().any(|a| a.title.is_some()) {
        out.apply(FindingId::ColumnNameLabel);
    }
    let raw: Vec<&str> = facts
        .axes
        .iter()
        .filter_map(|a| a.title.as_deref())
        .filter(|t| IDENTIFIER_RE.is_match(t.trim()))
        .collect();
    if let Some(name) = raw.first() {
        out.push(
            FindingId::ColumnNameLabel,
            Tier::Ugly,
            "Spell out axis titles in words with units.",
            format!("axis titled with column name \"{name}\""),
        );
    }
    let cartesian = facts.axes.iter().any(|a| a.dim == AxisDim::X)
        && facts.axes.iter().any(|a| a.dim == AxisDim::Y);
    let titled = |dim: AxisDim| {
        facts
            .axes
            .iter()
            .any(|a| a.dim == dim && a.title.as_deref().is_some_and(|t| !t.trim().is_empty()))
    };
    if cartesian && mark(facts, &MarkKind::Cell) == 0 {
        out.apply(FindingId::MissingLabels);
        if !titled(AxisDim::X) || !titled(AxisDim::Y) {
            let missing = if titled(AxisDim::X) { "y" } else { "x" };
            out.push(
                FindingId::MissingLabels,
                Tier::Bad,
                "Title every axis with the quantity and its unit.",
                format!("{missing} axis has no title"),
            );
        }
    }
    out.apply(FindingId::MissingTitle);
    let caption_title = figure
        .caption
        .as_deref()
        .is_some_and(|c| !SOURCE_RE.is_match(c) || c.len() > 120);
    if facts.title.as_deref().is_none_or(|t| t.trim().is_empty()) && !caption_title {
        out.push(
            FindingId::MissingTitle,
            Tier::Bad,
            "Add a title that states what the chart shows.",
            "chart has no title".to_string(),
        );
    }
    out.apply(FindingId::MissingSource);
    if !any_text(texts, &SOURCE_RE) {
        out.push(
            FindingId::MissingSource,
            Tier::Bad,
            "Add a source note under the chart.",
            "no source note".to_string(),
        );
    }
    check_virtual_texts(facts, out);
}

fn check_legends(facts: &ChartFacts, out: &mut FigureFindings<'_>) {
    let multi_panel = distinct_panels(facts).len() >= 2;
    if !multi_panel && facts.lines.len() >= 2 {
        out.apply(FindingId::LegendInsteadOfLabels);
        if let Some(legend) = &facts.legend
            && legend.entries.len() >= 2
            && !facts.direct_labels
        {
            out.push(
                FindingId::LegendInsteadOfLabels,
                Tier::Bad,
                "Label each line at its end instead of using a legend.",
                format!(
                    "legend with {} entries for {} lines",
                    legend.entries.len(),
                    facts.lines.len()
                ),
            );
        }
    }
    check_legend_order(facts, out);
    if let Some(legend) = &facts.legend {
        out.apply(FindingId::LegendInsidePlot);
        let rect = PageRect {
            x: legend.x,
            y: legend.y,
            width: legend.width,
            height: legend.height,
        };
        if facts.panels.iter().any(|p| overlap_ratio(&rect, p) > 0.3) {
            out.push(
                FindingId::LegendInsidePlot,
                Tier::Bad,
                "Move the legend outside the data region or label the data directly.",
                "legend box overlaps the plot area".to_string(),
            );
        }
    }
}

fn check_legend_order(facts: &ChartFacts, out: &mut FigureFindings<'_>) {
    let Some(legend) = &facts.legend else { return };
    if facts.lines.len() < 3 {
        return;
    }
    let same = |a: &str, b: &str| match (parse_css_color(a), parse_css_color(b)) {
        (Some(x), Some(y)) => oklab_distance(x, y) < 0.03,
        _ => false,
    };
    let legend_colors: Vec<&str> = legend
        .entries
        .iter()
        .filter_map(|e| e.color.as_deref())
        .collect();
    let line_order: Vec<usize> = if distinct_panels(facts).len() > 1 {
        let mut by_idx: BTreeMap<usize, Vec<f64>> = BTreeMap::new();
        for l in &facts.lines {
            if let Some(pos) = legend_colors
                .iter()
                .position(|c| l.color.as_deref().is_some_and(|lc| same(lc, c)))
            {
                by_idx.entry(pos).or_default().push(l.end_y);
            }
        }
        let mut means: Vec<(usize, f64)> = by_idx
            .into_iter()
            .map(|(idx, ys)| {
                let n = f64::from(u32::try_from(ys.len()).unwrap_or(1));
                (idx, ys.iter().sum::<f64>() / n)
            })
            .collect();
        means.sort_by(|a, b| a.1.total_cmp(&b.1));
        means.into_iter().map(|(idx, _)| idx).collect()
    } else {
        let mut lines: Vec<_> = facts.lines.iter().collect();
        lines.sort_by(|a, b| a.end_y.total_cmp(&b.end_y));
        lines
            .iter()
            .filter_map(|l| {
                legend_colors
                    .iter()
                    .position(|c| l.color.as_deref().is_some_and(|lc| same(lc, c)))
            })
            .collect()
    };
    if line_order.len() >= 3 {
        out.apply(FindingId::LegendOrderMismatch);
        if line_order.windows(2).any(|w| w[0] > w[1]) {
            out.push(
                FindingId::LegendOrderMismatch,
                Tier::Bad,
                "Order legend entries like the lines' end values, top to bottom.",
                format!("legend order {line_order:?} differs from line order"),
            );
        }
    }
}

/// Text that canvas libraries draw without DOM nodes, checked like DOM text.
fn check_virtual_texts(facts: &ChartFacts, out: &mut FigureFindings<'_>) {
    let white = parse_css_color("#ffffff");
    let mut seen = BTreeSet::new();
    for vt in facts.virtual_texts.iter().filter(|v| v.x.is_none()) {
        out.apply(FindingId::TinyAxisLabels);
        out.apply(FindingId::RotatedTicks);
        if vt.font_size_px < Px(9.0) && seen.insert("tiny") {
            out.push(
                FindingId::TinyAxisLabels,
                Tier::Bad,
                "Raise label font size to at least 11px for legibility.",
                format!(
                    "{:.1}px {} text \"{}\"",
                    vt.font_size_px.value(),
                    vt.role,
                    vt.text
                ),
            );
        }
        if vt.rotation_deg > Deg(15.0) && seen.insert("rotated") {
            out.push(
                FindingId::RotatedTicks,
                Tier::Bad,
                "Switch to horizontal bars or abbreviate labels so text reads horizontally.",
                format!(
                    "{:.0}deg {} text \"{}\"",
                    vt.rotation_deg.value(),
                    vt.role,
                    vt.text
                ),
            );
        }
        if let (Some(fg), Some(bg)) = (parse_css_color(&vt.color), white) {
            out.apply(FindingId::LowContrast);
            if contrast_ratio(fg, bg) < 4.5 && seen.insert("contrast") {
                out.push(
                    FindingId::LowContrast,
                    Tier::Bad,
                    "Darken text to reach at least 4.5:1 contrast.",
                    format!(
                        "{:.2}:1 contrast for {} text \"{}\"",
                        contrast_ratio(fg, bg),
                        vt.role,
                        vt.text
                    ),
                );
            }
        }
        let letters: Vec<char> = vt.text.chars().filter(|c| c.is_alphabetic()).collect();
        if letters.len() >= 10 {
            out.apply(FindingId::AllCapsText);
        }
        if letters.len() >= 10 && letters.iter().all(|c| c.is_uppercase()) && seen.insert("caps") {
            out.push(
                FindingId::AllCapsText,
                Tier::Ugly,
                "Use sentence case instead of all-caps for faster reading.",
                format!("ALL CAPS {} \"{}\"", vt.role, vt.text),
            );
        }
    }
}

fn check_layout(facts: &ChartFacts, out: &mut FigureFindings<'_>) {
    if facts.points.count > 0 {
        out.apply(FindingId::DataOnAxisLine);
        if facts.points.edge_touching >= 2 {
            out.push(
                FindingId::DataOnAxisLine,
                Tier::Bad,
                "Pad the axis ranges so points do not sit on the axis lines.",
                format!("{} points on the plot edge", facts.points.edge_touching),
            );
        }
    }
    // A band y axis with many categories (horizontal bars, one row each) needs the height.
    let long_horizontal_bars = facts
        .axes
        .iter()
        .any(|a| a.dim == AxisDim::Y && a.scale == ScaleKind::Band && a.ticks >= 8);
    let unique_panels = distinct_panels(facts);
    if let [panel] = unique_panels.as_slice()
        && mark(facts, &MarkKind::Arc) == 0
        && !long_horizontal_bars
    {
        out.apply(FindingId::VerticalAspectRatio);
        if panel.height > panel.width * 1.05 {
            out.push(
                FindingId::VerticalAspectRatio,
                Tier::Bad,
                "Make the plot wider than tall (about 1.5:1) unless the data need height.",
                format!("plot area {:.0}x{:.0}px", panel.width, panel.height),
            );
        }
    }
    // Step lines (supply curves) are all flat and vertical runs; banking does not apply.
    let is_step = |slopes: &[f64]| {
        let axis_aligned = slopes.iter().filter(|a| **a < 0.5 || **a > 89.5).count();
        axis_aligned * 10 > slopes.len() * 6
    };
    let mut slopes: Vec<f64> = facts
        .lines
        .iter()
        .filter(|l| !is_step(&l.slopes))
        .flat_map(|l| l.slopes.iter().copied())
        .collect();
    if slopes.len() >= 10 {
        out.apply(FindingId::PoorBanking);
        slopes.sort_by(f64::total_cmp);
        let median = slopes[slopes.len() / 2];
        let squashed = facts
            .panels
            .first()
            .is_some_and(|p| p.width > p.height * 5.0);
        if median < 4.0 || median > 80.0 || squashed {
            out.push(
                FindingId::PoorBanking,
                Tier::Bad,
                "Choose an aspect ratio that banks line segments towards 45 degrees.",
                format!("median line slope {median:.1} degrees"),
            );
        }
    }
}

fn check_table(table: &MeasuredTable, out: &mut FigureFindings<'_>) {
    let numeric_cols: Vec<_> = table
        .columns
        .iter()
        .skip(1)
        .filter(|c| c.numeric >= 3)
        .collect();
    let numeric_cells: usize = numeric_cols.iter().map(|c| c.numeric).sum();
    let body_cells: usize = table.columns.iter().skip(1).map(|c| c.texts.len()).sum();
    let numeric_table = numeric_cells >= 8 && numeric_cells * 2 >= body_cells;
    out.apply(FindingId::TableMissingTitle);
    if table.caption.is_none() && table.heading_before.is_none() {
        out.push(
            FindingId::TableMissingTitle,
            Tier::Bad,
            "Give the table a title (caption) stating what, where, and when.",
            "table has no caption or heading".to_string(),
        );
    }
    if numeric_table {
        out.apply(FindingId::TableMissingSource);
        if !table.notes.iter().any(|n| SOURCE_RE.is_match(n)) {
            out.push(
                FindingId::TableMissingSource,
                Tier::Bad,
                "Add a source note under the table.",
                "numeric table without a source note".to_string(),
            );
        }
    }
    if let Some(stub) = table.columns.first()
        && table.data_rows >= 5
        && numeric_table
    {
        let names: Vec<String> = stub.texts.iter().map(|t| t.to_lowercase()).collect();
        if names.len() >= 5 && names.iter().all(|n| !is_ordinal_label(n)) {
            out.apply(FindingId::TableAlphabeticalOrder);
            let alphabetical = names.windows(2).all(|w| w[0] < w[1]);
            let sorted_by_value = numeric_cols.iter().any(|c| {
                c.values.windows(2).all(|w| w[0] >= w[1])
                    || c.values.windows(2).all(|w| w[0] <= w[1])
            });
            if alphabetical && !sorted_by_value {
                out.push(
                    FindingId::TableAlphabeticalOrder,
                    Tier::Bad,
                    "Order rows by a meaningful value or grouping, not alphabetically.",
                    format!("{} rows in alphabetical order", names.len()),
                );
            }
        }
    }
    if numeric_table && table.data_rows >= 20 {
        out.apply(FindingId::TableUngroupedRows);
        if table.group_rows == 0 {
            out.push(
                FindingId::TableUngroupedRows,
                Tier::Ugly,
                "Group long tables into topical blocks with group headings.",
                format!("{} rows without group headings", table.data_rows),
            );
        }
    }
    check_table_cells(table, &numeric_cols, out);
}

fn check_table_cells(
    table: &MeasuredTable,
    numeric_cols: &[&TableColumn],
    out: &mut FigureFindings<'_>,
) {
    let numeric_cells: usize = numeric_cols.iter().map(|c| c.numeric).sum();
    let body_cells: usize = table.columns.iter().skip(1).map(|c| c.texts.len()).sum();
    // Lookup tables (API fields, parameter defaults) mix quantities per row; rounding,
    // blank, and total rules apply to comparison tables of numbers.
    if numeric_cells < 8 || numeric_cells * 2 < body_cells {
        return;
    }
    out.apply(FindingId::TableUnformattedNumbers);
    for col in numeric_cols {
        let decimals: BTreeSet<usize> = col.decimals.iter().copied().collect();
        if decimals.len() > 1 || decimals.iter().any(|&d| d > 3) {
            out.push(
                FindingId::TableUnformattedNumbers,
                Tier::Bad,
                "Round each numeric column to one consistent number of decimals.",
                format!("column \"{}\" mixes {decimals:?} decimals", col.header),
            );
            break;
        }
    }
    out.apply(FindingId::TableMissingZeroAmbiguity);
    if let Some(col) = numeric_cols.iter().find(|c| c.blanks > 0) {
        out.push(
            FindingId::TableMissingZeroAmbiguity,
            Tier::Wrong,
            "Write n/a (or a dash with a note) for missing values; keep 0 for zero.",
            format!("column \"{}\" has {} blank cells", col.header, col.blanks),
        );
    }
    if table.spanners > 0 || table.header_prefix_repeats >= 2 {
        out.apply(FindingId::TableFlattenedHeadingHierarchy);
    }
    if table.header_prefix_repeats >= 2 && table.spanners == 0 {
        out.push(
            FindingId::TableFlattenedHeadingHierarchy,
            Tier::Bad,
            "Group related columns under a spanner heading instead of repeating a prefix.",
            format!("{} headers repeat one prefix", table.header_prefix_repeats),
        );
    }
    if let Some(total) = &table.total_row {
        out.apply(FindingId::TableTotalNotSetApart);
        if !total.set_apart {
            out.push(
                FindingId::TableTotalNotSetApart,
                Tier::Bad,
                "Set the total row apart with a rule above it or bold type.",
                format!("row \"{}\" styled like data rows", total.label),
            );
        }
    }
}
