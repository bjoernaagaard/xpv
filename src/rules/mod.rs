//! Exhaustive 65-finding typed rule registry and evaluator for `xpv`.
//!
//! Every [`FindingId`] generated from `catalog/present.yml` is mapped in [`rule_for`]
//! without a wildcard arm, so adding or renaming a catalog finding forces compile-time
//! parity across the rule engine.

mod distributions;
mod encoding;
mod ink;
mod integrity;
mod layout;
mod table;

use std::collections::BTreeSet;

use crate::catalog::{BookCatalog, Tier};
use crate::facts::{AstFacts, AstLang, AstSignal, AstSignalKind, DomView, FactView};
use crate::ir::{FigureKind, FindingId, RuleSource};
use crate::primitives::{
    AppliedTracker, ChartContext, ChromaticEntry, Outcome, OutcomeSink, PageCollector, RuleMeta,
    TableContext, Violation, extract_categorical_palette,
};
use crate::report::{DomMetrics, MeasuredTable, VisualDefect, dedup_defects, sort_defects};

/// Typed evaluation strategy bound to one canonical [`FindingId`].
#[derive(Clone, Copy)]
pub(crate) enum RuleEval {
    Chart(fn(&ChartContext<'_>) -> Outcome),
    FigureTable(fn(&TableContext<'_>) -> Outcome),
    DomTable(fn(&MeasuredTable) -> Outcome),
    Palette(fn(&[ChromaticEntry<'_>]) -> Outcome),
    Page(fn(&DomView<'_>, &mut PageCollector<'_>)),
}

impl std::fmt::Debug for RuleEval {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Chart(_) => f.write_str("RuleEval::Chart"),
            Self::FigureTable(_) => f.write_str("RuleEval::FigureTable"),
            Self::DomTable(_) => f.write_str("RuleEval::DomTable"),
            Self::Palette(_) => f.write_str("RuleEval::Palette"),
            Self::Page(_) => f.write_str("RuleEval::Page"),
        }
    }
}

/// Complete typed specification for one of `xpv`'s 65 canonical findings.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RuleSpec {
    pub(crate) meta: RuleMeta,
    pub(crate) eval: RuleEval,
}

const fn chart_rule(
    id: FindingId,
    tier: Tier,
    fix: &'static str,
    f: fn(&ChartContext<'_>) -> Outcome,
) -> RuleSpec {
    RuleSpec {
        meta: RuleMeta {
            id,
            tier,
            source: RuleSource::Figure,
            fix,
        },
        eval: RuleEval::Chart(f),
    }
}

const fn fig_table_rule(
    id: FindingId,
    tier: Tier,
    fix: &'static str,
    f: fn(&TableContext<'_>) -> Outcome,
) -> RuleSpec {
    RuleSpec {
        meta: RuleMeta {
            id,
            tier,
            source: RuleSource::Figure,
            fix,
        },
        eval: RuleEval::FigureTable(f),
    }
}

const fn dom_table_rule(
    id: FindingId,
    tier: Tier,
    fix: &'static str,
    f: fn(&MeasuredTable) -> Outcome,
) -> RuleSpec {
    RuleSpec {
        meta: RuleMeta {
            id,
            tier,
            source: RuleSource::Dom,
            fix,
        },
        eval: RuleEval::DomTable(f),
    }
}

const fn palette_rule(
    id: FindingId,
    tier: Tier,
    fix: &'static str,
    f: fn(&[ChromaticEntry<'_>]) -> Outcome,
) -> RuleSpec {
    RuleSpec {
        meta: RuleMeta {
            id,
            tier,
            source: RuleSource::Dom,
            fix,
        },
        eval: RuleEval::Palette(f),
    }
}

const fn page_rule(
    id: FindingId,
    tier: Tier,
    fix: &'static str,
    f: fn(&DomView<'_>, &mut PageCollector<'_>),
) -> RuleSpec {
    RuleSpec {
        meta: RuleMeta {
            id,
            tier,
            source: RuleSource::Dom,
            fix,
        },
        eval: RuleEval::Page(f),
    }
}

/// Exhaustive compile-time registry mapping every [`FindingId`] to its typed [`RuleSpec`].
pub(crate) const fn rule_for(id: FindingId) -> RuleSpec {
    match id {
        FindingId::NonZeroBaseline => spec_non_zero_baseline(),
        FindingId::DualAxis => spec_dual_axis(),
        FindingId::ExtraDimensions => spec_extra_dimensions(),
        FindingId::DistortedSize => spec_distorted_size(),
        FindingId::UndeflatedMoney => spec_undeflated_money(),
        FindingId::MissingContext => spec_missing_context(),
        FindingId::LogScaleBars => spec_log_scale_bars(),
        FindingId::NonEqualAreaChoropleth => spec_non_equal_area_choropleth(),
        FindingId::UnlabeledErrorBars => spec_unlabeled_error_bars(),
        FindingId::DynamitePlot => spec_dynamite_plot(),
        FindingId::StackedOrOverlappingHistogram => spec_stacked_histogram(),
        FindingId::KdeBoundaryLeak => spec_kde_boundary_leak(),
        FindingId::SparseViolin => spec_sparse_violin(),
        FindingId::OverplottedScatter => spec_overplotted_scatter(),
        FindingId::DefaultTemplate => spec_default_template(),
        FindingId::BoxedFrame => spec_boxed_frame(),
        FindingId::HeavyGrid => spec_heavy_grid(),
        FindingId::RedundantColor => spec_redundant_color(),
        FindingId::PatternFill => spec_pattern_fill(),
        FindingId::DecorativeGauge => spec_decorative_gauge(),
        FindingId::HeavyBoxPlot => spec_heavy_box_plot(),
        FindingId::ThickLine => spec_thick_line(),
        FindingId::PieChart => spec_pie_chart(),
        FindingId::SmallDataChart => spec_small_data_chart(),
        FindingId::AnimationInsteadOfMultiples => spec_animation(),
        FindingId::FreeFacetScales => spec_free_facet_scales(),
        FindingId::RainbowColorscale => spec_rainbow_colorscale(),
        FindingId::CvdCollision => spec_cvd_collision(),
        FindingId::TooManyColors => spec_too_many_colors(),
        FindingId::OversaturatedFill => spec_oversaturated_fill(),
        FindingId::SmoothedData => spec_smoothed_data(),
        FindingId::ExcessTicks => spec_excess_ticks(),
        FindingId::AlphabeticalOrder => spec_alphabetical_order(),
        FindingId::ZeroMissingAmbiguity => spec_zero_missing_ambiguity(),
        FindingId::LegendInsteadOfLabels => spec_legend_instead_of_labels(),
        FindingId::LegendOrderMismatch => spec_legend_order_mismatch(),
        FindingId::LabelCollision => spec_label_collision(),
        FindingId::ClippedText => spec_clipped_text(),
        FindingId::LowContrast => spec_low_contrast(),
        FindingId::WastedWhitespace => spec_wasted_whitespace(),
        FindingId::DataOnAxisLine => spec_data_on_axis_line(),
        FindingId::ColumnNameLabel => spec_column_name_label(),
        FindingId::RotatedTicks => spec_rotated_ticks(),
        FindingId::AllCapsText => spec_all_caps_text(),
        FindingId::TinyAxisLabels => spec_tiny_axis_labels(),
        FindingId::InconsistentCompoundColors => spec_inconsistent_compound_colors(),
        FindingId::VerticalAspectRatio => spec_vertical_aspect_ratio(),
        FindingId::PoorBanking => spec_poor_banking(),
        FindingId::TableVerticalRules => spec_table_vertical_rules(),
        FindingId::TableZebraStriping => spec_table_zebra_striping(),
        FindingId::TableAlphabeticalOrder => spec_table_alphabetical_order(),
        FindingId::TableUngroupedRows => spec_table_ungrouped_rows(),
        FindingId::TableUnformattedNumbers => spec_table_unformatted_numbers(),
        FindingId::TableNumberAlignment => spec_table_number_alignment(),
        FindingId::TableRawHeader => spec_table_raw_header(),
        FindingId::TableMissingZeroAmbiguity => spec_table_missing_zero_ambiguity(),
        FindingId::TableMissingTitle => spec_table_missing_title(),
        FindingId::TableMissingSource => spec_table_missing_source(),
        FindingId::TableFlattenedHeadingHierarchy => spec_table_flattened_heading(),
        FindingId::TableTotalNotSetApart => spec_table_total_not_set_apart(),
        FindingId::TableCrampedCells => spec_table_cramped_cells(),
        FindingId::LegendInsidePlot => spec_legend_inside_plot(),
        FindingId::MissingLabels => spec_missing_labels(),
        FindingId::MissingTitle => spec_missing_title(),
        FindingId::MissingSource => spec_missing_source(),
    }
}

const fn spec_non_zero_baseline() -> RuleSpec {
    chart_rule(
        FindingId::NonZeroBaseline,
        Tier::Wrong,
        "Start the bar axis at zero, or show the values as dots.",
        integrity::non_zero_baseline,
    )
}
const fn spec_dual_axis() -> RuleSpec {
    chart_rule(
        FindingId::DualAxis,
        Tier::Wrong,
        "Split the two measures into aligned panels with their own axes.",
        integrity::dual_axis,
    )
}
const fn spec_extra_dimensions() -> RuleSpec {
    chart_rule(
        FindingId::ExtraDimensions,
        Tier::Bad,
        "Draw the data in two dimensions; drop perspective and depth.",
        integrity::extra_dimensions,
    )
}
const fn spec_distorted_size() -> RuleSpec {
    chart_rule(
        FindingId::DistortedSize,
        Tier::Wrong,
        "Scale marker area, not diameter, with the value (sizemode area or sqrt scale).",
        integrity::distorted_size,
    )
}
const fn spec_undeflated_money() -> RuleSpec {
    chart_rule(
        FindingId::UndeflatedMoney,
        Tier::Wrong,
        "Deflate money to constant prices and say so in the axis title (for example \"2025 euros\").",
        integrity::undeflated_money,
    )
}
const fn spec_missing_context() -> RuleSpec {
    chart_rule(
        FindingId::MissingContext,
        Tier::Wrong,
        "Show the years before and after, so the change has a baseline.",
        integrity::missing_context,
    )
}
const fn spec_log_scale_bars() -> RuleSpec {
    chart_rule(
        FindingId::LogScaleBars,
        Tier::Bad,
        "Draw bars on a linear axis from zero, or switch to dots on the log scale.",
        integrity::log_scale_bars,
    )
}
const fn spec_non_equal_area_choropleth() -> RuleSpec {
    chart_rule(
        FindingId::NonEqualAreaChoropleth,
        Tier::Wrong,
        "Use an equal-area projection (Equal Earth, Albers) for shaded regions.",
        integrity::non_equal_area_choropleth,
    )
}
const fn spec_unlabeled_error_bars() -> RuleSpec {
    chart_rule(
        FindingId::UnlabeledErrorBars,
        Tier::Bad,
        "State what the bars show (95% confidence interval, standard error, standard deviation).",
        distributions::unlabeled_error_bars,
    )
}
const fn spec_dynamite_plot() -> RuleSpec {
    chart_rule(
        FindingId::DynamitePlot,
        Tier::Bad,
        "Show the estimate as a dot with its interval, or show the observations.",
        distributions::dynamite_plot,
    )
}
const fn spec_stacked_histogram() -> RuleSpec {
    chart_rule(
        FindingId::StackedOrOverlappingHistogram,
        Tier::Bad,
        "Compare distributions with density lines, small multiples, or mirrored histograms.",
        distributions::stacked_or_overlapping_histogram,
    )
}
const fn spec_kde_boundary_leak() -> RuleSpec {
    chart_rule(
        FindingId::KdeBoundaryLeak,
        Tier::Wrong,
        "Bound the density at the physical limit (reflect or truncate at zero).",
        distributions::kde_boundary_leak,
    )
}
const fn spec_sparse_violin() -> RuleSpec {
    chart_rule(
        FindingId::SparseViolin,
        Tier::Bad,
        "Show the points (strip or beeswarm) when a group has fewer than 15 observations.",
        distributions::sparse_violin,
    )
}
const fn spec_overplotted_scatter() -> RuleSpec {
    chart_rule(
        FindingId::OverplottedScatter,
        Tier::Bad,
        "Use transparency, smaller points, binning, or a 2D density for dense scatter plots.",
        distributions::overplotted_scatter,
    )
}
const fn spec_default_template() -> RuleSpec {
    chart_rule(
        FindingId::DefaultTemplate,
        Tier::Ugly,
        "Use a white plot background and drop the software's default styling.",
        ink::default_template,
    )
}
const fn spec_boxed_frame() -> RuleSpec {
    chart_rule(
        FindingId::BoxedFrame,
        Tier::Ugly,
        "Remove the box around the plot; keep only the axis lines that carry scales.",
        ink::boxed_frame,
    )
}
const fn spec_heavy_grid() -> RuleSpec {
    chart_rule(
        FindingId::HeavyGrid,
        Tier::Ugly,
        "Keep only faint grid lines in the direction the reader compares.",
        ink::heavy_grid,
    )
}
const fn spec_redundant_color() -> RuleSpec {
    chart_rule(
        FindingId::RedundantColor,
        Tier::Ugly,
        "Use one colour for all bars; the axis already names each category.",
        ink::redundant_color,
    )
}
const fn spec_pattern_fill() -> RuleSpec {
    chart_rule(
        FindingId::PatternFill,
        Tier::Ugly,
        "Use flat fills told apart by colour or direct labels, not hatching.",
        ink::pattern_fill,
    )
}
const fn spec_decorative_gauge() -> RuleSpec {
    chart_rule(
        FindingId::DecorativeGauge,
        Tier::Ugly,
        "Show the number with a reference value or a bullet bar instead of a gauge.",
        ink::decorative_gauge,
    )
}
const fn spec_heavy_box_plot() -> RuleSpec {
    chart_rule(
        FindingId::HeavyBoxPlot,
        Tier::Ugly,
        "Draw a quartile plot: whisker lines with a gap or dot for the middle half.",
        ink::heavy_box_plot,
    )
}
const fn spec_thick_line() -> RuleSpec {
    chart_rule(
        FindingId::ThickLine,
        Tier::Ugly,
        "Thin the data lines to 1.5-2.5px.",
        ink::thick_line,
    )
}
const fn spec_inconsistent_compound_colors() -> RuleSpec {
    chart_rule(
        FindingId::InconsistentCompoundColors,
        Tier::Bad,
        "Keep each category's colour identical across all panels.",
        ink::inconsistent_compound_colors,
    )
}
const fn spec_pie_chart() -> RuleSpec {
    chart_rule(
        FindingId::PieChart,
        Tier::Bad,
        "Show the shares as sorted bars or a table.",
        encoding::pie_chart,
    )
}
const fn spec_small_data_chart() -> RuleSpec {
    chart_rule(
        FindingId::SmallDataChart,
        Tier::Ugly,
        "Write four or fewer numbers as text or a small table.",
        encoding::small_data_chart,
    )
}
const fn spec_animation() -> RuleSpec {
    chart_rule(
        FindingId::AnimationInsteadOfMultiples,
        Tier::Bad,
        "Show the frames side by side as small multiples on shared scales.",
        encoding::animation_instead_of_multiples,
    )
}
const fn spec_free_facet_scales() -> RuleSpec {
    chart_rule(
        FindingId::FreeFacetScales,
        Tier::Bad,
        "Share the value scale across panels so equal heights mean equal values.",
        encoding::free_facet_scales,
    )
}
const fn spec_rainbow_colorscale() -> RuleSpec {
    chart_rule(
        FindingId::RainbowColorscale,
        Tier::Bad,
        "Use a perceptually ordered scale such as viridis or a single-hue ramp.",
        encoding::rainbow_colorscale,
    )
}
const fn spec_cvd_collision() -> RuleSpec {
    palette_rule(
        FindingId::CvdCollision,
        Tier::Bad,
        "Use a CVD-safe palette (Okabe-Ito or viridis) and pair color with labels or line styles.",
        encoding::cvd_collision,
    )
}
const fn spec_too_many_colors() -> RuleSpec {
    palette_rule(
        FindingId::TooManyColors,
        Tier::Bad,
        "Limit categorical color encodings to 6–8 distinct hues and group minor series.",
        encoding::too_many_colors,
    )
}
const fn spec_oversaturated_fill() -> RuleSpec {
    palette_rule(
        FindingId::OversaturatedFill,
        Tier::Ugly,
        "Desaturate large filled areas to lower visual vibration.",
        encoding::oversaturated_fill,
    )
}
const fn spec_smoothed_data() -> RuleSpec {
    chart_rule(
        FindingId::SmoothedData,
        Tier::Bad,
        "Connect observations with straight segments and show the points.",
        encoding::smoothed_data,
    )
}
const fn spec_excess_ticks() -> RuleSpec {
    chart_rule(
        FindingId::ExcessTicks,
        Tier::Ugly,
        "Label fewer ticks (5-10 per axis) at round values.",
        encoding::excess_ticks,
    )
}
const fn spec_alphabetical_order() -> RuleSpec {
    chart_rule(
        FindingId::AlphabeticalOrder,
        Tier::Bad,
        "Sort the bars by value unless the categories have a natural order.",
        encoding::alphabetical_order,
    )
}
const fn spec_zero_missing_ambiguity() -> RuleSpec {
    chart_rule(
        FindingId::ZeroMissingAmbiguity,
        Tier::Wrong,
        "Mark missing values explicitly (n/a) so they differ from a zero bar.",
        encoding::zero_missing_ambiguity,
    )
}
const fn spec_legend_instead_of_labels() -> RuleSpec {
    chart_rule(
        FindingId::LegendInsteadOfLabels,
        Tier::Bad,
        "Label each line at its end instead of using a legend.",
        layout::legend_instead_of_labels,
    )
}
const fn spec_legend_order_mismatch() -> RuleSpec {
    chart_rule(
        FindingId::LegendOrderMismatch,
        Tier::Bad,
        "Order legend entries like the lines' end values, top to bottom.",
        layout::legend_order_mismatch,
    )
}
const fn spec_legend_inside_plot() -> RuleSpec {
    chart_rule(
        FindingId::LegendInsidePlot,
        Tier::Bad,
        "Move the legend outside the data region or label the data directly.",
        layout::legend_inside_plot,
    )
}
const fn spec_label_collision() -> RuleSpec {
    page_rule(
        FindingId::LabelCollision,
        Tier::Bad,
        "Reposition, stagger, or shorten labels so bounding boxes do not collide.",
        layout::label_collision,
    )
}
const fn spec_clipped_text() -> RuleSpec {
    page_rule(
        FindingId::ClippedText,
        Tier::Bad,
        "Increase container padding or shorten label so it fits inside its box.",
        layout::clipped_text,
    )
}
const fn spec_low_contrast() -> RuleSpec {
    page_rule(
        FindingId::LowContrast,
        Tier::Bad,
        "Darken or lighten text color to reach at least 4.5:1 contrast.",
        layout::low_contrast,
    )
}
const fn spec_wasted_whitespace() -> RuleSpec {
    page_rule(
        FindingId::WastedWhitespace,
        Tier::Ugly,
        "Tighten outer margins or resize figure container to fill the viewport cleanly.",
        layout::wasted_whitespace,
    )
}
const fn spec_data_on_axis_line() -> RuleSpec {
    chart_rule(
        FindingId::DataOnAxisLine,
        Tier::Bad,
        "Pad the axis ranges so points do not sit on the axis lines.",
        layout::data_on_axis_line,
    )
}
const fn spec_column_name_label() -> RuleSpec {
    chart_rule(
        FindingId::ColumnNameLabel,
        Tier::Ugly,
        "Spell out axis titles in words with units.",
        layout::column_name_label,
    )
}
const fn spec_rotated_ticks() -> RuleSpec {
    page_rule(
        FindingId::RotatedTicks,
        Tier::Bad,
        "Switch to horizontal bars or abbreviate labels so text reads horizontally.",
        layout::rotated_ticks,
    )
}
const fn spec_all_caps_text() -> RuleSpec {
    page_rule(
        FindingId::AllCapsText,
        Tier::Ugly,
        "Use sentence case instead of all-caps for faster reading.",
        layout::all_caps_text,
    )
}
const fn spec_tiny_axis_labels() -> RuleSpec {
    page_rule(
        FindingId::TinyAxisLabels,
        Tier::Bad,
        "Raise label font size to at least 11px for legibility.",
        layout::tiny_axis_labels,
    )
}
const fn spec_vertical_aspect_ratio() -> RuleSpec {
    chart_rule(
        FindingId::VerticalAspectRatio,
        Tier::Bad,
        "Make the plot wider than tall (about 1.5:1) unless the data need height.",
        layout::vertical_aspect_ratio,
    )
}
const fn spec_poor_banking() -> RuleSpec {
    chart_rule(
        FindingId::PoorBanking,
        Tier::Bad,
        "Choose an aspect ratio that banks line segments towards 45 degrees.",
        layout::poor_banking,
    )
}
const fn spec_missing_labels() -> RuleSpec {
    chart_rule(
        FindingId::MissingLabels,
        Tier::Bad,
        "Title every axis with the quantity and its unit.",
        layout::missing_labels,
    )
}
const fn spec_missing_title() -> RuleSpec {
    chart_rule(
        FindingId::MissingTitle,
        Tier::Bad,
        "Add a title that states what the chart shows.",
        layout::missing_title,
    )
}
const fn spec_missing_source() -> RuleSpec {
    chart_rule(
        FindingId::MissingSource,
        Tier::Bad,
        "Add a source note under the chart.",
        layout::missing_source,
    )
}
const fn spec_table_vertical_rules() -> RuleSpec {
    dom_table_rule(
        FindingId::TableVerticalRules,
        Tier::Ugly,
        "Remove vertical table gridlines and separate columns with whitespace.",
        table::table_vertical_rules,
    )
}
const fn spec_table_zebra_striping() -> RuleSpec {
    dom_table_rule(
        FindingId::TableZebraStriping,
        Tier::Ugly,
        "Drop zebra striping and use whitespace or subtle horizontal row dividers.",
        table::table_zebra_striping,
    )
}
const fn spec_table_number_alignment() -> RuleSpec {
    dom_table_rule(
        FindingId::TableNumberAlignment,
        Tier::Bad,
        "Right-align numeric columns with tabular-nums so decimal places line up.",
        table::table_number_alignment,
    )
}
const fn spec_table_cramped_cells() -> RuleSpec {
    dom_table_rule(
        FindingId::TableCrampedCells,
        Tier::Ugly,
        "Add at least 6px vertical and 8px horizontal cell padding.",
        table::table_cramped_cells,
    )
}
const fn spec_table_raw_header() -> RuleSpec {
    dom_table_rule(
        FindingId::TableRawHeader,
        Tier::Ugly,
        "Replace snake_case column names with human-readable labels and units.",
        table::table_raw_header,
    )
}
const fn spec_table_missing_title() -> RuleSpec {
    fig_table_rule(
        FindingId::TableMissingTitle,
        Tier::Bad,
        "Give the table a title (caption) stating what, where, and when.",
        table::table_missing_title,
    )
}
const fn spec_table_missing_source() -> RuleSpec {
    fig_table_rule(
        FindingId::TableMissingSource,
        Tier::Bad,
        "Add a source note under the table.",
        table::table_missing_source,
    )
}
const fn spec_table_alphabetical_order() -> RuleSpec {
    fig_table_rule(
        FindingId::TableAlphabeticalOrder,
        Tier::Bad,
        "Order rows by a meaningful value or grouping, not alphabetically.",
        table::table_alphabetical_order,
    )
}
const fn spec_table_ungrouped_rows() -> RuleSpec {
    fig_table_rule(
        FindingId::TableUngroupedRows,
        Tier::Ugly,
        "Group long tables into topical blocks with group headings.",
        table::table_ungrouped_rows,
    )
}
const fn spec_table_unformatted_numbers() -> RuleSpec {
    fig_table_rule(
        FindingId::TableUnformattedNumbers,
        Tier::Bad,
        "Round each numeric column to one consistent number of decimals.",
        table::table_unformatted_numbers,
    )
}
const fn spec_table_missing_zero_ambiguity() -> RuleSpec {
    fig_table_rule(
        FindingId::TableMissingZeroAmbiguity,
        Tier::Wrong,
        "Write n/a (or a dash with a note) for missing values; keep 0 for zero.",
        table::table_missing_zero_ambiguity,
    )
}
const fn spec_table_flattened_heading() -> RuleSpec {
    fig_table_rule(
        FindingId::TableFlattenedHeadingHierarchy,
        Tier::Bad,
        "Group related columns under a spanner heading instead of repeating a prefix.",
        table::table_flattened_heading_hierarchy,
    )
}
const fn spec_table_total_not_set_apart() -> RuleSpec {
    fig_table_rule(
        FindingId::TableTotalNotSetApart,
        Tier::Bad,
        "Set the total row apart with a rule above it or bold type.",
        table::table_total_not_set_apart,
    )
}

struct EvalState<'a> {
    catalog: &'a BookCatalog,
    defects: Vec<VisualDefect>,
    applied: AppliedTracker,
}

impl EvalState<'_> {
    fn record(
        &mut self,
        meta: RuleMeta,
        default_location: &str,
        default_figure: Option<usize>,
        outcome: Outcome,
    ) {
        OutcomeSink {
            catalog: self.catalog,
            default_location,
            default_figure,
            defects: &mut self.defects,
            applied: &mut self.applied,
        }
        .record(meta, outcome);
    }
}

/// Evaluates all 65 registered typed rules over lowered `DomMetrics`, populating each
/// figure's `applied_rules` and returning `(defects, page_applied_rules)`.
pub(crate) fn evaluate_dom(
    metrics: &mut DomMetrics,
    catalog: &BookCatalog,
) -> (Vec<VisualDefect>, Vec<FindingId>) {
    let mut state = EvalState {
        catalog,
        defects: Vec::new(),
        applied: AppliedTracker::new(metrics.figures.len()),
    };
    {
        let view = FactView::from_dom(metrics);
        let FactView::Dom(dom) = &view else {
            return (state.defects, Vec::new());
        };
        let palettes = collect_palettes(dom);
        for id in FindingId::ALL {
            dispatch_rule(rule_for(id), dom, &palettes, &mut state);
        }
    }
    for d in &state.defects {
        state.applied.record(d.figure, d.rule_id);
    }
    for (fig, rules) in metrics.figures.iter_mut().zip(state.applied.by_figure) {
        fig.applied_rules = rules.into_iter().collect();
    }
    sort_defects(&mut state.defects);
    (state.defects, state.applied.page.into_iter().collect())
}

fn collect_palettes<'a>(dom: &'a DomView<'a>) -> Vec<(Option<usize>, Vec<ChromaticEntry<'a>>)> {
    let figure_ids: BTreeSet<Option<usize>> = dom
        .metrics
        .palette_colors
        .iter()
        .map(|c| c.figure)
        .collect();
    figure_ids
        .into_iter()
        .filter_map(|fig| extract_categorical_palette(dom, fig).map(|entries| (fig, entries)))
        .collect()
}

fn dispatch_rule(
    spec: RuleSpec,
    dom: &DomView<'_>,
    palettes: &[(Option<usize>, Vec<ChromaticEntry<'_>>)],
    state: &mut EvalState<'_>,
) {
    match spec.eval {
        RuleEval::Chart(eval) => dispatch_chart(spec.meta, eval, dom, state),
        RuleEval::FigureTable(eval) => dispatch_figure_table(spec.meta, eval, dom, state),
        RuleEval::DomTable(eval) => {
            for tbl in &dom.metrics.tables {
                state.record(spec.meta, &tbl.selector, tbl.figure, eval(tbl));
            }
        }
        RuleEval::Palette(eval) => {
            for (figure, entries) in palettes {
                state.record(spec.meta, "svg", *figure, eval(entries));
            }
        }
        RuleEval::Page(eval) => {
            let mut collector = PageCollector {
                meta: spec.meta,
                catalog: state.catalog,
                defects: &mut state.defects,
                applied: &mut state.applied,
            };
            eval(dom, &mut collector);
        }
    }
}

fn dispatch_chart(
    meta: RuleMeta,
    eval: fn(&ChartContext<'_>) -> Outcome,
    dom: &DomView<'_>,
    state: &mut EvalState<'_>,
) {
    for (index, figure) in dom.metrics.figures.iter().enumerate() {
        if figure.kind == FigureKind::Table {
            continue;
        }
        let Some(facts) = &figure.facts else { continue };
        let ctx = ChartContext {
            index,
            figure,
            facts,
            texts: &dom.figure_texts[index],
            dom,
        };
        let loc = format!("{} [{}]", figure.selector, figure.backend);
        state.record(meta, &loc, Some(index), eval(&ctx));
    }
}

fn dispatch_figure_table(
    meta: RuleMeta,
    eval: fn(&TableContext<'_>) -> Outcome,
    dom: &DomView<'_>,
    state: &mut EvalState<'_>,
) {
    for (index, figure) in dom.metrics.figures.iter().enumerate() {
        if figure.kind != FigureKind::Table {
            continue;
        }
        let loc = format!("{} [{}]", figure.selector, figure.backend);
        for tbl in dom
            .metrics
            .tables
            .iter()
            .filter(|t| t.figure == Some(index))
        {
            let ctx = TableContext::new(tbl);
            state.record(meta, &loc, Some(index), eval(&ctx));
        }
    }
}

/// Evaluates lowered static AST facts through typed [`Outcome`] and [`OutcomeSink`].
/// Evaluates static AST facts, returning defects and every finding whose preconditions held.
pub(crate) fn evaluate_ast_facts(
    facts: &AstFacts,
    catalog: &BookCatalog,
) -> (Vec<VisualDefect>, BTreeSet<FindingId>) {
    let view = FactView::from_ast(facts);
    let FactView::Ast(ast) = view else {
        return (Vec::new(), BTreeSet::new());
    };
    let mut defects = Vec::new();
    let mut applied = AppliedTracker::new(0);
    let source = ast.lang.rule_source();
    let mut sink = OutcomeSink {
        catalog,
        default_location: &ast.file,
        default_figure: None,
        defects: &mut defects,
        applied: &mut applied,
    };

    for signal in &ast.signals {
        let loc = format!("{}:{}", ast.file, signal.line);
        let (meta, violation) = lower_ast_signal(signal, &loc, source);
        sink.record(meta, Outcome::from_violations(vec![violation]));
    }

    if ast.has_viz_or_table {
        let missing_outcome = if ast.has_source_note {
            Outcome::Pass
        } else {
            let (measured, fix) = match ast.lang {
                AstLang::Python => (
                    "no data source or caption annotation found",
                    "Add a short source note naming the dataset and time window.",
                ),
                AstLang::TypeScript => (
                    "no source note or figcaption found in component",
                    "Add a <figcaption> or source note naming dataset and period.",
                ),
            };
            Outcome::from_violations(vec![
                Violation::measured(measured)
                    .at(format!("{}:1", ast.file))
                    .with_fix(fix)
                    .with_source(source),
            ])
        };
        sink.record(
            RuleMeta {
                id: FindingId::MissingSource,
                tier: Tier::Ugly,
                source,
                fix: "Add a source note under the chart.",
            },
            missing_outcome,
        );
    }

    (dedup_defects(defects), applied.page)
}

fn lower_ast_signal(signal: &AstSignal, loc: &str, source: RuleSource) -> (RuleMeta, Violation) {
    let make = |id, tier, fix, measured: String| {
        (
            RuleMeta {
                id,
                tier,
                source,
                fix,
            },
            Violation::measured(measured).at(loc),
        )
    };
    match &signal.kind {
        AstSignalKind::NonZeroBaseline { measured, fix } => make(
            FindingId::NonZeroBaseline,
            Tier::Wrong,
            fix,
            measured.clone(),
        ),
        AstSignalKind::LogScaleBars { measured, fix } => make(
            FindingId::LogScaleBars,
            Tier::Wrong,
            fix,
            (*measured).to_string(),
        ),
        AstSignalKind::DualAxis { measured, fix } => {
            make(FindingId::DualAxis, Tier::Wrong, fix, measured.clone())
        }
        AstSignalKind::ExtraDimensions { measured, fix } => make(
            FindingId::ExtraDimensions,
            Tier::Wrong,
            fix,
            (*measured).to_string(),
        ),
        AstSignalKind::PieChart { measured, fix } => {
            make(FindingId::PieChart, Tier::Bad, fix, (*measured).to_string())
        }
        AstSignalKind::DynamitePlot => make(
            FindingId::DynamitePlot,
            Tier::Bad,
            "Show raw points with a point-interval or violin/strip summary instead of a dynamite plot.",
            "bar chart with error bars hides distribution shape".to_string(),
        ),
        AstSignalKind::RainbowColorscale { token, fix } => make(
            FindingId::RainbowColorscale,
            Tier::Bad,
            fix,
            format!("non-monotonic rainbow scale {token}"),
        ),
        AstSignalKind::TableVerticalRules => make(
            FindingId::TableVerticalRules,
            Tier::Ugly,
            "Remove vertical table gridlines and separate columns with horizontal padding.",
            "vertical cell border class/style in table".to_string(),
        ),
        AstSignalKind::TableZebraStriping => make(
            FindingId::TableZebraStriping,
            Tier::Ugly,
            "Drop zebra striping and use clean row spacing or subtle horizontal hairlines.",
            "zebra/alternating row striping in table".to_string(),
        ),
    }
}
