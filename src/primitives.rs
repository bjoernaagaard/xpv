//! Composable, strictly typed rule primitives for `xpv`.
//!
//! Rules compose typed [`Pred`] boolean predicates, [`Lens`] fact extractors,
//! and atomic 3-state [`Outcome`] values so applicability (`applied_rules`)
//! and defect emission stay coupled by construction.

use std::collections::BTreeSet;
use std::marker::PhantomData;

use crate::catalog::{BookCatalog, Tier};
use crate::ir::{AxisDim, AxisSide, FindingId, MarkKind, Ratio, RuleSource, ScaleKind};
use crate::report::{AxisFacts, ChartFacts, DefectRule, PageRect, VisualDefect};

/// One concrete rule violation produced when a rule's guard held and its check failed.
#[derive(Debug, Clone)]
pub(crate) struct Violation {
    pub(crate) location: Option<String>,
    pub(crate) figure: Option<usize>,
    pub(crate) measured: String,
    pub(crate) fix_override: Option<String>,
    pub(crate) tier_override: Option<Tier>,
    pub(crate) source_override: Option<RuleSource>,
}

impl Violation {
    /// Creates a violation using the enclosing rule's default location, tier, source, and fix.
    pub(crate) fn measured(measured: impl Into<String>) -> Self {
        Self {
            location: None,
            figure: None,
            measured: measured.into(),
            fix_override: None,
            tier_override: None,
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

/// Collector that materializes [`Outcome`] values into `defects` and `applied` atomically.
#[derive(Debug)]
pub(crate) struct OutcomeSink<'a> {
    pub(crate) catalog: &'a BookCatalog,
    pub(crate) default_location: &'a str,
    pub(crate) default_figure: Option<usize>,
    pub(crate) defects: &'a mut Vec<VisualDefect>,
    pub(crate) applied: &'a mut BTreeSet<FindingId>,
}

impl OutcomeSink<'_> {
    /// Records one rule's [`Outcome`], updating `applied` whenever applicable and pushing defects on `Fail`.
    pub(crate) fn record(&mut self, meta: RuleMeta, outcome: Outcome) {
        if !outcome.is_applicable() {
            return;
        }
        self.applied.insert(meta.id);
        if let Outcome::Fail(violations) = outcome {
            for v in violations {
                let fix = v.fix_override.as_deref().unwrap_or(meta.fix);
                let tier = v.tier_override.unwrap_or(meta.tier);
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
                            tier,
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
