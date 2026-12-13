//! Words, legends, typography, geometry, and layout rules (17 findings).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use regex::Regex;

use crate::color::{
    blend_over, contrast_ratio, oklab_distance, parse_css_color, parse_css_color_alpha,
};
use crate::facts::DomView;
use crate::ir::{AxisDim, Contrast, Deg, FigureKind, MarkKind, Px, Ratio, RuleSource, ScaleKind};
use crate::primitives::{
    ChartContext, EvalChain, Outcome, PageCollector, SOURCE_RE, Violation, any_text,
    distinct_panels, overlap_ratio,
};
use crate::report::{ChartFacts, MeasuredText, PageRect};

#[expect(clippy::expect_used, reason = "compile-time constant regex")]
static IDENTIFIER_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^([a-z][a-z0-9]*(_[a-z0-9]+)+|[a-z]+[A-Z][A-Za-z0-9]*)$")
        .expect("identifier regex")
});

// --- Chart-scoped legend, label, and aspect rules (11 findings) ---

pub(crate) fn legend_instead_of_labels(ctx: &ChartContext<'_>) -> Outcome {
    let multi_panel = distinct_panels(ctx.facts).len() >= 2;
    if multi_panel || ctx.facts.lines.len() < 2 {
        return Outcome::NotApplicable;
    }
    if let Some(legend) = &ctx.facts.legend
        && legend.entries.len() >= 2
        && !ctx.facts.direct_labels
    {
        Outcome::Fail(vec![Violation::measured(format!(
            "legend with {} entries for {} lines",
            legend.entries.len(),
            ctx.facts.lines.len()
        ))])
    } else {
        Outcome::Pass
    }
}

pub(crate) fn legend_order_mismatch(ctx: &ChartContext<'_>) -> Outcome {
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
    let line_order: Vec<usize> = if distinct_panels(ctx.facts).len() > 1 {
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
    if line_order.windows(2).any(|w| w[0] > w[1]) {
        Outcome::Fail(vec![Violation::measured(format!(
            "legend order {line_order:?} differs from line order"
        ))])
    } else {
        Outcome::Pass
    }
}

pub(crate) fn legend_inside_plot(ctx: &ChartContext<'_>) -> Outcome {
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
        Outcome::Fail(vec![Violation::measured(
            "legend box overlaps the plot area",
        )])
    } else {
        Outcome::Pass
    }
}

pub(crate) fn data_on_axis_line(ctx: &ChartContext<'_>) -> Outcome {
    EvalChain::on(ctx.facts)
        .require(&|f: &&ChartFacts| f.points.count > 0)
        .deny(&|f: &&ChartFacts| f.points.edge_touching >= 2, |f| {
            format!("{} points on the plot edge", f.points.edge_touching)
        })
}

pub(crate) fn column_name_label(ctx: &ChartContext<'_>) -> Outcome {
    if !ctx.facts.axes.iter().any(|a| a.title.is_some()) {
        return Outcome::NotApplicable;
    }
    let violation = ctx
        .facts
        .axes
        .iter()
        .filter_map(|a| a.title.as_deref())
        .find(|t| IDENTIFIER_RE.is_match(t.trim()))
        .map(|name| Violation::measured(format!("axis titled with column name \"{name}\"")));
    Outcome::from_opt(violation)
}

pub(crate) fn vertical_aspect_ratio(ctx: &ChartContext<'_>) -> Outcome {
    let long_horizontal_bars = ctx
        .facts
        .axes
        .iter()
        .any(|a| a.dim == AxisDim::Y && a.scale == ScaleKind::Band && a.ticks >= 8);
    let unique_panels = distinct_panels(ctx.facts);
    let [panel] = unique_panels.as_slice() else {
        return Outcome::NotApplicable;
    };
    if ctx.facts.mark_count(&MarkKind::Arc) > 0 || long_horizontal_bars {
        return Outcome::NotApplicable;
    }
    if panel.height > panel.width * 1.05 {
        Outcome::Fail(vec![Violation::measured(format!(
            "plot area {:.0}x{:.0}px",
            panel.width, panel.height
        ))])
    } else {
        Outcome::Pass
    }
}

