//! Words, legends, typography, geometry, and layout rules (20 findings).

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use regex::Regex;

use super::measurements::{ChartContext, has_title_unit, is_temporal_label, overlap_ratio};
use super::outcome::{Outcome, PageCollector, Violation};
use crate::color::{
    SrgbColor, WCAG_AA_LARGE, WCAG_AA_NORMAL, blend_over, contrast_ratio, oklab_distance,
    parse_css_color, parse_css_color_alpha,
};
use crate::facts::{DomView, has_source_note};
use crate::ir::{AxisDim, Contrast, Deg, FigureKind, MarkKind, Px, Ratio, RuleSource, ScaleKind};
use crate::probe_metrics::{ChartFacts, MeasuredText, PageRect, VirtualText};

pub(super) fn text_over_data_mark(ctx: &ChartContext<'_>) -> Outcome {
    let count = ctx.facts.mark_count(&MarkKind::OccludedText);
    if count > 0 {
        Outcome::fail(format!("annotations crossing bars or lines: {count}"))
    } else if ctx.figure.kind == FigureKind::Svg || ctx.figure.twin {
        Outcome::Pass
    } else {
        Outcome::NotApplicable
    }
}

pub(super) fn interactive_chrome(ctx: &ChartContext<'_>) -> Outcome {
    if ctx.facts.mark_count(&MarkKind::InteractiveControl) > 0 {
        Outcome::fail("visible interactive chart controls")
    } else if matches!(ctx.figure.backend.as_str(), "plotly" | "vega") {
        Outcome::Pass
    } else {
        Outcome::NotApplicable
    }
}

pub(super) fn horizontal_overflow(dom: &DomView<'_>, out: &mut PageCollector<'_, '_>) {
    let vw = dom.metrics.viewport_width;
    let sw = dom.metrics.scroll_width;
    if vw == 0 {
        return;
    }
    if sw > vw.saturating_add(1) {
        out.record(
            None,
            "document",
            Outcome::fail(format!(
                "page scroll width {sw}px exceeds {vw}px viewport by {}px",
                sw - vw
            )),
        );
    } else if !dom.metrics.figures.is_empty() || !dom.metrics.tables.is_empty() {
        out.record(None, "document", Outcome::Pass);
    }
}

static IDENTIFIER_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^([a-z][a-z0-9]*(_[a-z0-9]+)+|[a-z]+[A-Z][A-Za-z0-9]*)$")
        .expect("identifier regex")
});

pub(super) fn legend_instead_of_labels(ctx: &ChartContext<'_>) -> Outcome {
    let multi_panel = ctx.distinct_panels.len() >= 2;
    if multi_panel || ctx.facts.lines.len() < 2 {
        return Outcome::NotApplicable;
    }
    if let Some(legend) = &ctx.facts.legend
        && legend.entries.len() >= 2
        && !ctx.facts.direct_labels
    {
        Outcome::fail(format!(
            "legend with {} entries for {} lines",
            legend.entries.len(),
            ctx.facts.lines.len()
        ))
    } else {
        Outcome::Pass
    }
}

pub(super) fn legend_order_mismatch(ctx: &ChartContext<'_>) -> Outcome {
    let Some(legend) = &ctx.facts.legend else {
        return Outcome::NotApplicable;
    };
    if ctx.facts.lines.len() < 3 {
        return Outcome::NotApplicable;
    }
    let same = |a: &str, b: &str| match (parse_css_color(a), parse_css_color(b)) {
        (Some(x), Some(y)) => oklab_distance(x, y) < 0.03,
        _ => false,
    };
    let legend_colors: Vec<&str> = legend
        .entries
        .iter()
        .filter_map(|e| e.color.as_deref())
        .collect();
    let line_order: Vec<usize> = if ctx.distinct_panels.len() > 1 {
        let mut by_idx: BTreeMap<usize, Vec<f64>> = BTreeMap::new();
        for l in &ctx.facts.lines {
            if let Some(pos) = legend_colors
                .iter()
                .position(|c| l.color.as_deref().is_some_and(|lc| same(lc, c)))
            {
                by_idx.entry(pos).or_default().push(l.end_y);
            }
        }
        let mut means: Vec<(usize, f64)> = by_idx
            .into_iter()
            .map(|(idx, ys)| {
                let n = f64::from(u32::try_from(ys.len()).unwrap_or(1));
                (idx, ys.iter().sum::<f64>() / n)
            })
            .collect();
        means.sort_by(|a, b| a.1.total_cmp(&b.1));
        means.into_iter().map(|(idx, _)| idx).collect()
    } else {
        let mut lines: Vec<_> = ctx.facts.lines.iter().collect();
        lines.sort_by(|a, b| a.end_y.total_cmp(&b.end_y));
        lines
            .iter()
            .filter_map(|l| {
                legend_colors
                    .iter()
                    .position(|c| l.color.as_deref().is_some_and(|lc| same(lc, c)))
            })
            .collect()
    };
    if line_order.len() < 3 {
        return Outcome::NotApplicable;
    }
    if line_order.is_sorted() {
        Outcome::Pass
    } else {
        Outcome::fail(format!(
            "legend order {line_order:?} differs from line order"
        ))
    }
}

