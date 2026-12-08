//! Composable, strictly typed rule primitives for `xpv`.
//!
//! Rules compose typed [`Pred`] boolean predicates, [`Lens`] fact extractors,
//! and atomic 3-state [`Outcome`] values so applicability (`applied_rules`)
//! and defect emission stay coupled by construction.

use std::collections::BTreeSet;
use std::marker::PhantomData;
use std::sync::LazyLock;

use regex::Regex;

use crate::catalog::{BookCatalog, Tier};
use crate::color::{SrgbColor, looks_sequential, parse_css_color};
use crate::facts::DomView;
use crate::ir::{AreaPx, AxisDim, AxisSide, FindingId, MarkKind, Px, Ratio, RuleSource, ScaleKind};
use crate::report::{
    AxisFacts, ChartFacts, DefectRule, MeasuredFigure, MeasuredTable, PageRect, TableColumn,
    VisualDefect,
};

/// One concrete rule violation produced when a rule's guard held and its check failed.
#[derive(Debug, Clone)]
pub(crate) struct Violation {
    pub(crate) location: Option<String>,
    pub(crate) figure: Option<usize>,
    pub(crate) measured: String,
    pub(crate) fix_override: Option<String>,
    pub(crate) source_override: Option<RuleSource>,
}

impl Violation {
    /// Creates a violation using the enclosing rule's default location, source, and fix.
    pub(crate) fn measured(measured: impl Into<String>) -> Self {
        Self {
            location: None,
            figure: None,
            measured: measured.into(),
            fix_override: None,
            source_override: None,
        }
    }

    /// Overrides the reported location string.
    #[must_use]
    pub(crate) fn at(mut self, location: impl Into<String>) -> Self {
        self.location = Some(location.into());
        self
    }

    /// Overrides the rule's default fix guidance for context-specific advice.
    #[must_use]
    pub(crate) fn with_fix(mut self, fix: impl Into<String>) -> Self {
        self.fix_override = Some(fix.into());
        self
    }

    /// Overrides the rule's default provenance source.
    #[must_use]
    pub(crate) const fn with_source(mut self, source: RuleSource) -> Self {
        self.source_override = Some(source);
        self
    }
}

/// Atomic three-state rule evaluation result.
///
/// Applicability (`applied_rules`) is derived directly from [`Outcome::is_applicable`],
/// preventing guard/check drift by construction.
#[derive(Debug, Clone)]
pub(crate) enum Outcome {
    /// Required facts were absent; rule does not apply and is not recorded as applied.
    NotApplicable,
    /// Rule applied and found no violations.
    Pass,
    /// Rule applied and emitted one or more violations.
    Fail(Vec<Violation>),
}

impl Outcome {
    /// Whether the rule's preconditions held (`Pass` or `Fail`).
    pub(crate) const fn is_applicable(&self) -> bool {
        !matches!(self, Self::NotApplicable)
    }

    /// Converts an optional single violation into `Pass` or `Fail`.
    pub(crate) fn from_opt(violation: Option<Violation>) -> Self {
        match violation {
            Some(v) => Self::Fail(vec![v]),
            None => Self::Pass,
        }
    }

    /// Converts a list of violations into `Pass` (empty) or `Fail` (non-empty).
    pub(crate) fn from_violations(violations: Vec<Violation>) -> Self {
        if violations.is_empty() {
            Self::Pass
        } else {
            Self::Fail(violations)
        }
    }
}

/// Static metadata shared by every typed rule.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RuleMeta {
    pub(crate) id: FindingId,
    pub(crate) tier: Tier,
    pub(crate) source: RuleSource,
    pub(crate) fix: &'static str,
}

/// Tracks which catalog finding IDs were applied per figure and at the page level.
#[derive(Debug)]
pub(crate) struct AppliedTracker {
    pub(crate) by_figure: Vec<BTreeSet<FindingId>>,
    pub(crate) page: BTreeSet<FindingId>,
}

impl AppliedTracker {
    pub(crate) fn new(figure_count: usize) -> Self {
        Self {
            by_figure: vec![BTreeSet::new(); figure_count],
            page: BTreeSet::new(),
        }
    }