pub(crate) fn poor_banking(ctx: &ChartContext<'_>) -> Outcome {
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
    slopes.sort_by(f64::total_cmp);
    let median = slopes[slopes.len() / 2];
    let squashed = ctx
        .facts
        .panels
        .first()
        .is_some_and(|p| p.width > p.height * 5.0);
    if median < 4.0 || median > 80.0 || squashed {
        Outcome::Fail(vec![Violation::measured(format!(
            "median line slope {median:.1} degrees"
        ))])
    } else {
        Outcome::Pass
    }
}

pub(crate) fn missing_labels(ctx: &ChartContext<'_>) -> Outcome {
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
    if !titled(AxisDim::X) || !titled(AxisDim::Y) {
        let missing = if titled(AxisDim::X) { "y" } else { "x" };
        Outcome::Fail(vec![Violation::measured(format!(
            "{missing} axis has no title"
        ))])
    } else {
        Outcome::Pass
    }
}

pub(crate) fn missing_title(ctx: &ChartContext<'_>) -> Outcome {
    let caption_title = ctx
        .figure
        .caption
        .as_deref()
        .is_some_and(|c| !SOURCE_RE.is_match(c) || c.len() > 120);
    if ctx
        .facts
        .title
        .as_deref()
        .is_none_or(|t| t.trim().is_empty())
        && !caption_title
    {
        Outcome::Fail(vec![Violation::measured("chart has no title")])
    } else {
        Outcome::Pass
    }
}

pub(crate) fn missing_source(ctx: &ChartContext<'_>) -> Outcome {
    if any_text(ctx.texts, &SOURCE_RE) {
        Outcome::Pass
    } else {
        Outcome::Fail(vec![Violation::measured("no source note")])
    }
}

// --- Page & DOM/Canvas Text Rules (6 findings) ---

pub(crate) fn wasted_whitespace(dom: &DomView<'_>, out: &mut PageCollector<'_>) {
    let metrics = dom.metrics;
    let single_view = f64::from(metrics.scroll_height) <= f64::from(metrics.viewport_height) * 1.25
        && metrics.figures.len() == 1
        && metrics.figures[0].kind != FigureKind::Table;
    if single_view {
        let content_ratio = metrics.content_area_ratio.value();
        let outcome = if content_ratio > 0.0 && content_ratio < 0.15 {
            Outcome::Fail(vec![Violation::measured(format!(
                "content covers {:.1}% of {}x{} viewport",
                content_ratio * 100.0,
                metrics.viewport_width,
                metrics.viewport_height
            ))])
        } else {
            Outcome::Pass
        };
        out.record(Some(0), None, "document", outcome);
        return;
    }
    for (idx, fig) in metrics.figures.iter().enumerate() {
        if fig.kind == FigureKind::Table || fig.width <= 0.0 || fig.height <= 0.0 {
            continue;
        }
        let Some(facts) = &fig.facts else { continue };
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
        let loc = format!("{} [{}]", fig.selector, fig.backend);
        out.record(Some(idx), Some(idx), &loc, outcome);
    }
}

pub(crate) fn tiny_axis_labels(dom: &DomView<'_>, out: &mut PageCollector<'_>) {
    for item in &dom.texts {
        if item.figure.is_none() {
            continue;
        }
        let outcome = if item.font_size_px < Px(9.0) {
            Outcome::Fail(vec![Violation::measured(format!(
                "{:.1}px font on \"{}\"",
                item.font_size_px.value(),
                item.text
            ))])
        } else {
            Outcome::Pass
        };
        out.record(item.figure, item.figure, &item.selector, outcome);
    }
    for (idx, fig) in dom.metrics.figures.iter().enumerate() {
        let Some(facts) = &fig.facts else { continue };
        let loc = format!("{} [{}]", fig.selector, fig.backend);
        let mut emitted = false;
        for vt in facts.virtual_texts.iter().filter(|v| v.x.is_none()) {
            let outcome = if vt.font_size_px < Px(9.0) && !emitted {
                emitted = true;
                Outcome::Fail(vec![
                    Violation::measured(format!(
                        "{:.1}px {} text \"{}\"",
                        vt.font_size_px.value(),
                        vt.role,
                        vt.text
                    ))
                    .with_source(RuleSource::Figure),
                ])
            } else {
                Outcome::Pass
            };
            out.record(Some(idx), Some(idx), &loc, outcome);
        }
    }
}