pub(super) fn legend_inside_plot(ctx: &ChartContext<'_>) -> Outcome {
    let Some(legend) = &ctx.facts.legend else {
        return Outcome::NotApplicable;
    };
    let rect = PageRect {
        x: legend.x,
        y: legend.y,
        width: legend.width,
        height: legend.height,
    };
    if ctx
        .facts
        .panels
        .iter()
        .any(|p| overlap_ratio(&rect, p) > Ratio(0.3))
    {
        Outcome::fail("legend box overlaps the plot area")
    } else {
        Outcome::Pass
    }
}

pub(super) fn data_on_axis_line(ctx: &ChartContext<'_>) -> Outcome {
    let points = &ctx.facts.points;
    if points.count == 0 {
        Outcome::NotApplicable
    } else if points.edge_touching >= 2 {
        Outcome::fail(format!("{} points on the plot edge", points.edge_touching))
    } else {
        Outcome::Pass
    }
}

pub(super) fn column_name_label(ctx: &ChartContext<'_>) -> Outcome {
    let mut titles = ctx
        .facts
        .axes
        .iter()
        .filter_map(|a| a.title.as_deref())
        .peekable();
    if titles.peek().is_none() {
        return Outcome::NotApplicable;
    }
    let violations = titles
        .filter(|t| IDENTIFIER_RE.is_match(t.trim()))
        .map(|name| Violation::measured(format!("axis titled with column name \"{name}\"")))
        .collect();
    Outcome::from_violations(violations)
}

pub(super) fn vertical_aspect_ratio(ctx: &ChartContext<'_>) -> Outcome {
    let long_horizontal_bars = ctx
        .facts
        .axes
        .iter()
        .any(|a| a.dim == AxisDim::Y && a.scale == ScaleKind::Band && a.ticks >= 8);
    let [panel] = ctx.distinct_panels.as_slice() else {
        return Outcome::NotApplicable;
    };
    if ctx.facts.mark_count(&MarkKind::Arc) > 0 || long_horizontal_bars {
        return Outcome::NotApplicable;
    }
    if panel.height > panel.width * 1.05 {
        Outcome::fail(format!(
            "plot area {:.0}x{:.0}px",
            panel.width, panel.height
        ))
    } else {
        Outcome::Pass
    }
}

pub(super) fn poor_banking(ctx: &ChartContext<'_>) -> Outcome {
    let is_step = |slopes: &[f64]| {
        let axis_aligned = slopes.iter().filter(|a| **a < 0.5 || **a > 89.5).count();
        axis_aligned * 10 > slopes.len() * 6
    };
    let mut slopes: Vec<f64> = ctx
        .facts
        .lines
        .iter()
        .filter(|l| !is_step(&l.slopes))
        .flat_map(|l| l.slopes.iter().copied())
        .collect();
    if slopes.len() < 10 {
        return Outcome::NotApplicable;
    }
    let middle = slopes.len() / 2;
    let median = *slopes.select_nth_unstable_by(middle, f64::total_cmp).1;
    if let Some(panel) = ctx
        .facts
        .panels
        .first()
        .filter(|p| p.height > 0.0 && p.width > p.height * 5.0)
    {
        Outcome::fail(format!(
            "plot aspect ratio {:.1}:1, median line slope {median:.1} degrees",
            panel.width / panel.height
        ))
    } else if !(4.0..=80.0).contains(&median) {
        Outcome::fail(format!("median line slope {median:.1} degrees"))
    } else {
        Outcome::Pass
    }
}

