//! Composable typed visual and tabular presentation rules.

use crate::catalog::Tier;
use crate::ir::{FindingId, MarkKind, Ratio, RuleSource, ScaleKind};
use crate::primitives::{
    AxisHasDomain, AxisScaleIs, DomainExcludesZero, EvalChain, HasAnyMark, HasAnyMarks, HasMark,
    IsThreeD, MinGroupSizeLens, MinOpacityAbove, MinPoints, Outcome, PredExt as _, RuleMeta,
    ValueAxisLens, focus,
};
use crate::report::ChartFacts;

const BAR_OR_AREA: [MarkKind; 2] = [MarkKind::Bar, MarkKind::Area];

pub(crate) const META_LOG_SCALE_BARS: RuleMeta = RuleMeta {
    id: FindingId::LogScaleBars,
    tier: Tier::Bad,
    source: RuleSource::Figure,
    fix: "Draw bars on a linear axis from zero, or switch to dots on the log scale.",
};

pub(crate) const META_NON_ZERO_BASELINE: RuleMeta = RuleMeta {
    id: FindingId::NonZeroBaseline,
    tier: Tier::Wrong,
    source: RuleSource::Figure,
    fix: "Start the bar axis at zero, or show the values as dots.",
};

pub(crate) const META_EXTRA_DIMENSIONS: RuleMeta = RuleMeta {
    id: FindingId::ExtraDimensions,
    tier: Tier::Bad,
    source: RuleSource::Figure,
    fix: "Draw the data in two dimensions; drop perspective and depth.",
};

pub(crate) const META_SPARSE_VIOLIN: RuleMeta = RuleMeta {
    id: FindingId::SparseViolin,
    tier: Tier::Bad,
    source: RuleSource::Figure,
    fix: "Show the points (strip or beeswarm) when a group has fewer than 15 observations.",
};

pub(crate) const META_OVERPLOTTED_SCATTER: RuleMeta = RuleMeta {
    id: FindingId::OverplottedScatter,
    tier: Tier::Bad,
    source: RuleSource::Figure,
    fix: "Use transparency, smaller points, binning, or a 2D density for dense scatter plots.",
};

/// Evaluates `log-scale-bars` over typed `ChartFacts` using composable primitives.
pub(crate) fn eval_log_scale_bars(facts: &ChartFacts) -> Outcome {
    let bars = facts.mark_count(&MarkKind::Bar) + facts.mark_count(&MarkKind::Area);
    focus(
        EvalChain::on(facts).require(&HasAnyMark(&BAR_OR_AREA)),
        &ValueAxisLens,
    )
    .deny(&AxisScaleIs(ScaleKind::Log), |axis| {
        format!("{bars} bars on a log {} axis", axis.dim)
    })
}

/// Evaluates `non-zero-baseline` over typed `ChartFacts` using composable primitives.
pub(crate) fn eval_non_zero_baseline(facts: &ChartFacts) -> Outcome {
    let bars = facts.mark_count(&MarkKind::Bar) + facts.mark_count(&MarkKind::Area);
    focus(
        EvalChain::on(facts).require(&HasAnyMark(&BAR_OR_AREA)),
        &ValueAxisLens,
    )
    .require(&AxisScaleIs(ScaleKind::Log).not().and(AxisHasDomain))
    .deny(&DomainExcludesZero(Ratio(0.01)), |axis| {
        let [lo, hi] = axis.domain.unwrap_or([0.0, 0.0]);
        format!("{bars} bars on a {} axis from {lo} to {hi}", axis.dim)
    })
}

/// Evaluates `extra-dimensions` over typed `ChartFacts`.
pub(crate) fn eval_extra_dimensions(facts: &ChartFacts) -> Outcome {
    EvalChain::on(facts)
        .require(&HasAnyMarks.or(IsThreeD))
        .deny(&IsThreeD, |_| "chart uses a 3D scene".to_string())
}

/// Evaluates `sparse-violin` over typed `ChartFacts`.
pub(crate) fn eval_sparse_violin(facts: &ChartFacts) -> Outcome {
    focus(
        EvalChain::on(facts).require(&HasMark(MarkKind::Violin)),
        &MinGroupSizeLens,
    )
    .deny(&|min: &usize| *min < 15, |min| {
        format!("violin over {min} observations")
    })
}

/// Evaluates `overplotted-scatter` over typed `ChartFacts`.
pub(crate) fn eval_overplotted_scatter(facts: &ChartFacts) -> Outcome {
    EvalChain::on(facts)
        .require(&MinPoints(1000))
        .deny(&MinOpacityAbove(Ratio(0.75)), |c| {
            format!("{} opaque points", c.points.count)
        })
}
