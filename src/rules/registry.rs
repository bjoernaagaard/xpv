//! Each catalog finding binds one evaluator and its default fix. Missing IDs fail compilation.

use super::measurements::{ChartContext, ChromaticEntry, TableContext};
use super::outcome::{Outcome, PageCollector, RuleMeta};
use super::{distributions, encoding, ink, integrity, layout, table};
use crate::facts::DomView;
use crate::ir::{FindingId, RuleSource};
use crate::probe_metrics::MeasuredTable;

/// Typed evaluation strategy bound to one canonical [`FindingId`].
#[derive(Debug, Clone, Copy)]
pub(super) enum RuleEval {
    Chart(fn(&ChartContext<'_>) -> Outcome),
    FigureTable(fn(&TableContext<'_>) -> Outcome),
    DomTable(fn(&MeasuredTable) -> Outcome),
    Palette(fn(&[ChromaticEntry<'_>]) -> Outcome),
    Page(fn(&DomView<'_>, &mut PageCollector<'_, '_>)),
}

/// A rendered rule's provenance follows the kind of input it evaluates.
#[derive(Debug, Clone, Copy)]
pub(super) struct RuleSpec {
    pub(super) meta: RuleMeta,
    pub(super) eval: RuleEval,
}

macro_rules! catalog_rules {
    ($($id:ident => $scope:ident($check:path), $fix:literal;)*) => {
        pub(super) const fn rule_for(id: FindingId) -> RuleSpec {
            let (eval, fix) = match id {
                $(FindingId::$id => (RuleEval::$scope($check), $fix),)*
            };
            let source = match eval {
                RuleEval::Chart(_) | RuleEval::FigureTable(_) => RuleSource::Figure,
                RuleEval::DomTable(_) | RuleEval::Palette(_) | RuleEval::Page(_) => RuleSource::Dom,
            };
            RuleSpec { meta: RuleMeta { id, source, fix }, eval }
        }
    };
}

catalog_rules! {
    MissingZeroReference => Chart(integrity::missing_zero_reference),
        "Draw a visible reference line at zero on the signed axis.";
    NonZeroBaseline => Chart(integrity::non_zero_baseline),
        "Start the bar axis at zero, or show the values as dots.";
    DualAxis => Chart(integrity::dual_axis),
        "Split the two measures into aligned panels with their own axes.";
    ExtraDimensions => Chart(integrity::extra_dimensions),
        "Draw the data in two dimensions; drop perspective and depth.";
    DistortedSize => Chart(integrity::distorted_size),
        "Scale marker area, not diameter, with the value (sizemode area or sqrt scale).";
    UndeflatedMoney => Chart(integrity::undeflated_money),
        "Deflate money to constant prices and say so in the axis title (for example \"2025 euros\").";
    MissingContext => Chart(integrity::missing_context),
        "Show the years before and after, so the change has a baseline.";
    LogScaleBars => Chart(integrity::log_scale_bars),
        "Draw bars on a linear axis from zero, or switch to dots on the log scale.";
    NonEqualAreaChoropleth => Chart(integrity::non_equal_area_choropleth),
        "Use an equal-area projection (Equal Earth, Albers) for shaded regions.";
    CrossingQuantileBands => Chart(distributions::crossing_quantile_bands),
        "Order quantiles at each input and keep inner prediction intervals inside outer intervals.";
    UnlabeledErrorBars => Chart(distributions::unlabeled_error_bars),
        "State what the error bars or ribbons show (95% confidence interval, standard error, standard deviation).";
    DynamitePlot => Chart(distributions::dynamite_plot),
        "Show the estimate as a dot with its interval, or show the observations.";
    StackedOrOverlappingHistogram => Chart(distributions::stacked_or_overlapping_histogram),
        "Compare distributions with density lines, small multiples, or mirrored histograms.";
    KdeBoundaryLeak => Chart(distributions::kde_boundary_leak),
        "Bound the density at the physical limit (reflect or truncate at zero).";
    SparseViolin => Chart(distributions::sparse_violin),
        "Show the points (strip or beeswarm) when a group has fewer than 15 observations.";
    OverplottedScatter => Chart(distributions::overplotted_scatter),
        "Use transparency, smaller points, binning, or a 2D density for dense scatter plots.";
    DefaultTemplate => Chart(ink::default_template),
        "Use a white plot background and drop the software's default styling.";
    BoxedFrame => Chart(ink::boxed_frame),
        "Remove the box around the plot; keep only the axis lines that carry scales.";
    HeavyGrid => Chart(ink::heavy_grid),
        "Keep only faint grid lines in the direction the reader compares.";
    RedundantColor => Chart(ink::redundant_color),
        "Use one colour for all bars; the axis already names each category.";
    PatternFill => Chart(ink::pattern_fill),
        "Use flat fills told apart by colour or direct labels, not hatching.";
    DecorativeGauge => Chart(ink::decorative_gauge),
        "Show the number with a reference value or a bullet bar instead of a gauge.";
    HeavyBoxPlot => Chart(ink::heavy_box_plot),
        "Draw a quartile plot: whisker lines with a gap or dot for the middle half.";
    ThickLine => Chart(ink::thick_line),
        "Thin the data lines to 1.5-2.5px.";
    InconsistentCompoundColors => Chart(ink::inconsistent_compound_colors),
        "Keep each category's colour identical across all panels.";
    PieChart => Chart(encoding::pie_chart),
        "Show the shares as sorted bars or a table.";
    SmallDataChart => Chart(encoding::small_data_chart),
        "Write four or fewer numbers as text or a small table.";
    AnimationInsteadOfMultiples => Chart(encoding::animation_instead_of_multiples),
        "Show the frames side by side as small multiples on shared scales.";
    FreeFacetScales => Chart(encoding::free_facet_scales),
        "Share the value scale across panels so equal heights mean equal values.";
    RainbowColorscale => Chart(encoding::rainbow_colorscale),
        "Use a perceptually ordered scale such as viridis or a single-hue ramp.";
    CvdCollision => Palette(encoding::cvd_collision),
        "Use a CVD-safe palette (Okabe-Ito or viridis) and pair color with labels or line styles.";
    TooManyColors => Palette(encoding::too_many_colors),
        "Limit categorical color encodings to 6–8 distinct hues and group minor series.";
    OversaturatedFill => Palette(encoding::oversaturated_fill),
        "Desaturate large filled areas to lower visual vibration.";
    SmoothedData => Chart(encoding::smoothed_data),
        "Connect observations with straight segments and show the points.";
    ExcessTicks => Chart(encoding::excess_ticks),
        "Label fewer ticks (5-10 per axis) at round values.";
    AlphabeticalOrder => Chart(encoding::alphabetical_order),
        "Sort the bars by value unless the categories have a natural order.";
    StepFunctionInterpolation => Chart(encoding::step_function_interpolation),
        "Use step interpolation, with steps after each observation for a right-continuous function.";
    ZeroMissingAmbiguity => Chart(encoding::zero_missing_ambiguity),
        "Mark missing values explicitly (n/a) so they differ from a zero bar.";
    LegendInsteadOfLabels => Chart(layout::legend_instead_of_labels),
        "Label each line at its end instead of using a legend.";
    LegendOrderMismatch => Chart(layout::legend_order_mismatch),
        "Order legend entries like the lines' end values, top to bottom.";
    TextOverDataMark => Chart(layout::text_over_data_mark),
        "Move the annotation away from bars and plotted lines.";
    InteractiveChrome => Chart(layout::interactive_chrome),
        "Set displayModeBar to false in Plotly or actions to false in Vega Embed.";
    LegendInsidePlot => Chart(layout::legend_inside_plot),
        "Move the legend outside the data region or label the data directly.";
    LabelCollision => Page(layout::label_collision),
        "Reposition, stagger, or shorten labels so bounding boxes do not collide.";
    ClippedText => Page(layout::clipped_text),
        "Increase container padding or shorten label so it fits inside its box.";
    HorizontalOverflow => Page(layout::horizontal_overflow),
        "Use responsive grid tracks or fluid widths so the page never overflows the viewport horizontally.";
    LowContrast => Page(layout::low_contrast),
        "Darken or lighten text color to reach at least 4.5:1 contrast.";
    WastedWhitespace => Page(layout::wasted_whitespace),
        "Tighten outer margins or resize figure container to fill the viewport cleanly.";
    DataOnAxisLine => Chart(layout::data_on_axis_line),
        "Pad the axis ranges so points do not sit on the axis lines.";
    ColumnNameLabel => Chart(layout::column_name_label),
        "Spell out axis titles in words with units.";
    RotatedTicks => Page(layout::rotated_ticks),
        "Switch to horizontal bars or abbreviate labels so text reads horizontally.";
    AllCapsText => Page(layout::all_caps_text),
        "Use sentence case instead of all-caps for faster reading.";
    TinyAxisLabels => Page(layout::tiny_axis_labels),
        "Raise label font size to at least 9px (11-13px reads best).";
    VerticalAspectRatio => Chart(layout::vertical_aspect_ratio),
        "Make the plot wider than tall (about 1.5:1) unless the data need height.";
    PoorBanking => Chart(layout::poor_banking),
        "Choose an aspect ratio that banks line segments towards 45 degrees.";
    MissingLabels => Chart(layout::missing_labels),
        "Title every axis with the quantity and its unit.";
    MissingTitle => Chart(layout::missing_title),
        "Add a title that states what the chart shows.";
    MissingSource => Chart(layout::missing_source),
        "Add a source note under the chart.";
    TableVerticalRules => DomTable(table::table_vertical_rules),
        "Remove vertical table gridlines and separate columns with whitespace.";
    TableZebraStriping => DomTable(table::table_zebra_striping),
        "Drop zebra striping and use whitespace or subtle horizontal row dividers.";
    TableNumberAlignment => DomTable(table::table_number_alignment),
        "Right-align numeric columns with tabular-nums so decimal places line up.";
    TableCrampedCells => DomTable(table::table_cramped_cells),
        "Add at least 4px vertical and 8px horizontal cell padding.";
    TableRawHeader => DomTable(table::table_raw_header),
        "Replace snake_case column names with human-readable labels and units.";
    TableMissingTitle => FigureTable(table::table_missing_title),
        "Give the table a title (caption) stating what, where, and when.";
    TableMissingSource => FigureTable(table::table_missing_source),
        "Add a source note under the table.";
    TableAlphabeticalOrder => FigureTable(table::table_alphabetical_order),
        "Order rows by a meaningful value or grouping, not alphabetically.";
    TableUngroupedRows => FigureTable(table::table_ungrouped_rows),
        "Group long tables into topical blocks with group headings.";
    TableUnformattedNumbers => FigureTable(table::table_unformatted_numbers),
        "Round each numeric column to one consistent number of decimals.";
    TableMissingZeroAmbiguity => FigureTable(table::table_missing_zero_ambiguity),
        "Write n/a (or a dash with a note) for missing values; keep 0 for zero.";
    TableFlattenedHeadingHierarchy => FigureTable(table::table_flattened_heading_hierarchy),
        "Group related columns under a spanner heading instead of repeating a prefix.";
    TableTotalNotSetApart => FigureTable(table::table_total_not_set_apart),
        "Set the total row apart with a rule above it or bold type.";
}