pub(super) fn missing_labels(ctx: &ChartContext<'_>) -> Outcome {
    let cartesian = ctx.facts.axes.iter().any(|a| a.dim == AxisDim::X)
        && ctx.facts.axes.iter().any(|a| a.dim == AxisDim::Y);
    if !cartesian || ctx.facts.mark_count(&MarkKind::Cell) > 0 {
        return Outcome::NotApplicable;
    }
    let titled = |dim: AxisDim| {
        ctx.facts
            .axes
            .iter()
            .any(|a| a.dim == dim && a.title.as_deref().is_some_and(|t| !t.trim().is_empty()))
    };
    let temporal_x = ctx.facts.axes.iter().any(|a| {
        if a.dim != AxisDim::X {
            return false;
        }
        if a.scale == ScaleKind::Time {
            return true;
        }
        let non_empty: Vec<&str> = a
            .labels
            .iter()
            .map(String::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        let temporal_hits = non_empty
            .iter()
            .filter(|label| is_temporal_label(label))
            .count();
        temporal_hits >= 1 && temporal_hits * 2 >= non_empty.len()
    });
    let title_names_unit = ctx.facts.title.as_deref().is_some_and(has_title_unit)
        || ctx.figure.caption.as_deref().is_some_and(has_title_unit);
    let has_figure_title = ctx
        .facts
        .title
        .as_deref()
        .is_some_and(|t| !t.trim().is_empty())
        || ctx
            .figure
            .caption
            .as_deref()
            .is_some_and(|t| !t.trim().is_empty());
    let horizontal_band_y = has_figure_title
        && ctx
            .facts
            .axes
            .iter()
            .any(|a| a.dim == AxisDim::Y && a.scale == ScaleKind::Band)
        && ctx
            .facts
            .axes
            .iter()
            .any(|a| a.dim == AxisDim::X && a.scale != ScaleKind::Band);
    let x_ok = titled(AxisDim::X) || temporal_x || (horizontal_band_y && title_names_unit);
    let y_ok = titled(AxisDim::Y) || title_names_unit || horizontal_band_y;
    match (x_ok, y_ok) {
        (false, false) => Outcome::fail("x and y axes have no titles"),
        (false, true) => Outcome::fail("x axis has no title"),
        (true, false) => Outcome::fail("y axis has no title"),
        (true, true) => Outcome::Pass,
    }
}

pub(super) fn missing_title(ctx: &ChartContext<'_>) -> Outcome {
    let caption_title = ctx
        .figure
        .caption
        .as_deref()
        .is_some_and(|c| !has_source_note(c) || c.len() > 120);
    if ctx
        .facts
        .title
        .as_deref()
        .is_none_or(|t| t.trim().is_empty())
        && !caption_title
    {
        Outcome::fail("chart has no title")
    } else {
        Outcome::Pass
    }
}

pub(super) fn missing_source(ctx: &ChartContext<'_>) -> Outcome {
    if ctx.texts.iter().any(|text| has_source_note(text)) {
        Outcome::Pass
    } else {
        Outcome::fail("no source note")
    }
}

pub(super) fn wasted_whitespace(dom: &DomView<'_>, out: &mut PageCollector<'_, '_>) {
    let metrics = dom.metrics;
    let single_view = f64::from(metrics.scroll_height) <= f64::from(metrics.viewport_height) * 1.25
        && metrics.figures.len() == 1
        && metrics.figures[0].kind != FigureKind::Table
        && !metrics.figures[0].has_probe_error();
    if single_view {
        let content_ratio = metrics.content_area_ratio.value();
        let outcome = if content_ratio > 0.0 && content_ratio < 0.15 {
            Outcome::fail(format!(
                "content covers {:.1}% of {}x{} viewport",
                content_ratio * 100.0,
                metrics.viewport_width,
                metrics.viewport_height
            ))
        } else {
            Outcome::Pass
        };
        // The figure gets credit for the check, but the viewport belongs to the page.
        out.mark_applied(0);
        out.record(None, "document", outcome);
        return;
    }
    for (idx, fig) in metrics.figures.iter().enumerate() {
        if fig.kind == FigureKind::Table || fig.width <= 0.0 || fig.height <= 0.0 {
            continue;
        }
        let Some(facts) = fig.valid_facts() else {
            continue;
        };
        if facts.panels.is_empty() {
            continue;
        }
        let panels_area: f64 = facts.panels.iter().map(|p| p.width * p.height).sum();
        let ratio = panels_area / (fig.width * fig.height);
        let outcome = if panels_area > 0.0 && ratio < 0.15 {
            Outcome::Fail(vec![
                Violation::measured(format!(
                    "plot panels cover {:.1}% of figure box",
                    ratio * 100.0
                ))
                .with_fix("Tighten figure margins so the plot area fills its frame cleanly."),
            ])
        } else {
            Outcome::Pass
        };
        let loc = fig.location();
        out.record(Some(idx), &loc, outcome);
    }
}

/// Library options can repeat a style across hundreds of unpositioned canvas labels.
fn check_unpositioned_text(
    dom: &DomView<'_>,
    out: &mut PageCollector<'_, '_>,
    check: impl Fn(&VirtualText, &ChartFacts) -> Outcome,
) {
    let mut meta = out.meta;
    meta.source = RuleSource::Figure;
    for (index, figure) in dom.metrics.figures.iter().enumerate() {
        let Some(facts) = figure.valid_facts() else {
            continue;
        };
        let mut outcome = Outcome::NotApplicable;
        for text in facts.virtual_texts.iter().filter(|v| v.x.is_none()) {
            match check(text, facts) {
                Outcome::NotApplicable => {}
                Outcome::Pass => outcome = Outcome::Pass,
                failure @ Outcome::Fail(_) => {
                    outcome = failure;
                    break;
                }
            }
        }
        match outcome {
            Outcome::NotApplicable => {}
            Outcome::Pass => out.mark_applied(index),
            Outcome::Fail(_) => out
                .results
                .record(meta, &figure.location(), Some(index), outcome),
        }
    }
}

pub(super) fn tiny_axis_labels(dom: &DomView<'_>, out: &mut PageCollector<'_, '_>) {
    for item in dom.texts.iter() {
        if item.figure.is_none() {
            continue;
        }
        let outcome = if item.font_size_px < Px(9.0) {
            Outcome::fail(format!(
                "{:.1}px font on \"{}\"",
                item.font_size_px.value(),
                item.text
            ))
        } else {
            Outcome::Pass
        };
        out.record(item.figure, &item.selector, outcome);
    }
    check_unpositioned_text(dom, out, |text, _| {
        if text.font_size_px < Px(9.0) {
            Outcome::fail(format!(
                "{:.1}px {} text \"{}\"",
                text.font_size_px.value(),
                text.role,
                text.text
            ))
        } else {
            Outcome::Pass
        }
    });
}

pub(super) fn rotated_ticks(dom: &DomView<'_>, out: &mut PageCollector<'_, '_>) {
    for item in dom.texts.iter() {
        let outcome = if item.rotation_deg > Deg(15.0) {
            Outcome::fail(format!(
                "{:.0}deg rotation on \"{}\"",
                item.rotation_deg.value(),
                item.text
            ))
        } else if item.figure.is_some() {
            Outcome::Pass
        } else {
            Outcome::NotApplicable
        };
        out.record(item.figure, &item.selector, outcome);
    }
    check_unpositioned_text(dom, out, |text, _| {
        if text.rotation_deg > Deg(15.0) {
            Outcome::fail(format!(
                "{:.0}deg {} text \"{}\"",
                text.rotation_deg.value(),
                text.role,
                text.text
            ))
        } else {
            Outcome::Pass
        }
    });
}

pub(super) fn clipped_text(dom: &DomView<'_>, out: &mut PageCollector<'_, '_>) {
    // Group clipped DOM text runs by enclosing clipping container + vertical line bucket so
    // multi-node headings (e.g. `<h2>{title} ({unit}) {date}</h2>`) emit one defect per element.
    struct ClippedGroup<'a> {
        figure: Option<usize>,
        selector: &'a str,
        max_overflow: f64,
        fragments: Vec<&'a str>,
    }

    let mut groups: BTreeMap<(Option<usize>, [i64; 4], i64), ClippedGroup<'_>> = BTreeMap::new();
    for item in dom.texts.iter() {
        if let Some(overflow) = clipped_overflow_px(item) {
            let clip = item.clip.expect("clipped_overflow_px requires clip");
            let key = (
                item.figure,
                [
                    quantize_px(clip.x),
                    quantize_px(clip.y),
                    quantize_px(clip.width),
                    quantize_px(clip.height),
                ],
                quantize_px(item.y / 6.0),
            );
            let entry = groups.entry(key).or_insert_with(|| ClippedGroup {
                figure: item.figure,
                selector: &item.selector,
                max_overflow: overflow,
                fragments: Vec::new(),
            });
            if overflow > entry.max_overflow {
                entry.max_overflow = overflow;
            }
            if !entry.fragments.contains(&item.text.as_str()) {
                entry.fragments.push(&item.text);
            }
        } else if item.figure.is_some() && item.clip.is_some() {
            out.record(item.figure, &item.selector, Outcome::Pass);
        }
    }

    for group in groups.into_values() {
        let joined = group.fragments.join(" ");
        let preview: String = joined.chars().take(80).collect();
        out.record(
            group.figure,
            group.selector,
            Outcome::fail(format!(
                "text \"{preview}\" is cut off by {:.0}px",
                group.max_overflow
            )),
        );
    }
}

