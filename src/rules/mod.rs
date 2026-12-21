//! Exhaustive 66-finding typed rule registry and evaluator for `xpv`.
//!
//! Every [`FindingId`] generated from `catalog/rules.yml` is mapped in [`rule_for`]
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
use crate::catalog::{Profile, RuleCatalog};
use crate::facts::{AstFacts, AstSignal, AstSignalKind, DomView};
use crate::ir::{FigureKind, FindingId, RuleSource};
use crate::probe_metrics::DomMetrics;
use crate::report::{VisualDefect, dedup_defects, sort_defects};

/// Record per-figure coverage and return deterministically ranked DOM findings before AST merging.
pub(crate) fn evaluate_dom(
    metrics: &mut DomMetrics,
    catalog: &RuleCatalog,
    profile: Profile,
) -> (Vec<VisualDefect>, Vec<FindingId>) {
    let mut state = RuleResults::new(catalog, metrics.figures.len());
    evaluate_rendered_rules(&DomView::lower(metrics), &mut state, catalog, profile);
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

fn evaluate_rendered_rules(
    dom: &DomView<'_>,
    state: &mut RuleResults<'_>,
    catalog: &RuleCatalog,
    profile: Profile,
) {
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
        } else if let Some(facts) = figure.valid_facts() {
            charts.push((
                figure.location(),
                ChartContext::new(index, figure, facts, dom),
            ));
        }
    }

    for id in FindingId::ALL {
        if !catalog.applies_to_profile(id, profile) {
            continue;
        }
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

/// Mechanical findings checked statically by the Python and TypeScript AST lowerers.
const STATIC_AST_RULES: [FindingId; 9] = [
    FindingId::NonZeroBaseline,
    FindingId::LogScaleBars,
    FindingId::DualAxis,
    FindingId::ExtraDimensions,
    FindingId::PieChart,
    FindingId::DynamitePlot,
    FindingId::RainbowColorscale,
    FindingId::TableVerticalRules,
    FindingId::TableZebraStriping,
];

/// Evaluates static AST facts, returning defects and every finding whose preconditions held.
///
/// `missing-source` is intentionally scoped to rendered `publication` DOM only, so reusable
/// React/TSX components and helper functions are not false-alarmed under `--static-only`.
pub(crate) fn evaluate_ast_facts(
    ast: AstFacts,
    catalog: &RuleCatalog,
    profile: Profile,
) -> (Vec<VisualDefect>, BTreeSet<FindingId>) {
    let mut results = RuleResults::new(catalog, 0);
    let source = ast.lang.rule_source();
    for signal in ast.signals {
        let loc = format!("{}:{}", ast.file, signal.line);
        let (meta, violation) = lower_ast_signal(signal, source);
        if catalog.applies_to_profile(meta.id, profile) {
            results.record(meta, &loc, None, Outcome::Fail(vec![violation]));
        }
    }

    if ast.has_viz_or_table {
        let python = (source == RuleSource::AstPy).then_some(FindingId::StepFunctionInterpolation);
        for id in STATIC_AST_RULES.into_iter().chain(python) {
            if catalog.applies_to_profile(id, profile) {
                results.applied.record(None, id);
            }
        }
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
        AstSignalKind::StepFunctionInterpolation => default_fix(
            FindingId::StepFunctionInterpolation,
            "linear interpolation on a declared step series",
        ),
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

#[cfg(test)]
pub(crate) mod tests {
    use super::{
        AstFacts, ChartContext, DomMetrics, DomView, FindingId, Outcome, Profile, RuleCatalog,
        evaluate_ast_facts,
    };
    use serde_json::json;

    #[test]
    fn chart_probe_error_boundaries() {
        let catalog = RuleCatalog::load_embedded().expect("embedded catalog");
        for (facts, evaluated) in [
            (json!({}), true),
            (json!({"error":"adapter failed"}), false),
            (json!({"error":""}), false),
        ] {
            let mut metrics = chart_metrics(facts.clone());
            metrics.palette_colors = vec![
                crate::probe_metrics::MeasuredColor {
                    color: "#ff0000".into(),
                    selector: "path".into(),
                    area: crate::ir::AreaPx(100.0),
                    figure: Some(0),
                },
                crate::probe_metrics::MeasuredColor {
                    color: "#00aa00".into(),
                    selector: "path".into(),
                    area: crate::ir::AreaPx(100.0),
                    figure: Some(0),
                },
            ];
            let (defects, applied) =
                super::evaluate_dom(&mut metrics, catalog, Profile::Publication);
            for id in [FindingId::MissingTitle, FindingId::MissingSource] {
                assert_eq!(
                    applied.contains(&id),
                    evaluated,
                    "{id} coverage for {facts}"
                );
                assert_eq!(
                    defects.iter().any(|d| d.rule_id == id),
                    evaluated,
                    "{id} for {facts}"
                );
            }
            assert_eq!(
                applied.contains(&FindingId::WastedWhitespace),
                evaluated,
                "single-view wasted-whitespace coverage for {facts}"
            );
            assert_eq!(
                defects.iter().any(|d| d.rule_id == FindingId::CvdCollision),
                evaluated,
                "categorical palette check for {facts}"
            );
        }
    }

    pub(crate) fn finding_count(facts: AstFacts, rule: FindingId) -> usize {
        assert!(
            facts.has_viz_or_table,
            "fixture did not produce chart or table facts: {facts:?}"
        );
        let catalog = RuleCatalog::load_embedded().expect("embedded catalog");
        evaluate_ast_facts(facts, catalog, Profile::Publication)
            .0
            .into_iter()
            .filter(|d| d.rule_id == rule)
            .count()
    }

    pub(super) fn chart_metrics(facts: serde_json::Value) -> DomMetrics {
        let mut metrics: DomMetrics = serde_json::from_value(json!({
            "viewport_width": 800, "viewport_height": 600,
            "scroll_width": 800, "scroll_height": 600,
            "svg_count": 0, "canvas_count": 1, "table_count": 0, "mark_count": 0,
            "content_area_ratio": 0.5, "text_items": [], "palette_colors": [], "tables": [],
            "figures": [{
                "kind": "canvas", "backend": "echarts", "selector": "#chart",
                "x": 0, "y": 0, "width": 800, "height": 600
            }]
        }))
        .expect("valid chart measurements");
        metrics.figures[0].facts = Some(serde_json::from_value(facts).expect("valid chart facts"));
        metrics
    }

    pub(super) fn chart(
        facts: serde_json::Value,
        rule: fn(&ChartContext<'_>) -> Outcome,
    ) -> Outcome {
        let metrics = chart_metrics(facts);
        let dom = DomView::lower(&metrics);
        let figure = &metrics.figures[0];
        rule(&ChartContext::new(
            0,
            figure,
            figure.facts.as_ref().expect("chart facts"),
            &dom,
        ))
    }

    #[derive(Debug, PartialEq, Eq)]
    pub(super) enum Verdict {
        NotApplicable,
        Pass,
        Fail,
    }

    impl From<Outcome> for Verdict {
        fn from(outcome: Outcome) -> Self {
            match outcome {
                Outcome::NotApplicable => Self::NotApplicable,
                Outcome::Pass => Self::Pass,
                Outcome::Fail(violations) => {
                    assert!(!violations.is_empty(), "failure needs a reported violation");
                    Self::Fail
                }
            }
        }
    }
}
