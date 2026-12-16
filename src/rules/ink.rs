//! Data-ink and chartjunk rules (9 findings): templates, frames, grids, patterns, lines, color reuse.

use std::collections::{BTreeMap, BTreeSet};

use super::measurements::ChartContext;
use super::outcome::{Outcome, Violation};
use crate::color::{
    SrgbColor, blend_over, contrast_ratio, oklch, parse_css_color, parse_css_color_alpha,
};
use crate::ir::{AxisDim, Contrast, MarkKind};

pub(super) fn default_template(ctx: &ChartContext<'_>) -> Outcome {
    let Some((background, color)) = ctx
        .facts
        .background
        .as_deref()
        .and_then(|bg| parse_css_color(bg).map(|color| (bg, color)))
    else {
        return Outcome::NotApplicable;
    };
    let (l, c, _) = oklch(color);
    if l < 0.97 && l > 0.3 && c < 0.1 {
        Outcome::fail(format!("tinted plot background {background}"))
    } else {
        Outcome::Pass
    }
}

pub(super) fn boxed_frame(ctx: &ChartContext<'_>) -> Outcome {
    if ctx.facts.frame {
        Outcome::fail("plot drawn inside a full frame")
    } else if ctx.facts.panels.is_empty() {
        Outcome::NotApplicable
    } else {
        Outcome::Pass
    }
}

pub(super) fn heavy_grid(ctx: &ChartContext<'_>) -> Outcome {
    let x_grid = ctx.facts.axes.iter().any(|a| a.dim == AxisDim::X && a.grid);
    let y_grid = ctx.facts.axes.iter().any(|a| a.dim == AxisDim::Y && a.grid);
    if !x_grid && !y_grid {
        return Outcome::NotApplicable;
    }
    let plot_bg = ctx
        .facts
        .background
        .as_deref()
        .and_then(parse_css_color)
        .or_else(|| {
            ctx.dom
                .texts
                .iter()
                .find(|t| t.figure == Some(ctx.index))
                .and_then(|t| parse_css_color(&t.background))
        })
        .unwrap_or(SrgbColor::WHITE);
    let high_contrast_grid = ctx.facts.axes.iter().filter(|a| a.grid).find_map(|a| {
        let color = a.grid_color.as_deref()?;
        let (fg, alpha) = parse_css_color_alpha(color)?;
        let effective = blend_over(fg, alpha, plot_bg);
        let ratio = contrast_ratio(effective, plot_bg);
        (Contrast(ratio) > Contrast(2.5)).then_some((color, ratio))
    });
    if (x_grid && y_grid) || high_contrast_grid.is_some() {
        let what = high_contrast_grid.map_or_else(
            || "grid lines in both directions".to_string(),
            |(c, ratio)| format!("high-contrast grid lines ({c}, {ratio:.1}:1 against canvas)"),
        );
        Outcome::fail(what)
    } else {
        Outcome::Pass
    }
}

pub(super) fn redundant_color(ctx: &ChartContext<'_>) -> Outcome {
    if ctx.facts.legend.is_some() {
        return Outcome::NotApplicable;
    }
    let mut by_panel: BTreeMap<usize, Vec<&str>> = BTreeMap::new();
    for bar in &ctx.facts.bars {
        if let Some(fill) = bar.fill.as_deref() {
            by_panel
                .entry(bar.panel.unwrap_or(0))
                .or_default()
                .push(fill);
        }
    }
    if !by_panel.values().any(|fills| fills.len() >= 3) {
        return Outcome::NotApplicable;
    }
    for fills in by_panel.values() {
        let distinct: BTreeSet<&str> = fills.iter().copied().collect();
        if fills.len() >= 3 && distinct.len() == fills.len() {
            return Outcome::fail(format!(
                "{} bars in {} colours",
                fills.len(),
                distinct.len()
            ));
        }
    }
    Outcome::Pass
}

pub(super) fn pattern_fill(ctx: &ChartContext<'_>) -> Outcome {
    let facts = ctx.facts;
    if facts.pattern {
        Outcome::fail("hatched or patterned fills")
    } else if facts.bars.is_empty() && facts.mark_count(&MarkKind::Area) == 0 {
        Outcome::NotApplicable
    } else {
        Outcome::Pass
    }
}