    pub(crate) fn record(&mut self, figure: Option<usize>, rule_id: FindingId) {
        self.page.insert(rule_id);
        if let Some(idx) = figure
            && let Some(slot) = self.by_figure.get_mut(idx)
        {
            slot.insert(rule_id);
        }
    }
}

/// Collector that materializes [`Outcome`] values into `defects` and `applied` atomically.
#[derive(Debug)]
pub(crate) struct OutcomeSink<'a> {
    pub(crate) catalog: &'a BookCatalog,
    pub(crate) default_location: &'a str,
    pub(crate) default_figure: Option<usize>,
    pub(crate) defects: &'a mut Vec<VisualDefect>,
    pub(crate) applied: &'a mut AppliedTracker,
}

impl OutcomeSink<'_> {
    /// Records one rule's [`Outcome`], updating `applied` whenever applicable and pushing defects on `Fail`.
    pub(crate) fn record(&mut self, meta: RuleMeta, outcome: Outcome) {
        if !outcome.is_applicable() {
            return;
        }
        self.applied.record(self.default_figure, meta.id);
        if let Outcome::Fail(violations) = outcome {
            for v in violations {
                let fix = v.fix_override.as_deref().unwrap_or(meta.fix);
                let source = v.source_override.unwrap_or(meta.source);
                let location = v
                    .location
                    .unwrap_or_else(|| self.default_location.to_string());
                let fig = v.figure.or(self.default_figure);
                self.defects.push(
                    VisualDefect::from_catalog(
                        self.catalog,
                        DefectRule {
                            rule_id: meta.id,
                            tier: meta.tier,
                            source,
                            fix,
                        },
                        location,
                        v.measured,
                    )
                    .in_figure(fig),
                );
            }
        }
    }
}

/// Scoped collector passed to page-wide rules so every emission still uses atomic [`Outcome`].
#[derive(Debug)]
pub(crate) struct PageCollector<'a> {
    pub(crate) meta: RuleMeta,
    pub(crate) catalog: &'a BookCatalog,
    pub(crate) defects: &'a mut Vec<VisualDefect>,
    pub(crate) applied: &'a mut AppliedTracker,
}

impl PageCollector<'_> {
    /// Records an atomic [`Outcome`] attributed to `applied_figure` and `defect_figure`.
    pub(crate) fn record(
        &mut self,
        applied_figure: Option<usize>,
        defect_figure: Option<usize>,
        default_location: &str,
        outcome: Outcome,
    ) {
        if !outcome.is_applicable() {
            return;
        }
        self.applied.record(applied_figure, self.meta.id);
        if let Outcome::Fail(violations) = outcome {
            for v in violations {
                let fix = v.fix_override.as_deref().unwrap_or(self.meta.fix);
                let source = v.source_override.unwrap_or(self.meta.source);
                let location = v.location.unwrap_or_else(|| default_location.to_string());
                let fig = v.figure.or(defect_figure);
                self.defects.push(
                    VisualDefect::from_catalog(
                        self.catalog,
                        DefectRule {
                            rule_id: self.meta.id,
                            tier: self.meta.tier,
                            source,
                            fix,
                        },
                        location,
                        v.measured,
                    )
                    .in_figure(fig),
                );
            }
        }
    }
}

/// Shared chart evaluation context passed to chart-scoped rules.
#[derive(Debug)]
pub(crate) struct ChartContext<'a> {
    pub(crate) index: usize,
    pub(crate) figure: &'a MeasuredFigure,
    pub(crate) facts: &'a ChartFacts,
    pub(crate) texts: &'a [String],
    pub(crate) dom: &'a DomView<'a>,
}

/// Shared table evaluation context passed to figure-table rules.
#[derive(Debug)]
pub(crate) struct TableContext<'a> {
    pub(crate) table: &'a MeasuredTable,
    pub(crate) numeric_cols: Vec<&'a TableColumn>,
    pub(crate) numeric_table: bool,
}