pub(crate) fn rotated_ticks(dom: &DomView<'_>, out: &mut PageCollector<'_>) {
    for item in &dom.texts {
        let outcome = if item.rotation_deg > Deg(15.0) {
            Outcome::Fail(vec![Violation::measured(format!(
                "{:.0}deg rotation on \"{}\"",
                item.rotation_deg.value(),
                item.text
            ))])
        } else if item.figure.is_some() {
            Outcome::Pass
        } else {
            Outcome::NotApplicable
        };
        out.record(item.figure, item.figure, &item.selector, outcome);
    }
    for (idx, fig) in dom.metrics.figures.iter().enumerate() {
        let Some(facts) = &fig.facts else { continue };
        let loc = format!("{} [{}]", fig.selector, fig.backend);
        let mut emitted = false;
        for vt in facts.virtual_texts.iter().filter(|v| v.x.is_none()) {
            let outcome = if vt.rotation_deg > Deg(15.0) && !emitted {
                emitted = true;
                Outcome::Fail(vec![
                    Violation::measured(format!(
                        "{:.0}deg {} text \"{}\"",
                        vt.rotation_deg.value(),
                        vt.role,
                        vt.text
                    ))
                    .with_source(RuleSource::Figure),
                ])
            } else {
                Outcome::Pass
            };
            out.record(Some(idx), Some(idx), &loc, outcome);
        }
    }
}