pub(super) fn decorative_gauge(ctx: &ChartContext<'_>) -> Outcome {
    if ctx.facts.gauge {
        Outcome::fail("gauge indicator")
    } else if ctx.facts.marks.is_empty() {
        Outcome::NotApplicable
    } else {
        Outcome::Pass
    }
}

pub(super) fn heavy_box_plot(ctx: &ChartContext<'_>) -> Outcome {
    let facts = ctx.facts;
    let boxes = facts.mark_count(&MarkKind::Box);
    if boxes > 0 {
        Outcome::fail(format!("{boxes} filled boxes"))
    } else if facts.mark_count(&MarkKind::Rule) > 0 && facts.mark_count(&MarkKind::Point) > 0 {
        Outcome::Pass
    } else {
        Outcome::NotApplicable
    }
}

pub(super) fn thick_line(ctx: &ChartContext<'_>) -> Outcome {
    let Some(width) = ctx
        .facts
        .lines
        .iter()
        .filter(|line| line.points >= 3)
        .map(|line| line.width.value())
        .reduce(f64::max)
    else {
        return Outcome::NotApplicable;
    };
    if width > 4.0 {
        Outcome::fail(format!("{width:.1}px data line"))
    } else {
        Outcome::Pass
    }
}

pub(super) fn inconsistent_compound_colors(ctx: &ChartContext<'_>) -> Outcome {
    if ctx.distinct_panels.len() < 2 {
        return Outcome::NotApplicable;
    }
    let mut colours: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    let mut panels: BTreeSet<usize> = BTreeSet::new();
    for bar in &ctx.facts.bars {
        if let (Some(label), Some(fill)) = (bar.label.as_deref(), bar.fill.as_deref()) {
            colours.entry(label).or_default().insert(fill);
            panels.insert(bar.panel.unwrap_or(0));
        }
    }
    if panels.len() < 2 {
        return Outcome::NotApplicable;
    }
    let violation = colours
        .iter()
        .find(|(_, f)| f.len() > 1)
        .map(|(label, fills)| {
            Violation::measured(format!(
                "\"{label}\" drawn in {} colours across panels",
                fills.len()
            ))
        });
    Outcome::from_opt(violation)
}

#[cfg(test)]
mod tests {
    use crate::rules::tests::{Verdict, chart};
    use serde_json::json;

    #[test]
    fn heavy_grid_polarity_boundaries() {
        for (case, bg, grid_color, expected) in [
            (
                "light canvas subtle grid",
                "#ffffff",
                "#e5e7eb",
                Verdict::Pass,
            ),
            (
                "light canvas heavy dark grid",
                "#ffffff",
                "#333333",
                Verdict::Fail,
            ),
            (
                "dark canvas subtle grid",
                "#171717",
                "#2e2e2e",
                Verdict::Pass,
            ),
            (
                "dark canvas subtle alpha grid",
                "#171717",
                "rgba(255, 255, 255, 0.12)",
                Verdict::Pass,
            ),
            (
                "dark canvas bright high-contrast grid",
                "#171717",
                "rgb(219, 222, 228)",
                Verdict::Fail,
            ),
        ] {
            let facts = json!({
                "background": bg,
                "axes": [{"dim": "y", "grid": true, "grid_color": grid_color}]
            });
            let outcome = chart(facts, super::heavy_grid);
            if let super::Outcome::Fail(ref vs) = outcome {
                assert!(
                    !vs[0].measured.contains("dark grid"),
                    "{case}: polarity-agnostic wording required: {}",
                    vs[0].measured
                );
            }
            assert_eq!(Verdict::from(outcome), expected, "{case}");
        }
    }

    #[test]
    fn default_template_boundaries() {
        for (background, expected) in [
            (None, Verdict::NotApplicable),
            (Some("#fff"), Verdict::Pass),
            (Some("#ccc"), Verdict::Fail),
        ] {
            let facts = json!({"background":background});
            assert_eq!(
                Verdict::from(chart(facts, super::default_template)),
                expected,
                "{background:?}"
            );
        }
    }
}
