//! Encoding and form rules (12 findings): chart form, facets, color scales, CVD, ordering.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex::Regex;

use crate::color::{cvd_collisions, is_oversaturated_fill, oklch, parse_css_color};
use crate::ir::{AreaPx, AxisDim, AxisSide, MarkKind, ScaleKind};
use crate::primitives::{
    ChartContext, ChromaticEntry, EvalChain, HasLongLine, Outcome, Violation, any_text,
    distinct_panels, is_ordinal_label,
};
use crate::report::{AxisFacts, ChartFacts};

#[expect(clippy::expect_used, reason = "compile-time constant regex")]
static MISSING_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\bn/?a\b|missing|no data|not available|not published|no published")
        .expect("missing regex")
});

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StopOrder {
    Scale,
    Unordered,
}

pub(crate) fn pie_chart(ctx: &ChartContext<'_>) -> Outcome {
    let arcs = ctx.facts.mark_count(&MarkKind::Arc);
    if arcs < 2 && ctx.facts.bars.is_empty() {
        return Outcome::NotApplicable;
    }
    if arcs >= 2 {
        Outcome::Fail(vec![Violation::measured(format!("pie with {arcs} wedges"))])
    } else {
        Outcome::Pass
    }
}

pub(crate) fn small_data_chart(ctx: &ChartContext<'_>) -> Outcome {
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
        Outcome::Fail(vec![Violation::measured(format!(
            "{data_marks} values drawn"
        ))])
    } else {
        Outcome::Pass
    }
}

pub(crate) fn animation_instead_of_multiples(ctx: &ChartContext<'_>) -> Outcome {
    if !ctx.facts.animated && distinct_panels(ctx.facts).len() < 2 {
        return Outcome::NotApplicable;
    }
    if ctx.facts.animated {
        Outcome::Fail(vec![Violation::measured("animated frames or timeline")])
    } else {
        Outcome::Pass
    }
}

pub(crate) fn free_facet_scales(ctx: &ChartContext<'_>) -> Outcome {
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
        Outcome::Fail(vec![Violation::measured(format!(
            "{} panels with different y ranges",
            list.len()
        ))])
    } else {
        Outcome::Pass
    }
}

pub(crate) fn rainbow_colorscale(ctx: &ChartContext<'_>) -> Outcome {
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

    let colors: Vec<(f64, f64, f64)> = stops
        .iter()
        .filter_map(|c| parse_css_color(c))
        .map(oklch)
        .collect();
    if colors.len() < 5 {
        return Outcome::NotApplicable;
    }
    if is_ordered_lightness_scale(&colors, order) {
        Outcome::Pass
    } else {
        Outcome::Fail(vec![Violation::measured(format!(
            "{} colour stops sweep hue without ordered lightness",
            colors.len()
        ))])
    }
}

fn is_ordered_lightness_scale(colors: &[(f64, f64, f64)], order: StopOrder) -> bool {
    let ordered = order == StopOrder::Scale;
    let chromatic: Vec<&(f64, f64, f64)> = colors.iter().filter(|c| c.1 > 0.04).collect();
    if chromatic.len() < 4 {
        return true;
    }
    let mut seq: Vec<(f64, f64, f64)> = colors.to_vec();
    if !ordered {
        seq.sort_by(|a, b| a.0.total_cmp(&b.0));
    }
    let hues: Vec<f64> = seq.iter().filter(|c| c.1 > 0.04).map(|c| c.2).collect();
    let mut travel = 0.0;
    for w in hues.windows(2) {
        let d = (w[1] - w[0]).rem_euclid(360.0);
        travel += d.min(360.0 - d);
    }
    if ordered {
        let lightness: Vec<f64> = seq.iter().map(|c| c.0).collect();
        let total: f64 = lightness.windows(2).map(|w| (w[1] - w[0]).abs()).sum();
        let net = (lightness[lightness.len() - 1] - lightness[0]).abs();
        return travel < 200.0 || total <= net * 1.3 + 0.05;
    }
    let mut net_hue = 0.0;
    for w in hues.windows(2) {
        let d = (w[1] - w[0] + 540.0).rem_euclid(360.0) - 180.0;
        net_hue += d;
    }
    travel < 200.0 || travel <= f64::abs(net_hue) * 1.3 + 20.0
}