impl<'a> TableContext<'a> {
    /// Precomputes numeric column summary once per figure table.
    pub(crate) fn new(table: &'a MeasuredTable) -> Self {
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
pub(crate) struct ChromaticEntry<'a> {
    pub(crate) color: &'a str,
    pub(crate) selector: &'a str,
    pub(crate) rgb: SrgbColor,
    pub(crate) area: AreaPx,
}

/// Strictly typed boolean predicate over a fact value `T`.
pub(crate) trait Pred<T: ?Sized> {
    fn test(&self, value: &T) -> bool;
}

impl<T: ?Sized, F: Fn(&T) -> bool> Pred<T> for F {
    fn test(&self, value: &T) -> bool {
        self(value)
    }
}

/// Conjunction combinator (`left && right`).
#[derive(Debug, Clone, Copy)]
pub(crate) struct And<L, R>(L, R);

impl<T: ?Sized, L: Pred<T>, R: Pred<T>> Pred<T> for And<L, R> {
    fn test(&self, value: &T) -> bool {
        self.0.test(value) && self.1.test(value)
    }
}

/// Disjunction combinator (`left || right`).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Or<L, R>(L, R);

impl<T: ?Sized, L: Pred<T>, R: Pred<T>> Pred<T> for Or<L, R> {
    fn test(&self, value: &T) -> bool {
        self.0.test(value) || self.1.test(value)
    }
}

/// Negation combinator (`!pred`).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Not<P>(P);

impl<T: ?Sized, P: Pred<T>> Pred<T> for Not<P> {
    fn test(&self, value: &T) -> bool {
        !self.0.test(value)
    }
}

/// Extension combinators (`and`, `or`, `not`) on any [`Pred`].
pub(crate) trait PredExt<T: ?Sized>: Pred<T> + Sized {
    fn and<R: Pred<T>>(self, right: R) -> And<Self, R> {
        And(self, right)
    }

    fn or<R: Pred<T>>(self, right: R) -> Or<Self, R> {
        Or(self, right)
    }

    fn not(self) -> Not<Self> {
        Not(self)
    }
}

impl<T: ?Sized, P: Pred<T>> PredExt<T> for P {}

/// Strictly typed projection from a fact `S` to an optional focused value `Output`.
pub(crate) trait Lens<S: ?Sized> {
    type Output<'a>
    where
        S: 'a;

    fn extract<'a>(&self, source: &'a S) -> Option<Self::Output<'a>>;
}

/// Fluent, zero-allocation typed pipeline over a focused value `T`.
#[derive(Debug)]
pub(crate) struct EvalChain<'a, T> {
    value: Option<T>,
    _marker: PhantomData<&'a ()>,
}

impl<'a, T> EvalChain<'a, T> {
    /// Starts an evaluation chain over a live fact value.
    pub(crate) const fn on(value: T) -> Self {
        Self {
            value: Some(value),
            _marker: PhantomData,
        }
    }

    /// Requires a typed predicate `P` to hold, or short-circuits to [`Outcome::NotApplicable`].
    pub(crate) fn require<P: Pred<T>>(self, pred: &P) -> Self {
        let value = self.value.filter(|v| pred.test(v));
        Self {
            value,
            _marker: PhantomData,
        }
    }

    /// Projects the current value through a closure, or short-circuits to [`Outcome::NotApplicable`].
    pub(crate) fn project<U>(self, f: impl FnOnce(T) -> Option<U>) -> EvalChain<'a, U> {
        EvalChain {
            value: self.value.and_then(f),
            _marker: PhantomData,
        }
    }

    /// Evaluates a violation predicate against the guarded value, returning an atomic [`Outcome`].
    pub(crate) fn deny<P: Pred<T>>(self, bad: &P, explain: impl FnOnce(&T) -> String) -> Outcome {
        let Some(val) = self.value else {
            return Outcome::NotApplicable;
        };
        if bad.test(&val) {
            Outcome::Fail(vec![Violation::measured(explain(&val))])
        } else {
            Outcome::Pass
        }
    }

    /// Evaluates a checker returning an optional [`Violation`] once all guards held.
    pub(crate) fn check(self, f: impl FnOnce(&T) -> Option<Violation>) -> Outcome {
        match self.value {
            Some(val) => Outcome::from_opt(f(&val)),
            None => Outcome::NotApplicable,
        }
    }
}

/// Runs a [`Lens`] directly inside an [`EvalChain`] over `&'a S`.
pub(crate) fn focus<'a, S: ?Sized, L: Lens<S>>(
    chain: EvalChain<'a, &'a S>,
    lens: &L,
) -> EvalChain<'a, L::Output<'a>> {
    chain.project(|src| lens.extract(src))
}

