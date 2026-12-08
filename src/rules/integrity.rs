//! Graphical integrity rules (8 findings): scale, baseline, dimensions, money, context.

use std::sync::LazyLock;

use regex::Regex;

use crate::ir::{AxisDim, AxisSide, MarkKind, Ratio, ScaleKind, SizeMode};
use crate::primitives::{
    AxisHasDomain, AxisScaleIs, CURRENCY_RE, ChartContext, DomainExcludesZero, EvalChain,
    HasAnyMark, HasAnyMarks, HasMark, IsThreeD, Outcome, PredExt as _, ValueAxisLens, Violation,
    any_text, focus, same_panel, year_span,
};
use crate::report::AxisFacts;

const BAR_OR_AREA: [MarkKind; 2] = [MarkKind::Bar, MarkKind::Area];

#[expect(clippy::expect_used, reason = "compile-time constant regex")]
static DEFLATED_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(real|constant|inflation|deflated|adjusted)\b|\b(19|20)\d{2} (prices|euros?|dollars?|eur|usd)\b")
        .expect("deflated regex")
});

#[expect(clippy::expect_used, reason = "compile-time constant regex")]
static PROJECTION_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)mercator|equirectangular|miller|natural earth|robinson")
        .expect("projection regex")
});

pub(crate) fn non_zero_baseline(ctx: &ChartContext<'_>) -> Outcome {
    let bars = ctx.facts.mark_count(&MarkKind::Bar) + ctx.facts.mark_count(&MarkKind::Area);
    focus(
        EvalChain::on(ctx.facts).require(&HasAnyMark(&BAR_OR_AREA)),
        &ValueAxisLens,
    )
    .require(&AxisScaleIs(ScaleKind::Log).not().and(AxisHasDomain))
    .deny(&DomainExcludesZero(Ratio(0.01)), |axis| {
        let [lo, hi] = axis.domain.unwrap_or([0.0, 0.0]);
        format!("{bars} bars on a {} axis from {lo} to {hi}", axis.dim)
    })
}

pub(crate) fn log_scale_bars(ctx: &ChartContext<'_>) -> Outcome {
    let bars = ctx.facts.mark_count(&MarkKind::Bar) + ctx.facts.mark_count(&MarkKind::Area);
    focus(
        EvalChain::on(ctx.facts).require(&HasAnyMark(&BAR_OR_AREA)),
        &ValueAxisLens,
    )
    .deny(&AxisScaleIs(ScaleKind::Log), |axis| {
        format!("{bars} bars on a log {} axis", axis.dim)
    })
}

pub(crate) fn dual_axis(ctx: &ChartContext<'_>) -> Outcome {
    let lefts: Vec<&AxisFacts> = ctx
        .facts
        .axes
        .iter()
        .filter(|a| a.dim == AxisDim::Y && a.side == AxisSide::Left)
        .collect();
    if lefts.is_empty() {
        return Outcome::NotApplicable;
    }
    let violation = ctx
        .facts
        .axes
        .iter()
        .find(|a| a.dim == AxisDim::Y && a.side == AxisSide::Right)
        .filter(|right| {
            lefts
                .iter()
                .any(|l| same_panel(ctx.facts, l.panel, right.panel))
        })
        .map(|right| {
            Violation::measured(format!(
                "left and right y axes ({:?} and {:?})",
                lefts[0].title.as_deref().unwrap_or("untitled"),
                right.title.as_deref().unwrap_or("untitled")
            ))
        });
    Outcome::from_opt(violation)
}

pub(crate) fn extra_dimensions(ctx: &ChartContext<'_>) -> Outcome {
    EvalChain::on(ctx.facts)
        .require(&HasAnyMarks.or(IsThreeD))
        .deny(&IsThreeD, |_| "chart uses a 3D scene".to_string())
}

pub(crate) fn distorted_size(ctx: &ChartContext<'_>) -> Outcome {
    EvalChain::on(ctx.facts)
        .require(&|f: &&crate::report::ChartFacts| f.points.sizes_vary)
        .deny(
            &|f: &&crate::report::ChartFacts| {
                f.points.size_mode == Some(SizeMode::Diameter)
                    || f.points.size_exponent.is_some_and(|e| e > 0.75)
            },
            |_| "marker diameter grows with the value".to_string(),
        )
}

pub(crate) fn non_equal_area_choropleth(ctx: &ChartContext<'_>) -> Outcome {
    EvalChain::on(ctx.facts)
        .require(&HasMark(MarkKind::Geo))
        .project(|f| f.projection.as_deref())
        .deny(&|proj: &&str| PROJECTION_RE.is_match(proj), |proj| {
            format!("choropleth on a {proj} projection")
        })
}

pub(crate) fn undeflated_money(ctx: &ChartContext<'_>) -> Outcome {
    let Some((_, years)) = year_span(ctx.facts) else {
        return Outcome::NotApplicable;
    };
    let money_titles: Vec<&str> = ctx
        .facts
        .axes
        .iter()
        .filter_map(|a| a.title.as_deref())
        .chain(ctx.facts.title.as_deref())
        .filter(|t| CURRENCY_RE.is_match(t))
        .collect();
    if years < 5.0 || money_titles.is_empty() {
        return Outcome::NotApplicable;
    }
    if any_text(ctx.texts, &DEFLATED_RE) {
        Outcome::Pass
    } else {
        Outcome::Fail(vec![Violation::measured(format!(
            "money ({}) over {years:.0} years in nominal units",
            money_titles[0]
        ))])
    }
}

pub(crate) fn missing_context(ctx: &ChartContext<'_>) -> Outcome {
    let Some((_, years)) = year_span(ctx.facts) else {
        return Outcome::NotApplicable;
    };
    let data_marks = ctx.facts.bars.len() + ctx.facts.points.count;
    if years <= 3.0 && (1..=3).contains(&data_marks) {
        Outcome::Fail(vec![Violation::measured(format!(
            "{data_marks} values over {years:.0} years"
        ))])
    } else {
        Outcome::Pass
    }
}
