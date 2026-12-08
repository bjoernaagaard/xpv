//! Composable typed visual and tabular presentation rules.

use std::collections::BTreeSet;

use crate::catalog::{BookCatalog, Tier};
use crate::facts::{AstFacts, AstLang, AstSignalKind, FactView};
use crate::ir::{FindingId, MarkKind, Ratio, RuleSource, ScaleKind};
use crate::primitives::{
    AxisHasDomain, AxisScaleIs, DomainExcludesZero, EvalChain, HasAnyMark, HasAnyMarks, HasMark,
    IsThreeD, MinGroupSizeLens, MinOpacityAbove, MinPoints, Outcome, OutcomeSink, PredExt as _,
    RuleMeta, ValueAxisLens, Violation, focus,
};
use crate::report::{ChartFacts, VisualDefect, dedup_defects};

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

/// Evaluates lowered static AST facts through typed [`Outcome`] and [`OutcomeSink`].
pub(crate) fn evaluate_ast(view: &FactView<'_>, catalog: &BookCatalog) -> Vec<VisualDefect> {
    let FactView::Ast(ast) = view else {
        return Vec::new();
    };
    let mut defects = Vec::new();
    let mut applied = BTreeSet::new();
    let source = ast.lang.rule_source();
    let mut sink = OutcomeSink {
        catalog,
        default_location: &ast.file,
        default_figure: None,
        defects: &mut defects,
        applied: &mut applied,
    };

    for signal in &ast.signals {
        let loc = format!("{}:{}", ast.file, signal.line);
        let (meta, violation) = lower_ast_signal(signal, &loc, source);
        sink.record(meta, Outcome::from_violations(vec![violation]));
    }

    if ast.has_viz_or_table {
        let missing_outcome = if ast.has_source_note {
            Outcome::Pass
        } else {
            let (measured, fix) = match ast.lang {
                AstLang::Python => (
                    "no data source or caption annotation found",
                    "Add a short source note naming the dataset and time window.",
                ),
                AstLang::TypeScript => (
                    "no source note or figcaption found in component",
                    "Add a <figcaption> or source note naming dataset and period.",
                ),
            };
            Outcome::from_violations(vec![
                Violation::measured(measured)
                    .at(format!("{}:1", ast.file))
                    .with_fix(fix)
                    .with_source(source),
            ])
        };
        sink.record(
            RuleMeta {
                id: FindingId::MissingSource,
                tier: Tier::Ugly,
                source,
                fix: "Add a source note under the chart.",
            },
            missing_outcome,
        );
    }

    dedup_defects(defects)
}

fn lower_ast_signal(
    signal: &crate::facts::AstSignal,
    loc: &str,
    source: RuleSource,
) -> (RuleMeta, Violation) {
    let make = |id, tier, fix, measured: String| {
        (
            RuleMeta {
                id,
                tier,
                source,
                fix,
            },
            Violation::measured(measured).at(loc),
        )
    };
    match &signal.kind {
        AstSignalKind::NonZeroBaseline { measured, fix } => make(
            FindingId::NonZeroBaseline,
            Tier::Wrong,
            fix,
            measured.clone(),
        ),
        AstSignalKind::LogScaleBars { measured, fix } => make(
            FindingId::LogScaleBars,
            Tier::Wrong,
            fix,
            (*measured).to_string(),
        ),
        AstSignalKind::DualAxis { measured, fix } => {
            make(FindingId::DualAxis, Tier::Wrong, fix, measured.clone())
        }
        AstSignalKind::ExtraDimensions { measured, fix } => make(
            FindingId::ExtraDimensions,
            Tier::Wrong,
            fix,
            (*measured).to_string(),
        ),
        AstSignalKind::PieChart { measured, fix } => {
            make(FindingId::PieChart, Tier::Bad, fix, (*measured).to_string())
        }
        AstSignalKind::DynamitePlot => make(
            FindingId::DynamitePlot,
            Tier::Bad,
            "Show raw points with a point-interval or violin/strip summary instead of a dynamite plot.",
            "bar chart with error bars hides distribution shape".to_string(),
        ),
        AstSignalKind::RainbowColorscale { token, fix } => make(
            FindingId::RainbowColorscale,
            Tier::Bad,
            fix,
            format!("non-monotonic rainbow scale {token}"),
        ),
        AstSignalKind::TableVerticalRules => make(
            FindingId::TableVerticalRules,
            Tier::Ugly,
            "Remove vertical table gridlines and separate columns with horizontal padding.",
            "vertical cell border class/style in table".to_string(),
        ),
        AstSignalKind::TableZebraStriping => make(
            FindingId::TableZebraStriping,
            Tier::Ugly,
            "Drop zebra striping and use clean row spacing or subtle horizontal hairlines.",
            "zebra/alternating row striping in table".to_string(),
        ),
    }
}

/// Keeps `AstFacts` re-exported for callers inspecting lowered static facts.
pub(crate) fn evaluate_ast_facts(facts: &AstFacts, catalog: &BookCatalog) -> Vec<VisualDefect> {
    evaluate_ast(&FactView::from_ast(facts), catalog)
}