fn quantize_px(value: f64) -> i64 {
    format!("{:.0}", value.clamp(-1e9, 1e9))
        .parse()
        .unwrap_or(0)
}

fn clipped_overflow_px(item: &MeasuredText) -> Option<f64> {
    let clip = item.clip?;
    let hidden = [
        clip.x - item.x,
        clip.y - item.y,
        (item.x + item.width) - (clip.x + clip.width),
        (item.y + item.height) - (clip.y + clip.height),
    ]
    .into_iter()
    .fold(0.0_f64, f64::max);
    (hidden > (item.font_size_px.value() * 0.35).max(2.0)).then_some(hidden)
}

/// WCAG 2.1 "large scale" text: at least 18 point (24 CSS px), or 14 point (18.66 px) bold.
fn is_large_scale_text(size: Px, weight: f64) -> bool {
    size >= Px(24.0) || (weight >= 700.0 && size >= Px(18.66))
}

fn check_contrast(
    color: &str,
    background: SrgbColor,
    size: Px,
    weight: f64,
    description: std::fmt::Arguments<'_>,
) -> Outcome {
    let Some((fg, alpha)) = parse_css_color_alpha(color) else {
        return Outcome::NotApplicable;
    };
    let ratio = Contrast(contrast_ratio(
        blend_over(fg, alpha, background),
        background,
    ));
    let min_ratio = if is_large_scale_text(size, weight) {
        Contrast(WCAG_AA_LARGE)
    } else {
        Contrast(WCAG_AA_NORMAL)
    };
    if ratio >= min_ratio {
        return Outcome::Pass;
    }
    Outcome::Fail(vec![
        Violation::measured(format!("{:.2}:1 {description}", ratio.value())).with_fix(format!(
            "Darken or lighten text color to reach at least {:.1}:1 contrast.",
            min_ratio.value()
        )),
    ])
}

