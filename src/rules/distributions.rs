//! Distributions and uncertainty rules (6 findings): error bars, density bounds, overplotting.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use regex::Regex;

use crate::ir::{AxisDim, MarkKind, Ratio};
use crate::primitives::{
    CURRENCY_RE, ChartContext, EvalChain, HasMark, MinGroupSizeLens, MinOpacityAbove, MinPoints,
    Outcome, Violation, any_text, focus,
};

#[expect(clippy::expect_used, reason = "compile-time constant regex")]
static INTERVAL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)confidence|interval|standard (error|deviation)|\b(se|sd|ci|iqr)\b|±|percentile|quantile")
        .expect("interval regex")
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

pub(crate) fn unlabeled_error_bars(ctx: &ChartContext<'_>) -> Outcome {
    EvalChain::on(ctx.facts)
        .require(&|f: &&crate::report::ChartFacts| f.error_bars > 0)
        .deny(
            &|_: &&crate::report::ChartFacts| !any_text(ctx.texts, &INTERVAL_RE),
            |f| format!("{} error bars without a stated meaning", f.error_bars),
        )
}

pub(crate) fn dynamite_plot(ctx: &ChartContext<'_>) -> Outcome {
    EvalChain::on(ctx.facts)
        .require(&|f: &&crate::report::ChartFacts| f.error_bars > 0)
        .deny(&|f: &&crate::report::ChartFacts| !f.bars.is_empty(), |f| {
            format!("{} error bars on {} bars", f.error_bars, f.bars.len())
        })
}

pub(crate) fn sparse_violin(ctx: &ChartContext<'_>) -> Outcome {
    focus(
        EvalChain::on(ctx.facts).require(&HasMark(MarkKind::Violin)),
        &MinGroupSizeLens,
    )
    .deny(&|min: &usize| *min < 15, |min| {
        format!("violin over {min} observations")
    })
}

pub(crate) fn overplotted_scatter(ctx: &ChartContext<'_>) -> Outcome {
    EvalChain::on(ctx.facts)
        .require(&MinPoints(1000))
        .deny(&MinOpacityAbove(Ratio(0.75)), |c| {
            format!("{} opaque points", c.points.count)
        })
}

pub(crate) fn kde_boundary_leak(ctx: &ChartContext<'_>) -> Outcome {
    let density = ctx.facts.mark_count(&MarkKind::Area) + ctx.facts.lines.len() > 0
        && ctx
            .texts
            .iter()
            .chain(ctx.facts.axes.iter().filter_map(|a| a.title.as_ref()))
            .any(|t| DENSITY_RE.is_match(t));
    if !density {
        return Outcome::NotApplicable;
    }
    let Some(axis) = ctx
        .facts
        .axes
        .iter()
        .find(|a| a.dim == AxisDim::X && a.domain.is_some() && a.title.is_some())
    else {
        return Outcome::NotApplicable;
    };
    let (Some([lo, _]), Some(title)) = (axis.domain, axis.title.as_deref()) else {
        return Outcome::NotApplicable;
    };
    if !NONNEGATIVE_RE.is_match(title) || CURRENCY_RE.is_match(title) {
        return Outcome::NotApplicable;
    }
    if lo < 0.0 {
        Outcome::Fail(vec![Violation::measured(format!(
            "density of \"{title}\" drawn down to {lo}"
        ))])
    } else {
        Outcome::Pass
    }
}

pub(crate) fn stacked_or_overlapping_histogram(ctx: &ChartContext<'_>) -> Outcome {
    if ctx.facts.overlaid_bar_groups >= 2 {
        return Outcome::Fail(vec![Violation::measured(format!(
            "{} bar series stacked or overlaid on shared bins",
            ctx.facts.overlaid_bar_groups
        ))]);
    }
    let drawn: Vec<_> = ctx.facts.bars.iter().filter(|b| b.width > 0.5).collect();
    if drawn.len() < 10 {
        return Outcome::NotApplicable;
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
    if contiguous * 3 < drawn.len() {
        return Outcome::NotApplicable;
    }
    let fills: BTreeSet<&str> = drawn.iter().filter_map(|b| b.fill.as_deref()).collect();
    if fills.len() < 2 {
        return Outcome::Pass;
    }
    let shared = drawn.iter().enumerate().any(|(i, a)| {
        drawn.iter().skip(i + 1).any(|b| {
            let overlap = (a.x + a.width).min(b.x + b.width) - a.x.max(b.x);
            a.panel == b.panel && a.fill != b.fill && overlap > 0.5 * a.width.min(b.width)
        })
    });
    if shared {
        Outcome::Fail(vec![Violation::measured(format!(
            "{} histogram groups share bins",
            fills.len()
        ))])
    } else {
        Outcome::Pass
    }
}
