//! Focused Python AST data-integrity checks (Plotly, Matplotlib, Seaborn, Altair, Great Tables).

use std::path::Path;
use std::sync::OnceLock;

use ast_grep_core::AstGrep;
use ast_grep_language::SupportLang;
use regex::Regex;

use crate::catalog::{Catalog, Tier};
use crate::look::Defect;

fn num_list_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)(?:range_y|range_x|range|domain|ylim|set_ylim)\s*[=(]\s*[\[(]\s*(-?\d+(?:\.\d+)?)\s*,")
            .expect("valid regex")
    })
}

fn rainbow_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"(?i)['"](?:jet|rainbow|hsv|turbo|gist_rainbow|nipy_spectral|portland)['"]"#)
            .expect("valid regex")
    })
}

/// Analyzes Python visualization source using tree-sitter (`ast-grep`) for data-integrity defects.
pub fn analyze_python(path: &Path, source: &str, catalog: &Catalog) -> Vec<Defect> {
    let grep = AstGrep::new(source, SupportLang::Python);
    let root = grep.root();
    let file = path.display().to_string();
    let mut defects = Vec::new();

    let mut has_bar = false;
    let mut has_chart_call = false;
    let mut has_source_note = false;
    let mut call_nodes = Vec::new();

    for node in root.dfs() {
        let kind = node.kind();
        let text = node.text();
        let line = node.start_pos().line() + 1;

        if kind == "call" {
            call_nodes.push((line, text.to_string()));
            if is_bar_call(&text) {
                has_bar = true;
                has_chart_call = true;
            } else if is_chart_call(&text) {
                has_chart_call = true;
            }
            if is_source_note_call(&text) {
                has_source_note = true;
            }
        } else if kind == "string" {
            let lower = text.to_ascii_lowercase();
            if lower.contains("source:") || lower.contains("data:") || lower.contains("note:") {
                has_source_note = true;
            }
            if rainbow_re().is_match(&text) {
                defects.push(Defect {
                    rule_id: "rainbow-colorscale".to_string(),
                    tier: Tier::Bad,
                    source: "ast-py".to_string(),
                    location: format!("{file}:{line}"),
                    measured: format!("non-monotonic rainbow scale {}", text.trim()),
                    fix: "Switch to a perceptually uniform colorscale such as viridis, cividis, or plasma.".to_string(),
                    citation: catalog.short_citation("rainbow-colorscale"),
                });
            }
        }
    }

    check_python_calls(&file, has_bar, &call_nodes, catalog, &mut defects);

    if has_chart_call && !has_source_note {
        defects.push(Defect {
            rule_id: "missing-source".to_string(),
            tier: Tier::Ugly,
            source: "ast-py".to_string(),
            location: format!("{file}:1"),
            measured: "no data source or caption annotation found".to_string(),
            fix: "Add a short source note naming the dataset and time window.".to_string(),
            citation: catalog.short_citation("missing-source"),
        });
    }

    dedup_defects(defects)
}