pub(super) fn low_contrast(dom: &DomView<'_>, out: &mut PageCollector<'_, '_>) {
    for item in dom.texts.iter() {
        let Some(bg) = parse_css_color(&item.background) else {
            continue;
        };
        let outcome = check_contrast(
            &item.color,
            bg,
            item.font_size_px,
            item.font_weight,
            format_args!(
                "WCAG contrast ({} on {}) for \"{}\"",
                item.color, item.background, item.text
            ),
        );
        if item.figure.is_some() || matches!(outcome, Outcome::Fail(_)) {
            out.record(item.figure, &item.selector, outcome);
        }
    }
    check_unpositioned_text(dom, out, |text, facts| {
        let bg = facts
            .background
            .as_deref()
            .and_then(parse_css_color)
            .unwrap_or(SrgbColor::WHITE);
        check_contrast(
            &text.color,
            bg,
            text.font_size_px,
            400.0,
            format_args!("contrast for {} text \"{}\"", text.role, text.text),
        )
    });
}

fn check_all_caps(text: &str, role: &str) -> Outcome {
    if !text.trim().contains(' ') {
        return Outcome::NotApplicable;
    }
    let mut letters = text.chars().filter(|c| c.is_alphabetic());
    if letters.clone().nth(9).is_none() {
        Outcome::NotApplicable
    } else if letters.all(char::is_uppercase) {
        Outcome::fail(format!("ALL CAPS {role} \"{text}\""))
    } else {
        Outcome::Pass
    }
}

pub(super) fn all_caps_text(dom: &DomView<'_>, out: &mut PageCollector<'_, '_>) {
    for item in dom.texts.iter().filter(|item| !item.is_code) {
        let outcome = check_all_caps(&item.text, "label");
        if item.figure.is_some() || matches!(outcome, Outcome::Fail(_)) {
            out.record(item.figure, &item.selector, outcome);
        }
    }
    check_unpositioned_text(dom, out, |text, _| check_all_caps(&text.text, &text.role));
}

