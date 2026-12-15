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
mod measurements;
mod outcome;
mod registry;
mod table;

use std::collections::BTreeSet;

use self::measurements::{ChartContext, ChromaticEntry, TableContext, extract_categorical_palette};
use self::outcome::{Outcome, PageCollector, RuleMeta, RuleResults, Violation};
use self::registry::{RuleEval, rule_for};
use crate::catalog::BookCatalog;
use crate::facts::{AstFacts, AstLang, AstSignal, AstSignalKind, DomView};
use crate::ir::{FigureKind, FindingId, RuleSource};
use crate::probe_metrics::DomMetrics;
use crate::report::{VisualDefect, dedup_defects, sort_defects};

/// Record per-figure coverage and return deterministically ranked DOM findings before AST merging.
pub(crate) fn evaluate_dom(
    metrics: &mut DomMetrics,
    catalog: &BookCatalog,
) -> (Vec<VisualDefect>, Vec<FindingId>) {
    let mut state = RuleResults::new(catalog, metrics.figures.len());
    evaluate_rendered_rules(&DomView::lower(metrics), &mut state);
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

fn evaluate_rendered_rules(dom: &DomView<'_>, state: &mut RuleResults<'_>) {
    let palettes = collect_palettes(dom);
    let mut charts = Vec::new();
    let mut tables = Vec::new();
    for (index, figure) in dom.metrics.figures.iter().enumerate() {
        if figure.kind == FigureKind::Table {
            for table in dom
                .metrics
                .tables
                .iter()
                .filter(|t| t.figure == Some(index))
            {
                tables.push((figure.location(), TableContext::new(table)));
            }
        } else if let Some(facts) = &figure.facts {
            charts.push((
                figure.location(),
                ChartContext::new(index, figure, facts, dom),
            ));
        }
    }

    for id in FindingId::ALL {
        let spec = rule_for(id);
        match spec.eval {
            RuleEval::Chart(eval) => {
                for (location, chart) in &charts {
                    state.record(spec.meta, location, Some(chart.index), eval(chart));
                }
            }
            RuleEval::FigureTable(eval) => {
                for (location, table) in &tables {
                    state.record(spec.meta, location, table.table.figure, eval(table));
                }
            }
            RuleEval::DomTable(eval) => {
                for table in &dom.metrics.tables {
                    state.record(spec.meta, &table.selector, table.figure, eval(table));
                }
            }
            RuleEval::Palette(eval) => {
                for (figure, entries) in &palettes {
                    state.record(spec.meta, "svg", *figure, eval(entries));
                }
            }
            RuleEval::Page(eval) => eval(
                dom,
                &mut PageCollector {
                    meta: spec.meta,
                    results: state,
                },
            ),
        }
    }
}

/// Evaluates static AST facts, returning defects and every finding whose preconditions held.
pub(crate) fn evaluate_ast_facts(
    ast: AstFacts,
    catalog: &BookCatalog,
) -> (Vec<VisualDefect>, BTreeSet<FindingId>) {
    let mut results = RuleResults::new(catalog, 0);
    let source = ast.lang.rule_source();
    for signal in ast.signals {
        let loc = format!("{}:{}", ast.file, signal.line);
        let (meta, violation) = lower_ast_signal(signal, source);
        results.record(meta, &loc, None, Outcome::Fail(vec![violation]));
    }

    if ast.has_viz_or_table {
        let measured = match ast.lang {
            AstLang::Python => "no data source or caption annotation found",
            AstLang::TypeScript => "no source note or figcaption found in component",
        };
        let outcome = if ast.has_source_note {
            Outcome::Pass
        } else {
            Outcome::fail(measured)
        };
        results.record(
            RuleMeta {
                source,
                ..rule_for(FindingId::MissingSource).meta
            },
            &format!("{}:1", ast.file),
            None,
            outcome,
        );
    }

    (dedup_defects(results.defects), results.applied.page)
}

fn lower_ast_signal(signal: AstSignal, source: RuleSource) -> (RuleMeta, Violation) {
    let make =
        |id, fix, measured: String| (RuleMeta { id, source, fix }, Violation::measured(measured));
    let default_fix = |id, measured: &str| make(id, rule_for(id).meta.fix, measured.to_owned());
    match signal.kind {
        AstSignalKind::NonZeroBaseline { measured, fix } => {
            make(FindingId::NonZeroBaseline, fix, measured)
        }
        AstSignalKind::LogScaleBars { measured, fix } => {
            make(FindingId::LogScaleBars, fix, measured.to_string())
        }
        AstSignalKind::DualAxis { measured, fix } => make(FindingId::DualAxis, fix, measured),
        AstSignalKind::ExtraDimensions { measured, fix } => {
            make(FindingId::ExtraDimensions, fix, measured.to_string())
        }
        AstSignalKind::PieChart { measured, fix } => {
            make(FindingId::PieChart, fix, measured.to_string())
        }
        AstSignalKind::DynamitePlot => default_fix(
            FindingId::DynamitePlot,
            "bar chart with error bars hides distribution shape",
        ),
        AstSignalKind::RainbowColorscale { token, fix } => make(
            FindingId::RainbowColorscale,
            fix,
            format!("non-monotonic rainbow scale {token}"),
        ),
        AstSignalKind::TableVerticalRules => default_fix(
            FindingId::TableVerticalRules,
            "vertical cell border class/style in table",
        ),
        AstSignalKind::TableZebraStriping => default_fix(
            FindingId::TableZebraStriping,
            "zebra/alternating row striping in table",
        ),
    }
}