fn check_python_calls(
    file: &str,
    has_bar: bool,
    call_nodes: &[(usize, String)],
    catalog: &Catalog,
    defects: &mut Vec<Defect>,
) {
    for (line, call) in call_nodes {
        if has_bar
            && let Some(caps) = num_list_re().captures(call)
            && let Ok(lo) = caps[1].parse::<f64>()
            && lo > 0.0
        {
            defects.push(Defect {
                rule_id: "non-zero-baseline".to_string(),
                tier: Tier::Wrong,
                source: "ast-py".to_string(),
                location: format!("{file}:{line}"),
                measured: format!("bar chart axis starts at {lo} instead of 0"),
                fix: "Start bar-chart quantitative axes at 0, or switch to a dot/line plot when comparing small differences.".to_string(),
                citation: catalog.short_citation("non-zero-baseline"),
            });
        }
        if call.contains("secondary_y=True")
            || call.contains("secondary_y = True")
            || call.contains(".twinx(")
            || call.contains(".twiny(")
            || call.contains("yaxis2=")
            || (call.contains("resolve_scale(") && call.contains("independent"))
        {
            defects.push(Defect {
                rule_id: "dual-axis".to_string(),
                tier: Tier::Wrong,
                source: "ast-py".to_string(),
                location: format!("{file}:{line}"),
                measured: "dual independent y-axes detected".to_string(),
                fix: "Replace dual axes with stacked small-multiple panels or indexed percentage change.".to_string(),
                citation: catalog.short_citation("dual-axis"),
            });
        }
        if has_bar
            && (call.contains("log_y=True")
                || call.contains("log_x=True")
                || call.contains("yscale(\"log\"")
                || call.contains("yscale('log'")
                || call.contains("type=\"log\"")
                || call.contains("type='log'"))
        {
            defects.push(Defect {
                rule_id: "log-scale-bars".to_string(),
                tier: Tier::Wrong,
                source: "ast-py".to_string(),
                location: format!("{file}:{line}"),
                measured: "bar chart drawn on a logarithmic axis".to_string(),
                fix: "Use points (dot plot or scatter) on logarithmic scales because bar length requires a zero baseline.".to_string(),
                citation: catalog.short_citation("log-scale-bars"),
            });
        }
        if call.contains("projection=\"3d\"")
            || call.contains("projection='3d'")
            || call.contains("Scatter3d(")
            || call.contains("Surface(")
            || call.contains("Mesh3d(")
        {
            defects.push(Defect {
                rule_id: "extra-dimensions".to_string(),
                tier: Tier::Wrong,
                source: "ast-py".to_string(),
                location: format!("{file}:{line}"),
                measured: "3D projection used for quantitative display".to_string(),
                fix: "Use a 2D view (small multiples, contour, or heatmap) to avoid perspective distortion.".to_string(),
                citation: catalog.short_citation("extra-dimensions"),
            });
        }
        if call.contains("px.pie(")
            || call.contains("go.Pie(")
            || call.contains(".pie(")
            || call.contains("mark_arc(")
        {
            defects.push(Defect {
                rule_id: "pie-chart".to_string(),
                tier: Tier::Bad,
                source: "ast-py".to_string(),
                location: format!("{file}:{line}"),
                measured: "pie/arc chart encodes values as angle/area".to_string(),
                fix: "Replace with a sorted horizontal bar or dot chart on a common baseline."
                    .to_string(),
                citation: catalog.short_citation("pie-chart"),
            });
        }
        if is_bar_call(call) && (call.contains("error_y=") || call.contains("yerr=")) {
            defects.push(Defect {
                rule_id: "dynamite-plot".to_string(),
                tier: Tier::Bad,
                source: "ast-py".to_string(),
                location: format!("{file}:{line}"),
                measured: "bar chart with error bars hides distribution shape".to_string(),
                fix: "Show raw points with a point-interval or violin/strip summary instead of a dynamite plot.".to_string(),
                citation: catalog.short_citation("dynamite-plot"),
            });
        }
    }
}

fn is_bar_call(call: &str) -> bool {
    call.contains("px.bar(")
        || call.contains("go.Bar(")
        || call.contains(".bar(")
        || call.contains(".barh(")
        || call.contains("sns.barplot(")
        || call.contains("mark_bar(")
}

fn is_chart_call(call: &str) -> bool {
    call.contains("px.")
        || call.contains("go.")
        || call.contains("plt.")
        || call.contains("sns.")
        || call.contains("alt.Chart(")
        || call.contains("GT(")
}

fn is_source_note_call(call: &str) -> bool {
    call.contains("tab_source_note(")
        || call.contains("add_annotation(")
        || call.contains("figtext(")
        || call.contains("subtitle=")
        || call.contains("caption=")
}

fn dedup_defects(defects: Vec<Defect>) -> Vec<Defect> {
    let mut seen = std::collections::BTreeSet::new();
    defects
        .into_iter()
        .filter(|d| seen.insert((d.rule_id.clone(), d.location.clone())))
        .collect()
}