pub(crate) fn too_many_colors(chromatic: &[ChromaticEntry<'_>]) -> Outcome {
    if chromatic.len() < 2 {
        return Outcome::NotApplicable;
    }
    if chromatic.len() > 8 {
        Outcome::Fail(vec![
            Violation::measured(format!(
                "{} distinct chromatic series colors",
                chromatic.len()
            ))
            .at("svg"),
        ])
    } else {
        Outcome::Pass
    }
}

pub(crate) fn oversaturated_fill(chromatic: &[ChromaticEntry<'_>]) -> Outcome {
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

pub(crate) fn cvd_collision(chromatic: &[ChromaticEntry<'_>]) -> Outcome {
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

pub(crate) fn smoothed_data(ctx: &ChartContext<'_>) -> Outcome {
    EvalChain::on(ctx.facts).require(&HasLongLine(3)).deny(
        &|f: &&ChartFacts| f.lines.iter().any(|l| l.curved && l.points >= 3),
        |_| "spline-smoothed line".to_string(),
    )
}

/// Cleveland (1994) p.39: "From 3 to 10 tick marks are generally sufficient".
const MAX_SCALE_TICKS: f64 = 10.0;
const MAX_CATEGORY_TICKS: f64 = 30.0;

pub(crate) fn excess_ticks(ctx: &ChartContext<'_>) -> Outcome {
    if ctx.facts.axes.is_empty() {
        return Outcome::NotApplicable;
    }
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
        // Cleveland's 3 to 10 tick marks concern scales; category bands keep a looser bound.
        let max_ticks = match axis.scale {
            ScaleKind::Linear | ScaleKind::Log | ScaleKind::Time => MAX_SCALE_TICKS,
            ScaleKind::Band | ScaleKind::Unknown => MAX_CATEGORY_TICKS,
        };
        if ticks > max_ticks || per_100 > 6.0 {
            return Outcome::Fail(vec![Violation::measured(format!(
                "{} ticks on the {} axis ({per_100:.1} per 100px)",
                axis.ticks, axis.dim
            ))]);
        }
    }
    Outcome::Pass
}

fn axis_ticks(axis: &AxisFacts) -> f64 {
    f64::from(u32::try_from(axis.ticks).unwrap_or(u32::MAX))
}

pub(crate) fn alphabetical_order(ctx: &ChartContext<'_>) -> Outcome {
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
    let labels: Vec<String> = bars
        .iter()
        .map(|b| b.label.clone().unwrap_or_default().to_lowercase())
        .collect();
    let values: Vec<f64> = bars
        .iter()
        .map(|b| {
            b.value
                .unwrap_or(if horizontal { b.width } else { b.height })
        })
        .collect();
    let alphabetical = labels.windows(2).all(|w| w[0] < w[1]);
    let monotonic =
        values.windows(2).all(|w| w[0] >= w[1]) || values.windows(2).all(|w| w[0] <= w[1]);
    if alphabetical && !monotonic {
        Outcome::Fail(vec![Violation::measured(format!(
            "{} bars in alphabetical order",
            bars.len()
        ))])
    } else {
        Outcome::Pass
    }
}

pub(crate) fn zero_missing_ambiguity(ctx: &ChartContext<'_>) -> Outcome {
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
            b.value
                .map_or(b.width > 2.0 && b.height < 0.5, |v| v == 0.0)
        })
        .count();
    if zero == 0 {
        return Outcome::NotApplicable;
    }
    if any_text(ctx.texts, &MISSING_RE) {
        Outcome::Pass
    } else {
        Outcome::Fail(vec![Violation::measured(format!(
            "{zero} empty bars without a missing-value note"
        ))])
    }
}
