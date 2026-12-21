//! Graphical integrity rules: scale, baseline, dimensions, money, context.

use std::sync::LazyLock;

use regex::Regex;

use super::measurements::{CURRENCY_RE, ChartContext, any_text, same_panel};
use super::outcome::{Outcome, Violation};
use crate::ir::{AxisDim, AxisSide, MarkKind, ScaleKind, SizeMode};
use crate::probe_metrics::{AxisFacts, ChartFacts};

/// Horizontal bars put categories on y. A right-side secondary axis never sets the baseline.
fn bar_value_axis(facts: &ChartFacts) -> Option<(usize, &'static str, &AxisFacts)> {
    let (count, marks) = match (
        facts.mark_count(&MarkKind::Bar),
        facts.mark_count(&MarkKind::Area),
    ) {
        (0, 0) => return None,
        (0, areas) => (areas, "area marks"),
        (bars, _) => (bars, "bars"),
    };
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
        .map(|axis| (count, marks, axis))
}

static DEFLATED_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(real|constant|inflation|deflated|adjusted)\b|\b(19|20)\d{2} (prices|euros?|dollars?|eur|usd)\b")
        .expect("deflated regex")
});

static PROJECTION_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)mercator|equirectangular|miller|natural earth|robinson")
        .expect("projection regex")
});

pub(super) fn missing_zero_reference(ctx: &ChartContext<'_>) -> Outcome {
    let count = ctx.facts.mark_count(&MarkKind::UnreferencedAxis);
    if count > 0 {
        Outcome::fail(format!("signed axes without a zero reference: {count}"))
    } else {
        Outcome::NotApplicable
    }
}

pub(super) fn non_zero_baseline(ctx: &ChartContext<'_>) -> Outcome {
    let Some((count, marks, axis)) = bar_value_axis(ctx.facts) else {
        return Outcome::NotApplicable;
    };
    let Some([lo, hi]) = axis.domain.filter(|_| axis.scale != ScaleKind::Log) else {
        return Outcome::NotApplicable;
    };
    let tolerance = (hi - lo).abs().max(f64::EPSILON) * 0.01;
    if lo.min(hi) > tolerance || lo.max(hi) < -tolerance {
        Outcome::fail(format!(
            "{count} {marks} on a {} axis from {lo} to {hi}",
            axis.dim
        ))
    } else {
        Outcome::Pass
    }
}

pub(super) fn log_scale_bars(ctx: &ChartContext<'_>) -> Outcome {
    let Some((count, marks, axis)) = bar_value_axis(ctx.facts) else {
        return Outcome::NotApplicable;
    };
    if axis.scale == ScaleKind::Log {
        Outcome::fail(format!("{count} {marks} on a log {} axis", axis.dim))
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
        .filter(|a| a.dim == AxisDim::Y && a.side == AxisSide::Right)
        .find_map(|right| {
            let left = lefts
                .iter()
                .find(|l| same_panel(ctx.facts, l.panel, right.panel))?;
            Some((left, right))
        })
        .map(|(left, right)| {
            Violation::measured(format!(
                "left and right y axes ({:?} and {:?})",
                left.title.as_deref().unwrap_or("untitled"),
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
    let Some(years) = ctx.year_span else {
        return Outcome::NotApplicable;
    };
    let Some(money_title) = ctx
        .facts
        .axes
        .iter()
        .filter_map(|a| a.title.as_deref())
        .chain(ctx.facts.title.as_deref())
        .find(|t| CURRENCY_RE.is_match(t))
        .filter(|_| years >= 5.0)
    else {
        return Outcome::NotApplicable;
    };
    if any_text(ctx.texts, &DEFLATED_RE) {
        Outcome::Pass
    } else {
        Outcome::fail(format!(
            "money ({money_title}) over {years:.0} years in nominal units"
        ))
    }
}

pub(super) fn missing_context(ctx: &ChartContext<'_>) -> Outcome {
    let Some(years) = ctx.year_span else {
        return Outcome::NotApplicable;
    };
    let data_marks = ctx.facts.bars.len() + ctx.facts.points.count;
    if years <= 3.0 && (1..=3).contains(&data_marks) {
        Outcome::fail(format!("{data_marks} values over {years:.0} years"))
    } else {
        Outcome::Pass
    }
}

#[cfg(test)]
mod tests {
    use super::{Outcome, dual_axis, non_zero_baseline};
    use crate::rules::tests::{Verdict, chart};
    use serde_json::json;

    #[test]
    fn bar_baseline_boundaries() {
        for (name, domain, scale, expected) in [
            ("crosses zero", [-50, 50], "linear", Verdict::Pass),
            ("one percent", [1, 101], "linear", Verdict::Pass),
            ("above tolerance", [2, 102], "linear", Verdict::Fail),
            ("negative tolerance", [-101, -1], "linear", Verdict::Pass),
            ("negative truncation", [-102, -2], "linear", Verdict::Fail),
            ("reversed", [102, 2], "linear", Verdict::Fail),
            (
                "log handled separately",
                [2, 102],
                "log",
                Verdict::NotApplicable,
            ),
        ] {
            let facts =
                json!({"marks":{"bar":3},"axes":[{"dim":"y","domain":domain,"scale":scale}]});
            assert_eq!(
                Verdict::from(chart(facts, non_zero_baseline)),
                expected,
                "{name}"
            );
        }
    }

    #[test]
    fn dual_axis_panel_attribution() {
        for (panel, left) in [(0, Some("Revenue")), (1, Some("Cost")), (2, None)] {
            let facts = json!({"axes":[
                {"dim":"y","side":"left","panel":0,"title":"Revenue"},
                {"dim":"y","side":"left","panel":1,"title":"Cost"},
                {"dim":"y","side":"right","panel":panel,"title":"Rate"}
            ]});
            match (chart(facts, dual_axis), left) {
                (Outcome::Pass, None) => {}
                (Outcome::Fail(violations), Some(title)) => {
                    let measured = &violations[0].measured;
                    assert!(
                        measured.contains(title) && measured.contains("Rate"),
                        "panel {panel}: {measured}"
                    );
                }
                (actual, _) => panic!("panel {panel}, left {left:?}: {actual:?}"),
            }
        }
    }
}