pub(super) fn label_collision(dom: &DomView<'_>, out: &mut PageCollector<'_, '_>) {
    let items = dom.texts.as_ref();
    let mut fig_text_counts: BTreeMap<usize, usize> = BTreeMap::new();
    for item in items {
        if !item.is_code
            && let Some(fi) = item.figure
        {
            *fig_text_counts.entry(fi).or_insert(0) += 1;
        }
    }
    for (fi, count) in fig_text_counts {
        if count >= 2 {
            out.mark_applied(fi);
        }
    }
    let mut order: Vec<_> = items.iter().map(|item| (item, line_boxes(item))).collect();
    order.sort_by(|(a, _), (b, _)| a.y.total_cmp(&b.y));
    let mut reported_pairs = BTreeSet::new();
    for (pos, (a, a_lines)) in order.iter().enumerate() {
        let a_bottom = a.y + a.height;
        for (b, b_lines) in &order[pos + 1..] {
            if b.y >= a_bottom {
                break;
            }
            if a.figure != b.figure || (a.is_code && b.is_code) || !lines_collide(a_lines, b_lines)
            {
                continue;
            }
            let first = (a.selector.as_str(), a.text.as_str());
            let second = (b.selector.as_str(), b.text.as_str());
            if reported_pairs.insert((a.figure, first.min(second), first.max(second))) {
                let loc = format!("{} <-> {}", a.selector, b.selector);
                let v = Violation::measured(format!(
                    "overlapping text \"{}\" and \"{}\"",
                    a.text, b.text
                ));
                out.record(a.figure, &loc, Outcome::Fail(vec![v]));
            }
        }
    }
}

fn line_boxes(item: &MeasuredText) -> Cow<'_, [[f64; 4]]> {
    let lines = if item.lines.is_empty() {
        Cow::Owned(vec![[item.x, item.y, item.width, item.height]])
    } else {
        Cow::Borrowed(item.lines.as_slice())
    };
    let Some(v) = item.visible else { return lines };
    lines
        .iter()
        .copied()
        .filter_map(|[x, y, w, h]| {
            let x1 = x.max(v.x);
            let y1 = y.max(v.y);
            let x2 = (x + w).min(v.x + v.width);
            let y2 = (y + h).min(v.y + v.height);
            (x2 > x1 && y2 > y1).then_some([x1, y1, x2 - x1, y2 - y1])
        })
        .collect()
}