// --- Reusable Chart Predicates & Lenses ---

/// Predicate: chart has at least one mark of `kind`.
#[derive(Debug, Clone)]
pub(crate) struct HasMark(pub(crate) MarkKind);

impl Pred<&ChartFacts> for HasMark {
    fn test(&self, facts: &&ChartFacts) -> bool {
        facts.mark_count(&self.0) > 0
    }
}

/// Predicate: chart has at least one mark in `kinds`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct HasAnyMark<'a>(pub(crate) &'a [MarkKind]);

impl Pred<&ChartFacts> for HasAnyMark<'_> {
    fn test(&self, facts: &&ChartFacts) -> bool {
        self.0.iter().any(|k| facts.mark_count(k) > 0)
    }
}

/// Predicate: chart contains at least one mark of any kind.
#[derive(Debug, Clone, Copy)]
pub(crate) struct HasAnyMarks;

impl Pred<&ChartFacts> for HasAnyMarks {
    fn test(&self, facts: &&ChartFacts) -> bool {
        !facts.marks.is_empty()
    }
}

/// Predicate: chart uses a 3D projection/scene.
#[derive(Debug, Clone, Copy)]
pub(crate) struct IsThreeD;

impl Pred<&ChartFacts> for IsThreeD {
    fn test(&self, facts: &&ChartFacts) -> bool {
        facts.three_d
    }
}

/// Predicate: chart has at least `min` scatter/point marks.
#[derive(Debug, Clone, Copy)]
pub(crate) struct MinPoints(pub(crate) usize);

impl Pred<&ChartFacts> for MinPoints {
    fn test(&self, facts: &&ChartFacts) -> bool {
        facts.points.count >= self.0
    }
}

/// Predicate: point minimum opacity strictly exceeds `limit`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct MinOpacityAbove(pub(crate) Ratio);

impl Pred<&ChartFacts> for MinOpacityAbove {
    fn test(&self, facts: &&ChartFacts) -> bool {
        facts.points.min_opacity > self.0.value()
    }
}

/// Predicate: chart has at least one line with `>= min_points` vertices.
#[derive(Debug, Clone, Copy)]
pub(crate) struct HasLongLine(pub(crate) usize);

impl Pred<&ChartFacts> for HasLongLine {
    fn test(&self, facts: &&ChartFacts) -> bool {
        facts.lines.iter().any(|l| l.points >= self.0)
    }
}

/// Predicate: axis uses the given [`ScaleKind`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct AxisScaleIs(pub(crate) ScaleKind);

impl Pred<&AxisFacts> for AxisScaleIs {
    fn test(&self, axis: &&AxisFacts) -> bool {
        axis.scale == self.0
    }
}

/// Predicate: axis has a resolved numeric `[lo, hi]` domain.
#[derive(Debug, Clone, Copy)]
pub(crate) struct AxisHasDomain;

impl Pred<&AxisFacts> for AxisHasDomain {
    fn test(&self, axis: &&AxisFacts) -> bool {
        axis.domain.is_some()
    }
}

/// Predicate: axis domain excludes zero by more than `margin` of its span.
#[derive(Debug, Clone, Copy)]
pub(crate) struct DomainExcludesZero(pub(crate) Ratio);

impl Pred<&AxisFacts> for DomainExcludesZero {
    fn test(&self, axis: &&AxisFacts) -> bool {
        let Some([lo, hi]) = axis.domain else {
            return false;
        };
        let span = (hi - lo).abs().max(f64::EPSILON);
        let tol = span * self.0.value();
        lo.min(hi) > tol || lo.max(hi) < -tol
    }
}

/// Lens: extracts the primary value axis of a bar/area chart (non-band, non-right).
#[derive(Debug, Clone, Copy)]
pub(crate) struct ValueAxisLens;

impl Lens<ChartFacts> for ValueAxisLens {
    type Output<'a> = &'a AxisFacts;

    fn extract<'a>(&self, facts: &'a ChartFacts) -> Option<Self::Output<'a>> {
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
}

