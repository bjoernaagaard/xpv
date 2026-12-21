//! Encoding and form rules: chart form, facets, color scales, CVD, ordering.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex::Regex;

use super::measurements::{
    ChartContext, ChromaticEntry, any_text, is_alphabetical, is_ordinal_label, is_value_sorted,
};
use super::outcome::{Outcome, Violation};
use crate::color::{cvd_collisions, is_oversaturated_fill, oklch, parse_css_color};
use crate::ir::{AreaPx, AxisDim, AxisSide, MarkKind, ScaleKind};
use crate::probe_metrics::AxisFacts;

static MISSING_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\bn/?a\b|missing|no data|not available|not published|no published")
        .expect("missing regex")
});

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StopOrder {
    Scale,
    Unordered,
}

pub(super) fn step_function_interpolation(ctx: &ChartContext<'_>) -> Outcome {
    let count = ctx.facts.mark_count(&MarkKind::InterpolatedStep);
    if count > 0 {
        Outcome::fail(format!("linearly interpolated step series: {count}"))
    } else {
        Outcome::NotApplicable
    }
}

pub(super) fn pie_chart(ctx: &ChartContext<'_>) -> Outcome {
    let arcs = ctx.facts.mark_count(&MarkKind::Arc);
    if arcs < 2 && ctx.facts.bars.is_empty() {
        return Outcome::NotApplicable;
    }
    if arcs >= 2 {
        Outcome::fail(format!("pie with {arcs} wedges"))
    } else {
        Outcome::Pass
    }
}

pub(super) fn small_data_chart(ctx: &ChartContext<'_>) -> Outcome {
    let f = ctx.facts;
    let data_marks = f.bars.len() + f.points.count;
    let summaries = f.mark_count(&MarkKind::Rule)
        + f.mark_count(&MarkKind::Box)
        + f.mark_count(&MarkKind::Violin);
    if data_marks == 0
        || !f.lines.is_empty()
        || f.mark_count(&MarkKind::Cell) > 0
        || f.error_bars > 0
        || summaries > 0
    {
        return Outcome::NotApplicable;
    }
    if (1..=4).contains(&data_marks) {
        Outcome::fail(format!("{data_marks} values drawn"))
    } else {
        Outcome::Pass
    }
}

pub(super) fn animation_instead_of_multiples(ctx: &ChartContext<'_>) -> Outcome {
    if !ctx.facts.animated && ctx.distinct_panels.len() < 2 {
        return Outcome::NotApplicable;
    }
    if ctx.facts.animated {
        Outcome::fail("animated frames or timeline")
    } else {
        Outcome::Pass
    }
}

pub(super) fn free_facet_scales(ctx: &ChartContext<'_>) -> Outcome {
    let mut domains: BTreeMap<usize, [f64; 2]> = BTreeMap::new();
    for axis in ctx
        .facts
        .axes
        .iter()
        .filter(|a| a.dim == AxisDim::Y && a.side == AxisSide::Left && a.overlaying.is_none())
    {
        if let Some(d) = axis.domain {
            domains.entry(axis.panel).or_insert(d);
        }
    }
    if ctx.facts.panels.len() < 2 || domains.len() < 2 {
        return Outcome::NotApplicable;
    }
    let list: Vec<[f64; 2]> = domains.into_values().collect();
    let first = list[0];
    let span = (first[1] - first[0]).abs().max(f64::EPSILON);
    if list
        .iter()
        .any(|d| ((d[0] - first[0]).abs() + (d[1] - first[1]).abs()) / span > 0.1)
    {
        Outcome::fail(format!("{} panels with different y ranges", list.len()))
    } else {
        Outcome::Pass
    }
}

pub(super) fn rainbow_colorscale(ctx: &ChartContext<'_>) -> Outcome {
    let (stops, order): (Vec<&str>, StopOrder) = if !ctx.facts.continuous_colors.is_empty() {
        let order = if ctx.facts.continuous_ordered {
            StopOrder::Scale
        } else {
            StopOrder::Unordered
        };
        (
            ctx.facts
                .continuous_colors
                .iter()
                .map(String::as_str)
                .collect(),
            order,
        )
    } else if ctx.facts.mark_count(&MarkKind::Cell) > 0 {
        let sampled = ctx
            .dom
            .metrics
            .palette_colors
            .iter()
            .filter(|c| c.figure == Some(ctx.index))
            .map(|c| c.color.as_str())
            .collect();
        (sampled, StopOrder::Unordered)
    } else {
        return Outcome::NotApplicable;
    };

    let mut colors: Vec<(f64, f64, f64)> = stops
        .iter()
        .filter_map(|c| parse_css_color(c))
        .map(oklch)
        .collect();
    if colors.len() < 5 {
        return Outcome::NotApplicable;
    }
    if is_ordered_lightness_scale(&mut colors, order) {
        Outcome::Pass
    } else {
        Outcome::fail(format!(
            "{} colour stops sweep hue without ordered lightness",
            colors.len()
        ))
    }
}