fn lines_collide(la: &[[f64; 4]], lb: &[[f64; 4]]) -> bool {
    la.iter().any(|ra| {
        lb.iter().any(|rb| {
            let dx = (ra[0] + ra[2]).min(rb[0] + rb[2]) - ra[0].max(rb[0]);
            let dy = (ra[1] + ra[3]).min(rb[1] + rb[3]) - ra[1].max(rb[1]);
            dx > 2.0 && dy > 0.4 * ra[3].min(rb[3])
        })
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{Outcome, clipped_overflow_px, missing_labels, poor_banking};
    use crate::catalog::{Profile, RuleCatalog};
    use crate::ir::{FindingId, RuleSource};
    use crate::rules::evaluate_dom;
    use crate::rules::tests::{Verdict, chart, chart_metrics};

    #[test]
    fn canvas_contrast_boundaries() {
        let catalog = RuleCatalog::load_embedded().expect("embedded catalog");
        for (case, background, color, size, failures) in [
            ("light on dark", "#000", "#fff", 14, 0),
            ("translucent on dark", "#000", "#fff3", 14, 1),
            ("regular text", "#fff", "#949494", 23, 1),
            ("large text", "#fff", "#949494", 24, 0),
            ("unknown background", "unknown", "#fff", 24, 1),
        ] {
            let label = json!({"text":"ABCDEFGHIJK", "font_size_px":size, "color":color});
            let mut metrics =
                chart_metrics(json!({"background": background, "virtual_texts":[label,label]}));
            let (defects, applied) = evaluate_dom(&mut metrics, catalog, Profile::Publication);
            assert!(applied.contains(&FindingId::LowContrast), "{case}");
            assert!(!applied.contains(&FindingId::AllCapsText), "{case}");
            let contrast = defects
                .iter()
                .filter(|d| d.rule_id == FindingId::LowContrast);
            assert_eq!(contrast.clone().count(), failures, "{case}");
            for defect in contrast {
                assert_eq!(defect.source, RuleSource::Figure, "{case}");
                assert_eq!(defect.figure, Some(0), "{case}");
            }
        }
    }

    #[test]
    fn coincident_canvas_labels_report_every_distinct_pair() {
        let catalog = RuleCatalog::load_embedded().expect("embedded catalog");
        for count in 0..=5 {
            let labels: Vec<_> = (0..count)
                .map(|i| {
                    json!({
                        "text": i.to_string(), "x":10, "y":10, "width":40, "height":14,
                        "font_size_px":14, "color":"#000"
                    })
                })
                .collect();
            let mut metrics = chart_metrics(json!({"background":"#fff", "virtual_texts":labels}));
            let (defects, _) = evaluate_dom(&mut metrics, catalog, Profile::Publication);
            let pairs = defects
                .iter()
                .filter(|d| d.rule_id == FindingId::LabelCollision)
                .count();
            assert_eq!(pairs, (0..count).sum::<usize>(), "{count} labels");
        }
    }
    #[test]
    fn missing_axis_label_boundaries() {
        for (x, y, missing) in [
            ("Year", "Sales", None),
            (" ", "Sales", Some("x")),
            ("Year", "", Some("y")),
            ("", "", Some("xy")),
        ] {
            let facts = json!({"axes":[{"dim":"x","title":x},{"dim":"y","title":y}]});
            let actual = chart(facts, missing_labels);
            if let Outcome::Fail(violations) = actual {
                let dimensions: String = violations[0]
                    .measured
                    .split_whitespace()
                    .filter(|w| matches!(*w, "x" | "y"))
                    .collect();
                assert_eq!(Some(dimensions.as_str()), missing, "x={x:?}, y={y:?}");
            } else {
                assert!(
                    missing.is_none() && matches!(actual, Outcome::Pass),
                    "x={x:?}, y={y:?}: {actual:?}"
                );
            }
        }
    }

    #[test]
    fn banking_boundaries() {
        for (name, width, slopes, expected) in [
            ("too few", 500, vec![2; 9], Verdict::NotApplicable),
            ("stairs", 500, vec![90; 10], Verdict::NotApplicable),
            ("low limit", 500, vec![4; 10], Verdict::Pass),
            ("high limit", 500, vec![80; 10], Verdict::Pass),
            (
                "median below",
                500,
                vec![3, 3, 3, 3, 3, 3, 45, 45, 45, 45],
                Verdict::Fail,
            ),
            ("median above", 500, vec![81; 10], Verdict::Fail),
            ("squashed", 501, vec![45; 10], Verdict::Fail),
        ] {
            let facts = json!({"panels":[{"x":0,"y":0,"width":width,"height":100}],"lines":[{"slopes":slopes}]});
            assert_eq!(
                Verdict::from(chart(facts, poor_banking)),
                expected,
                "{name}"
            );
        }
    }

    #[test]
    fn clipping_boundaries() {
        for (case, x, y, size, expected) in [
            ("two pixel floor", -2, 0, 5, None),
            ("past floor", 0, -3, 5, Some(3.0)),
            ("35 percent", 7, 0, 20, None),
            ("past right", 8, 0, 20, Some(8.0)),
            ("largest edge", -8, 11, 20, Some(11.0)),
        ] {
            let item=serde_json::from_value(json!({
                "text":"label","selector":"p","font_size_px":size,"color":"#000","background":"#fff",
                "rotation_deg":0,"is_svg":false,"x":x,"y":y,"width":80,"height":20,
                "clip":{"x":0,"y":0,"width":80,"height":20}
            })).expect(case);
            assert_eq!(clipped_overflow_px(&item), expected, "{case}");
        }
    }

    #[test]
    fn missing_labels_exempts_temporal_x_and_title_unit() {
        for (case, facts, expected) in [
            (
                "powerview timestamp x and unit in title",
                json!({
                    "title": "Day-Ahead Price Germany (EUR/MWh)",
                    "axes": [
                        {"dim": "x", "scale": "band", "labels": ["12-15 13:00", "12-16 00:00", "12-16 12:00"]},
                        {"dim": "y", "scale": "linear"}
                    ]
                }),
                Verdict::Pass,
            ),
            (
                "mobile narrow single timestamp tick and unit in title",
                json!({
                    "title": "Day-Ahead Price Germany (EUR/MWh)",
                    "axes": [
                        {"dim": "x", "scale": "band", "labels": ["12-15 14:00"]},
                        {"dim": "y", "scale": "linear"}
                    ]
                }),
                Verdict::Pass,
            ),
            (
                "time scale x without title unit still requires y title",
                json!({
                    "title": "Day-Ahead Price Germany",
                    "axes": [
                        {"dim": "x", "scale": "time"},
                        {"dim": "y", "scale": "linear"}
                    ]
                }),
                Verdict::Fail,
            ),
            (
                "non-temporal x with title unit still requires x title",
                json!({
                    "title": "Output by Plant (MW)",
                    "axes": [
                        {"dim": "x", "scale": "band", "labels": ["Alpha", "Beta", "Gamma"]},
                        {"dim": "y", "scale": "linear"}
                    ]
                }),
                Verdict::Fail,
            ),
            (
                "horizontal bar chart with titled x and figure title exempts category y",
                json!({
                    "title": "Great Britain · Generation by fuel",
                    "axes": [
                        {"dim": "y", "scale": "band", "labels": ["Wind", "Gas", "Nuclear"]},
                        {"dim": "x", "scale": "linear", "title": "Output (MW)"}
                    ]
                }),
                Verdict::Pass,
            ),
            (
                "horizontal bar chart without figure title still requires y title",
                json!({
                    "axes": [
                        {"dim": "y", "scale": "band", "labels": ["Wind", "Gas", "Nuclear"]},
                        {"dim": "x", "scale": "linear", "title": "Output (MW)"}
                    ]
                }),
                Verdict::Fail,
            ),
        ] {
            assert_eq!(
                Verdict::from(chart(facts, missing_labels)),
                expected,
                "{case}"
            );
        }
    }

    #[test]
    fn clipped_text_deduplicates_per_heading_container() {
        let catalog = RuleCatalog::load_embedded().expect("embedded catalog");
        let mut metrics = chart_metrics(json!({}));
        metrics.text_items = serde_json::from_value(json!([
            {"text":"Wind Power Germany","selector":"h2","font_size_px":14,"color":"#000","background":"#fff","rotation_deg":0,"is_svg":false,"x":10,"y":12,"width":160,"height":18,"clip":{"x":10,"y":12,"width":100,"height":18}},
            {"text":"(","selector":"h2","font_size_px":14,"color":"#000","background":"#fff","rotation_deg":0,"is_svg":false,"x":170,"y":12,"width":6,"height":18,"clip":{"x":10,"y":12,"width":100,"height":18}},
            {"text":"MW","selector":"h2","font_size_px":14,"color":"#000","background":"#fff","rotation_deg":0,"is_svg":false,"x":176,"y":12,"width":24,"height":18,"clip":{"x":10,"y":12,"width":100,"height":18}},
            {"text":")","selector":"h2","font_size_px":14,"color":"#000","background":"#fff","rotation_deg":0,"is_svg":false,"x":200,"y":12,"width":6,"height":18,"clip":{"x":10,"y":12,"width":100,"height":18}}
        ])).expect("clipped heading runs");
        let (defects, _) = evaluate_dom(&mut metrics, catalog, Profile::Dashboard);
        let hits: Vec<_> = defects
            .iter()
            .filter(|d| d.rule_id == FindingId::ClippedText)
            .collect();
        assert_eq!(
            hits.len(),
            1,
            "sibling text runs in one clipped heading collapse to one hit: {hits:?}"
        );
        assert!(hits[0].measured.contains("96px"), "{hits:?}");
    }

    #[test]
    fn horizontal_overflow_boundaries() {
        let catalog = RuleCatalog::load_embedded().expect("embedded catalog");
        for (vw, sw, expected) in [(390, 390, 0), (390, 391, 0), (390, 420, 1)] {
            let mut metrics = chart_metrics(json!({}));
            metrics.viewport_width = vw;
            metrics.scroll_width = sw;
            let (defects, applied) = evaluate_dom(&mut metrics, catalog, Profile::Dashboard);
            assert!(
                applied.contains(&FindingId::HorizontalOverflow),
                "vw={vw} sw={sw}"
            );
            let count = defects
                .iter()
                .filter(|d| d.rule_id == FindingId::HorizontalOverflow)
                .count();
            assert_eq!(count, expected, "vw={vw} sw={sw}");
        }
    }
}