/// Lens: extracts the minimum group size for box/violin distributions.
#[derive(Debug, Clone, Copy)]
pub(crate) struct MinGroupSizeLens;

impl Lens<ChartFacts> for MinGroupSizeLens {
    type Output<'a> = usize;

    fn extract<'a>(&self, facts: &'a ChartFacts) -> Option<Self::Output<'a>> {
        facts.group_sizes.iter().copied().min()
    }
}

// --- Shared Geometry, Color, and Lexicon Primitives ---

#[expect(clippy::expect_used, reason = "compile-time constant regex")]
pub(crate) static YEAR_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(19|20)\d{2}$").expect("year regex"));

#[expect(clippy::expect_used, reason = "compile-time constant regex")]
pub(crate) static MONTH_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)[a-z]*\.?( \d{2,4})?$|^(mon|tue|wed|thu|fri|sat|sun)[a-z]*$|^q[1-4]( \d{4})?$|^\d{4}-\d{2}(-\d{2})?$|^\d{4} ?q[1-4]$")
        .expect("month regex")
});

#[expect(clippy::expect_used, reason = "compile-time constant regex")]
pub(crate) static SOURCE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\bsource[sd]?\b|\bdata (from|by)\b|\bdata:|\bcourtesy\b|\bbased on\b")
        .expect("source regex")
});

#[expect(clippy::expect_used, reason = "compile-time constant regex")]
pub(crate) static CURRENCY_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(eur|usd|gbp|nok|sek|dkk|chf|euros?|dollars?|pounds?)\b|[€$£]")
        .expect("currency regex")
});

/// Whether any text string in `texts` matches `re`.
pub(crate) fn any_text(texts: &[String], re: &Regex) -> bool {
    texts.iter().any(|t| re.is_match(t))
}

/// Whether a category label has a natural numeric or calendar ordering.
pub(crate) fn is_ordinal_label(label: &str) -> bool {
    let t = label.trim();
    t.parse::<f64>().is_ok() || YEAR_RE.is_match(t) || MONTH_RE.is_match(t)
}

/// Fraction of rectangle `a` covered by its intersection with rectangle `b`.
pub(crate) fn overlap_ratio(a: &PageRect, b: &PageRect) -> Ratio {
    let w = (a.x + a.width).min(b.x + b.width) - a.x.max(b.x);
    let h = (a.y + a.height).min(b.y + b.height) - a.y.max(b.y);
    if w <= 0.0 || h <= 0.0 {
        return Ratio(0.0);
    }
    Ratio((w * h) / (a.width * a.height).max(f64::EPSILON))
}

/// Panels occupying distinct screen regions (layered charts share the same plot rect).
pub(crate) fn distinct_panels(facts: &ChartFacts) -> Vec<&PageRect> {
    let mut out: Vec<&PageRect> = Vec::new();
    for p in &facts.panels {
        if !out.iter().any(|q| overlap_ratio(p, q) > Ratio(0.9)) {
            out.push(p);
        }
    }
    out
}

/// Whether two panel indices refer to the same screen region.
pub(crate) fn same_panel(facts: &ChartFacts, a: usize, b: usize) -> bool {
    if a == b {
        return true;
    }
    match (facts.panels.get(a), facts.panels.get(b)) {
        (Some(p), Some(q)) => overlap_ratio(p, q) > Ratio(0.9),
        _ => false,
    }
}

/// Year span shown on a time-like axis, from year tick labels or a year-valued domain.
pub(crate) fn year_span(facts: &ChartFacts) -> Option<(usize, f64)> {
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
pub(crate) fn is_neutral(rgb: SrgbColor) -> bool {
    let max_c = rgb.r.max(rgb.g).max(rgb.b);
    let min_c = rgb.r.min(rgb.g).min(rgb.b);
    (max_c - min_c) < 0.08
}

/// Extracts categorical chromatic palette entries for one figure (skipping heatmaps/ramps).
pub(crate) fn extract_categorical_palette<'a>(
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

/// Convenience helper for `Px` threshold comparisons in rules.
pub(crate) fn max_line_width(facts: &ChartFacts, min_points: usize) -> Px {
    Px(facts
        .lines
        .iter()
        .filter(|l| l.points >= min_points)
        .map(|l| l.width.value())
        .fold(0.0, f64::max))
}
