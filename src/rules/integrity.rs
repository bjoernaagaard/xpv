//! Graphical integrity rules (8 findings): scale, baseline, dimensions, money, context.

use std::sync::LazyLock;

use regex::Regex;

use super::measurements::{CURRENCY_RE, ChartContext, any_text, same_panel, year_span};
use super::outcome::{Outcome, Violation};
use crate::ir::{AxisDim, AxisSide, MarkKind, ScaleKind, SizeMode};
use crate::probe_metrics::{AxisFacts, ChartFacts};

/// Horizontal bars put categories on y. A right-side secondary axis never sets the baseline.
fn bar_value_axis(facts: &ChartFacts) -> Option<(usize, &AxisFacts)> {
    let bars = facts
        .mark_count(&MarkKind::Bar)
        .saturating_add(facts.mark_count(&MarkKind::Area));
    if bars == 0 {
        return None;
    }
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
        .map(|axis| (bars, axis))
}

static DEFLATED_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(real|constant|inflation|deflated|adjusted)\b|\b(19|20)\d{2} (prices|euros?|dollars?|eur|usd)\b")
        .expect("deflated regex")
});

static PROJECTION_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)mercator|equirectangular|miller|natural earth|robinson")
        .expect("projection regex")
});

pub(super) fn non_zero_baseline(ctx: &ChartContext<'_>) -> Outcome {
    let Some((bars, axis)) = bar_value_axis(ctx.facts) else {
        return Outcome::NotApplicable;
    };
    let Some([lo, hi]) = axis.domain.filter(|_| axis.scale != ScaleKind::Log) else {
        return Outcome::NotApplicable;
    };
    let tolerance = (hi - lo).abs().max(f64::EPSILON) * 0.01;
    if lo.min(hi) > tolerance || lo.max(hi) < -tolerance {
        Outcome::fail(format!(
            "{bars} bars on a {} axis from {lo} to {hi}",
            axis.dim
        ))
    } else {
        Outcome::Pass
    }
}

pub(super) fn log_scale_bars(ctx: &ChartContext<'_>) -> Outcome {
    let Some((bars, axis)) = bar_value_axis(ctx.facts) else {
        return Outcome::NotApplicable;
    };
    if axis.scale == ScaleKind::Log {
        Outcome::fail(format!("{bars} bars on a log {} axis", axis.dim))
    } else {
        Outcome::Pass
    }
}

pub(super) fn dual_axis(ctx: &ChartContext<'_>) -> Outcome {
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

pub(super) fn extra_dimensions(ctx: &ChartContext<'_>) -> Outcome {
    if ctx.facts.three_d {
        Outcome::fail("chart uses a 3D scene")
    } else if ctx.facts.marks.is_empty() {
        Outcome::NotApplicable
    } else {
        Outcome::Pass
    }
}

pub(super) fn distorted_size(ctx: &ChartContext<'_>) -> Outcome {
    // Pixels alone cannot tell which variable controls size.
    let points = &ctx.facts.points;
    if !points.sizes_vary {
        Outcome::NotApplicable
    } else if points.size_mode == Some(SizeMode::Diameter) {
        Outcome::fail("marker diameter grows with the value")
    } else {
        Outcome::Pass
    }
}

pub(super) fn non_equal_area_choropleth(ctx: &ChartContext<'_>) -> Outcome {
    let Some(proj) = ctx
        .facts
        .projection
        .as_deref()
        .filter(|_| ctx.facts.mark_count(&MarkKind::Geo) > 0)
    else {
        return Outcome::NotApplicable;
    };
    if PROJECTION_RE.is_match(proj) {
        Outcome::fail(format!("choropleth on a {proj} projection"))
    } else {
        Outcome::Pass
    }
}

pub(super) fn undeflated_money(ctx: &ChartContext<'_>) -> Outcome {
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
        Outcome::fail(format!(
            "money ({}) over {years:.0} years in nominal units",
            money_titles[0]
        ))
    }
}

pub(super) fn missing_context(ctx: &ChartContext<'_>) -> Outcome {
    let Some((_, years)) = year_span(ctx.facts) else {
        return Outcome::NotApplicable;
    };
    let data_marks = ctx.facts.bars.len() + ctx.facts.points.count;
    if years <= 3.0 && (1..=3).contains(&data_marks) {
        Outcome::fail(format!("{data_marks} values over {years:.0} years"))
    } else {
        Outcome::Pass
    }
}