fn is_ordered_lightness_scale(colors: &mut [(f64, f64, f64)], order: StopOrder) -> bool {
    let ordered = order == StopOrder::Scale;
    if !ordered {
        colors.sort_by(|a, b| a.0.total_cmp(&b.0));
    }
    let hues: Vec<f64> = colors.iter().filter(|c| c.1 > 0.04).map(|c| c.2).collect();
    if hues.len() < 4 {
        return true;
    }
    let mut travel = 0.0;
    for w in hues.windows(2) {
        let d = (w[1] - w[0]).rem_euclid(360.0);
        travel += d.min(360.0 - d);
    }
    if ordered {
        let total: f64 = colors.windows(2).map(|w| (w[1].0 - w[0].0).abs()).sum();
        let net = (colors[colors.len() - 1].0 - colors[0].0).abs();
        return travel < 200.0 || total <= net * 1.3 + 0.05;
    }
    let mut net_hue = 0.0;
    for w in hues.windows(2) {
        let d = (w[1] - w[0] + 540.0).rem_euclid(360.0) - 180.0;
        net_hue += d;
    }
    travel < 200.0 || travel <= f64::abs(net_hue) * 1.3 + 20.0
}

pub(super) fn too_many_colors(chromatic: &[ChromaticEntry<'_>]) -> Outcome {
    if chromatic.len() < 2 {
        return Outcome::NotApplicable;
    }
    if chromatic.len() > 8 {
        Outcome::fail(format!(
            "{} distinct chromatic series colors",
            chromatic.len()
        ))
    } else {
        Outcome::Pass
    }
}

pub(super) fn oversaturated_fill(chromatic: &[ChromaticEntry<'_>]) -> Outcome {
    if !chromatic.iter().any(|c| c.area > AreaPx(4000.0)) {
        return Outcome::NotApplicable;
    }
    let violations: Vec<Violation> = chromatic
        .iter()
        .filter(|c| c.area > AreaPx(4000.0) && is_oversaturated_fill(c.rgb))
        .map(|c| {
            Violation::measured(format!(
                "high OKLab chroma fill {} over {:.0}px^2",
                c.color,
                c.area.value()
            ))
            .at(c.selector)
        })
        .collect();
    Outcome::from_violations(violations)
}

pub(super) fn cvd_collision(chromatic: &[ChromaticEntry<'_>]) -> Outcome {
    if chromatic.len() < 2 {
        return Outcome::NotApplicable;
    }
    let mut violations = Vec::new();
    for (i, c1) in chromatic.iter().enumerate() {
        for c2 in chromatic.iter().skip(i + 1) {
            let modes = cvd_collisions(c1.rgb, c2.rgb);
            if !modes.is_empty() {
                let mode_list: Vec<String> = modes.iter().map(ToString::to_string).collect();
                violations.push(
                    Violation::measured(format!(
                        "{} and {} collapse under {}",
                        c1.color,
                        c2.color,
                        mode_list.join(", ")
                    ))
                    .at(format!("{} <-> {}", c1.selector, c2.selector)),
                );
            }
        }
    }
    Outcome::from_violations(violations)
}

pub(super) fn smoothed_data(ctx: &ChartContext<'_>) -> Outcome {
    let mut lines = ctx
        .facts
        .lines
        .iter()
        .filter(|line| line.points >= 3)
        .peekable();
    if lines.peek().is_none() {
        Outcome::NotApplicable
    } else if lines.any(|line| line.curved) {
        Outcome::fail("spline-smoothed line")
    } else {
        Outcome::Pass
    }
}

/// Cleveland (1994) p.39 finds "3 to 10 tick marks are generally sufficient", but library
/// default time axes reach 11-23 on clean charts, so only clutter well past that fails.
const MAX_TICKS: f64 = 30.0;

pub(super) fn excess_ticks(ctx: &ChartContext<'_>) -> Outcome {
    if ctx.facts.axes.is_empty() {
        return Outcome::NotApplicable;
    }
    let mut violations = Vec::new();
    for axis in &ctx.facts.axes {
        let length = ctx.facts.panels.get(axis.panel).map_or(0.0, |p| {
            if axis.dim == AxisDim::X {
                p.width
            } else {
                p.height
            }
        });
        let ticks = axis_ticks(axis);
        let per_100 = if length > 0.0 {
            ticks * 100.0 / length
        } else {
            0.0
        };
        if ticks > MAX_TICKS || per_100 > 6.0 {
            violations.push(Violation::measured(format!(
                "{} ticks on the {} axis ({per_100:.1} per 100px)",
                axis.ticks, axis.dim
            )));
        }
    }
    Outcome::from_violations(violations)
}

fn axis_ticks(axis: &AxisFacts) -> f64 {
    f64::from(u32::try_from(axis.ticks).unwrap_or(u32::MAX))
}

pub(super) fn alphabetical_order(ctx: &ChartContext<'_>) -> Outcome {
    let mut bars: Vec<_> = ctx
        .facts
        .bars
        .iter()
        .filter(|b| b.label.is_some())
        .collect();
    if bars.len() < 5
        || bars
            .iter()
            .any(|b| is_ordinal_label(b.label.as_deref().unwrap_or_default()))
    {
        return Outcome::NotApplicable;
    }
    let horizontal = bars.iter().all(|b| b.width > b.height) && bars.iter().any(|b| b.width > 0.0);
    if bars.iter().all(|b| b.width > 0.0) {
        if horizontal {
            bars.sort_by(|a, b| a.y.total_cmp(&b.y));
        } else {
            bars.sort_by(|a, b| a.x.total_cmp(&b.x));
        }
    }
    let alphabetical = is_alphabetical(bars.iter().filter_map(|bar| bar.label.as_deref()));
    let values: Vec<f64> = bars
        .iter()
        .map(|b| {
            b.value
                .unwrap_or(if horizontal { b.width } else { b.height })
        })
        .collect();
    if alphabetical && !is_value_sorted(&values) {
        Outcome::fail(format!("{} bars in alphabetical order", bars.len()))
    } else {
        Outcome::Pass
    }
}

pub(super) fn zero_missing_ambiguity(ctx: &ChartContext<'_>) -> Outcome {
    if !ctx.facts.axes.iter().any(|a| a.scale == ScaleKind::Band) {
        return Outcome::NotApplicable;
    }
    if ctx.facts.bars.iter().any(|b| {
        b.label
            .as_deref()
            .is_some_and(|l| l.trim().parse::<f64>().is_ok())
    }) {
        return Outcome::NotApplicable;
    }
    let zero = ctx
        .facts
        .bars
        .iter()
        .filter(|b| {
            b.value.map_or(
                (b.width > 2.0 && b.height < 0.5) || (b.height > 2.0 && b.width < 0.5),
                |v| v == 0.0,
            )
        })
        .count();
    if zero == 0 {
        return Outcome::NotApplicable;
    }
    if any_text(ctx.texts, &MISSING_RE) {
        Outcome::Pass
    } else {
        Outcome::fail(format!("{zero} empty bars without a missing-value note"))
    }
}

#[cfg(test)]
mod tests {
    use super::{StopOrder, alphabetical_order, is_ordered_lightness_scale};
    use crate::rules::tests::{Verdict, chart};
    use serde_json::json;

    #[test]
    fn alphabetical_bar_order_boundaries() {
        for (labels, values, expected) in [
            ("ABCDE", [2, 1, 3, 5, 4], Verdict::Fail),
            ("AABCD", [2, 1, 3, 5, 4], Verdict::Fail),
            ("AAAAA", [2, 1, 3, 5, 4], Verdict::Pass),
            ("ABCDE", [1, 2, 2, 4, 5], Verdict::Pass),
            ("ABCDE", [5, 4, 4, 2, 1], Verdict::Pass),
            ("ABCDE", [1; 5], Verdict::Pass),
            ("ABCD", [2, 1, 3, 5, 4], Verdict::NotApplicable),
        ] {
            let bars: Vec<_> = labels
                .chars()
                .zip(values)
                .map(|(label, value)| json!({"label":label,"value":value}))
                .collect();
            let outcome = chart(json!({"bars":bars}), alphabetical_order);
            assert_eq!(Verdict::from(outcome), expected, "{labels} {values:?}");
        }
    }

    #[test]
    fn lightness_scale_boundaries() {
        let ramp = [0.2, 0.4, 0.6, 0.8];
        let zigzag = [0.2, 0.8, 0.4, 0.6];
        for (case, light, hue, order, expected) in [
            ("monotone", ramp, [0, 100, 200, 300], StopOrder::Scale, true),
            (
                "wide reversal",
                zigzag,
                [0, 100, 200, 300],
                StopOrder::Scale,
                false,
            ),
            (
                "hue wraps",
                zigzag,
                [340, 355, 5, 15],
                StopOrder::Scale,
                true,
            ),
            (
                "unordered smooth",
                zigzag,
                [0, 300, 100, 200],
                StopOrder::Unordered,
                true,
            ),
            (
                "unordered reversal",
                ramp,
                [0, 120, 0, 120],
                StopOrder::Unordered,
                false,
            ),
        ] {
            let mut colors: Vec<_> = light
                .into_iter()
                .zip(hue)
                .map(|(l, h)| (l, 0.1, f64::from(h)))
                .collect();
            assert_eq!(
                is_ordered_lightness_scale(&mut colors, order),
                expected,
                "{case}"
            );
        }
    }
}