pub(crate) fn clipped_text(dom: &DomView<'_>, out: &mut PageCollector<'_>) {
    for item in &dom.texts {
        let outcome = if let Some(overflow) = clipped_overflow_px(item) {
            Outcome::Fail(vec![Violation::measured(format!(
                "text \"{}\" is cut off by {overflow:.0}px",
                item.text
            ))])
        } else if item.figure.is_some() && item.clip.is_some() {
            Outcome::Pass
        } else {
            Outcome::NotApplicable
        };
        out.record(item.figure, item.figure, &item.selector, outcome);
    }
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

pub(crate) fn low_contrast(dom: &DomView<'_>, out: &mut PageCollector<'_>) {
    for item in &dom.texts {
        let (Some((fg, alpha)), Some(bg)) = (
            parse_css_color_alpha(&item.color),
            parse_css_color(&item.background),
        ) else {
            continue;
        };
        let ratio = Contrast(contrast_ratio(blend_over(fg, alpha, bg), bg));
        let min_ratio = if is_large_scale_text(item.font_size_px, item.font_weight) {
            Contrast(3.0)
        } else {
            Contrast(4.5)
        };
        let outcome = if ratio < min_ratio {
            Outcome::Fail(vec![
                Violation::measured(format!(
                    "{:.2}:1 WCAG contrast ({} on {}) for \"{}\"",
                    ratio.value(),
                    item.color,
                    item.background,
                    item.text
                ))
                .with_fix(format!(
                    "Darken or lighten text color to reach at least {:.1}:1 contrast.",
                    min_ratio.value()
                )),
            ])
        } else if item.figure.is_some() {
            Outcome::Pass
        } else {
            Outcome::NotApplicable
        };
        out.record(item.figure, item.figure, &item.selector, outcome);
    }
    let white = parse_css_color("#ffffff");
    for (idx, fig) in dom.metrics.figures.iter().enumerate() {
        let Some(facts) = &fig.facts else { continue };
        let loc = format!("{} [{}]", fig.selector, fig.backend);
        let mut emitted = false;
        for vt in facts.virtual_texts.iter().filter(|v| v.x.is_none()) {
            let (Some(fg), Some(bg)) = (parse_css_color(&vt.color), white) else {
                continue;
            };
            let ratio = Contrast(contrast_ratio(fg, bg));
            let outcome = if ratio < Contrast(4.5) && !emitted {
                emitted = true;
                Outcome::Fail(vec![
                    Violation::measured(format!(
                        "{:.2}:1 contrast for {} text \"{}\"",
                        ratio.value(),
                        vt.role,
                        vt.text
                    ))
                    .with_fix("Darken text to reach at least 4.5:1 contrast.")
                    .with_source(RuleSource::Figure),
                ])
            } else {
                Outcome::Pass
            };
            out.record(Some(idx), Some(idx), &loc, outcome);
        }
    }
}

pub(crate) fn all_caps_text(dom: &DomView<'_>, out: &mut PageCollector<'_>) {
    for item in &dom.texts {
        let letters: Vec<char> = item.text.chars().filter(|c| c.is_alphabetic()).collect();
        let identifier = !item.text.trim().contains(' ');
        if item.is_code || identifier || letters.len() < 10 {
            continue;
        }
        let outcome = if letters.iter().all(|c| c.is_uppercase()) {
            Outcome::Fail(vec![Violation::measured(format!(
                "ALL CAPS label \"{}\"",
                item.text
            ))])
        } else if item.figure.is_some() {
            Outcome::Pass
        } else {
            Outcome::NotApplicable
        };
        out.record(item.figure, item.figure, &item.selector, outcome);
    }
    for (idx, fig) in dom.metrics.figures.iter().enumerate() {
        let Some(facts) = &fig.facts else { continue };
        let loc = format!("{} [{}]", fig.selector, fig.backend);
        let mut emitted = false;
        for vt in facts.virtual_texts.iter().filter(|v| v.x.is_none()) {
            let letters: Vec<char> = vt.text.chars().filter(|c| c.is_alphabetic()).collect();
            if letters.len() < 10 {
                continue;
            }
            let outcome = if letters.iter().all(|c| c.is_uppercase()) && !emitted {
                emitted = true;
                Outcome::Fail(vec![
                    Violation::measured(format!("ALL CAPS {} \"{}\"", vt.role, vt.text))
                        .with_source(RuleSource::Figure),
                ])
            } else {
                Outcome::Pass
            };
            out.record(Some(idx), Some(idx), &loc, outcome);
        }
    }
}

pub(crate) fn label_collision(dom: &DomView<'_>, out: &mut PageCollector<'_>) {
    let items = &dom.texts;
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
            out.record(Some(fi), Some(fi), "", Outcome::Pass);
        }
    }
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by(|&a, &b| items[a].y.total_cmp(&items[b].y));
    let mut reported_pairs = BTreeSet::new();
    for (pos, &i) in order.iter().enumerate() {
        let a = &items[i];
        let a_bottom = a.y + a.height;
        for &j in &order[pos + 1..] {
            let b = &items[j];
            if b.y >= a_bottom {
                break;
            }
            if a.figure != b.figure || (a.is_code && b.is_code) || !lines_collide(a, b) {
                continue;
            }
            if reported_pairs.insert((a.selector.clone(), b.selector.clone())) {
                let loc = format!("{} <-> {}", a.selector, b.selector);
                let v = Violation::measured(format!(
                    "overlapping text \"{}\" and \"{}\"",
                    a.text, b.text
                ));
                out.record(a.figure, a.figure, &loc, Outcome::Fail(vec![v]));
            }
        }
    }
}

fn line_boxes(item: &MeasuredText) -> Vec<[f64; 4]> {
    let lines = if item.lines.is_empty() {
        vec![[item.x, item.y, item.width, item.height]]
    } else {
        item.lines.clone()
    };
    let Some(v) = item.visible else { return lines };
    lines
        .into_iter()
        .filter_map(|[x, y, w, h]| {
            let x1 = x.max(v.x);
            let y1 = y.max(v.y);
            let x2 = (x + w).min(v.x + v.width);
            let y2 = (y + h).min(v.y + v.height);
            (x2 > x1 && y2 > y1).then_some([x1, y1, x2 - x1, y2 - y1])
        })
        .collect()
}

fn lines_collide(a: &MeasuredText, b: &MeasuredText) -> bool {
    let (la, lb) = (line_boxes(a), line_boxes(b));
    la.iter().any(|ra| {
        lb.iter().any(|rb| {
            let dx = (ra[0] + ra[2]).min(rb[0] + rb[2]) - ra[0].max(rb[0]);
            let dy = (ra[1] + ra[3]).min(rb[1] + rb[3]) - ra[1].max(rb[1]);
            dx > 2.0 && dy > 0.4 * ra[3].min(rb[3])
        })
    })
}
