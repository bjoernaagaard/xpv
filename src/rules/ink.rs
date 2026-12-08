//! Data-ink and chartjunk rules (9 findings): templates, frames, grids, patterns, lines, color reuse.

use std::collections::{BTreeMap, BTreeSet};

use crate::color::{contrast_ratio, oklch, parse_css_color};
use crate::ir::{AxisDim, Contrast, MarkKind, Px};
use crate::primitives::{
    ChartContext, EvalChain, HasAnyMarks, HasLongLine, HasMark, Outcome, PredExt as _, Violation,
    distinct_panels, max_line_width,
};
use crate::report::ChartFacts;

pub(crate) fn default_template(ctx: &ChartContext<'_>) -> Outcome {
    let violation = ctx
        .facts
        .background
        .as_deref()
        .and_then(parse_css_color)
        .filter(|&bg| {
            let (l, c, _) = oklch(bg);
            l < 0.97 && l > 0.3 && c < 0.1
        })
        .map(|_| {
            Violation::measured(format!(
                "tinted plot background {}",
                ctx.facts.background.as_deref().unwrap_or_default()
            ))
        });
    Outcome::from_opt(violation)
}

pub(crate) fn boxed_frame(ctx: &ChartContext<'_>) -> Outcome {
    EvalChain::on(ctx.facts)
        .require(&|f: &&ChartFacts| !f.panels.is_empty() || f.frame)
        .deny(&|f: &&ChartFacts| f.frame, |_| {
            "plot drawn inside a full frame".to_string()
        })
}

pub(crate) fn heavy_grid(ctx: &ChartContext<'_>) -> Outcome {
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
        .or_else(|| parse_css_color("#ffffff"));
    let dark_grid = ctx.facts.axes.iter().filter(|a| a.grid).find_map(|a| {
        let c = parse_css_color(a.grid_color.as_deref()?)?;
        let bg = plot_bg?;
        (Contrast(contrast_ratio(c, bg)) > Contrast(2.5))
            .then(|| a.grid_color.clone().unwrap_or_default())
    });
    if (x_grid && y_grid) || dark_grid.is_some() {
        let what = dark_grid.map_or_else(
            || "grid lines in both directions".to_string(),
            |c| format!("dark grid lines ({c})"),
        );
        Outcome::Fail(vec![Violation::measured(what)])
    } else {
        Outcome::Pass
    }
}

pub(crate) fn redundant_color(ctx: &ChartContext<'_>) -> Outcome {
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
            return Outcome::Fail(vec![Violation::measured(format!(
                "{} bars in {} colours",
                fills.len(),
                distinct.len()
            ))]);
        }
    }
    Outcome::Pass
}

pub(crate) fn pattern_fill(ctx: &ChartContext<'_>) -> Outcome {
    EvalChain::on(ctx.facts)
        .require(&(|f: &&ChartFacts| !f.bars.is_empty() || f.pattern).or(HasMark(MarkKind::Area)))
        .deny(&|f: &&ChartFacts| f.pattern, |_| {
            "hatched or patterned fills".to_string()
        })
}

pub(crate) fn decorative_gauge(ctx: &ChartContext<'_>) -> Outcome {
    EvalChain::on(ctx.facts)
        .require(&HasAnyMarks.or(|f: &&ChartFacts| f.gauge))
        .deny(&|f: &&ChartFacts| f.gauge, |_| {
            "gauge indicator".to_string()
        })
}

pub(crate) fn heavy_box_plot(ctx: &ChartContext<'_>) -> Outcome {
    let has_box = HasMark(MarkKind::Box);
    let has_whisker = HasMark(MarkKind::Rule).and(HasMark(MarkKind::Point));
    EvalChain::on(ctx.facts)
        .require(&has_box.or(has_whisker))
        .deny(&HasMark(MarkKind::Box), |f| {
            format!("{} filled boxes", f.mark_count(&MarkKind::Box))
        })
}

pub(crate) fn thick_line(ctx: &ChartContext<'_>) -> Outcome {
    EvalChain::on(ctx.facts)
        .require(&HasLongLine(3))
        .deny(&|f: &&ChartFacts| max_line_width(f, 3) > Px(4.0), |f| {
            format!("{:.1}px data line", max_line_width(f, 3).value())
        })
}

pub(crate) fn inconsistent_compound_colors(ctx: &ChartContext<'_>) -> Outcome {
    if distinct_panels(ctx.facts).len() < 2 {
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
