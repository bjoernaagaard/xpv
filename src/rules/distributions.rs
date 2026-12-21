//! Distributions and uncertainty rules: error bars, density bounds, overplotting.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use regex::Regex;

use super::measurements::{CURRENCY_RE, ChartContext, any_text};
use super::outcome::Outcome;
use crate::ir::{AxisDim, MarkKind};

static INTERVAL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)confidence|interval|standard (error|deviation)|\b(se|sd|ci|pi|iqr)\b|±|\+/-|percentile|quantile|min[\s–-]+max|\brange\b",
    )
    .expect("interval regex")
});

static DENSITY_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\bdensity\b|\bdistribution\b|\bkde\b").expect("density regex")
});

static NONNEGATIVE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)generation|load|demand|capacity|consumption|hours|count|share|volume|\b[GMkT]W\b|\bMWh\b|%")
        .expect("non-negative quantity regex")
});

pub(super) fn crossing_quantile_bands(ctx: &ChartContext<'_>) -> Outcome {
    let count = ctx.facts.mark_count(&MarkKind::CrossedQuantile);
    if count > 0 {
        Outcome::fail(format!("declared quantiles out of order: {count}"))
    } else {
        Outcome::NotApplicable
    }
}

pub(super) fn unlabeled_error_bars(ctx: &ChartContext<'_>) -> Outcome {
    let count = ctx.facts.error_bars + ctx.facts.mark_count(&MarkKind::Ribbon);
    if count == 0 {
        Outcome::NotApplicable
    } else if any_text(ctx.texts, &INTERVAL_RE) {
        Outcome::Pass
    } else {
        Outcome::fail(format!(
            "{count} error bars or ribbons without a stated meaning"
        ))
    }
}

pub(super) fn dynamite_plot(ctx: &ChartContext<'_>) -> Outcome {
    let facts = ctx.facts;
    if facts.error_bars == 0 {
        Outcome::NotApplicable
    } else if facts.bars.is_empty() {
        Outcome::Pass
    } else {
        Outcome::fail(format!(
            "{} error bars on {} bars",
            facts.error_bars,
            facts.bars.len()
        ))
    }
}

pub(super) fn sparse_violin(ctx: &ChartContext<'_>) -> Outcome {
    if ctx.facts.mark_count(&MarkKind::Violin) == 0 {
        return Outcome::NotApplicable;
    }
    match ctx.facts.group_sizes.iter().min() {
        None => Outcome::NotApplicable,
        Some(&min) if min < 15 => Outcome::fail(format!("violin over {min} observations")),
        Some(_) => Outcome::Pass,
    }
}

pub(super) fn overplotted_scatter(ctx: &ChartContext<'_>) -> Outcome {
    let points = &ctx.facts.points;
    if points.count < 1000 {
        Outcome::NotApplicable
    } else if points.min_opacity > 0.75 {
        Outcome::fail(format!("{} opaque points", points.count))
    } else {
        Outcome::Pass
    }
}

pub(super) fn kde_boundary_leak(ctx: &ChartContext<'_>) -> Outcome {
    let density = ctx.facts.mark_count(&MarkKind::Area) + ctx.facts.lines.len() > 0
        && ctx
            .texts
            .iter()
            .copied()
            .chain(ctx.facts.axes.iter().filter_map(|a| a.title.as_deref()))
            .any(|t| DENSITY_RE.is_match(t));
    if !density {
        return Outcome::NotApplicable;
    }
    let Some(([lo, _], title)) = ctx
        .facts
        .axes
        .iter()
        .filter(|a| a.dim == AxisDim::X)
        .find_map(|a| a.domain.zip(a.title.as_deref()))
    else {
        return Outcome::NotApplicable;
    };
    if !NONNEGATIVE_RE.is_match(title) || CURRENCY_RE.is_match(title) {
        return Outcome::NotApplicable;
    }
    if lo < 0.0 {
        Outcome::fail(format!("density of \"{title}\" drawn down to {lo}"))
    } else {
        Outcome::Pass
    }
}

pub(super) fn stacked_or_overlapping_histogram(ctx: &ChartContext<'_>) -> Outcome {
    if ctx.facts.overlaid_bar_groups >= 2 {
        return Outcome::fail(format!(
            "{} bar series stacked or overlaid on shared bins",
            ctx.facts.overlaid_bar_groups
        ));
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
        Outcome::fail(format!("{} histogram groups share bins", fills.len()))
    } else {
        Outcome::Pass
    }
}
