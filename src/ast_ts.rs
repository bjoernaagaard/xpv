//! Focused TypeScript/TSX/JS AST data-integrity checks across modern web visualization libraries:
//! Recharts, Observable Plot, Vega-Lite, `ECharts`, Chart.js, `TanStack` Table, Nivo, D3/SVG, Plotly, AG Grid.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::OnceLock;

use ast_grep_core::AstGrep;
use ast_grep_language::SupportLang;
use regex::Regex;

use crate::catalog::{Catalog, Tier};
use crate::look::Defect;

fn ts_domain_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)(?:domain\s*=\s*\{\s*\[|domain\s*:\s*\[|min\s*:\s*)(-?\d+(?:\.\d+)?)")
            .expect("valid regex")
    })
}

fn ts_rainbow_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"(?i)(?:['"](?:rainbow|jet|hsv|turbo|spectral)['"]|interpolateRainbow|interpolateSinebow)"#)
            .expect("valid regex")
    })
}

fn ts_vertical_border_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?:border-r|border-l|border-x|borderLeft|borderRight)").expect("valid regex")
    })
}

fn ts_zebra_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?:even:bg-|odd:bg-|zebra|striped)").expect("valid regex"))
}

#[derive(Default)]
struct TsScanState {
    has_bar: bool,
    has_viz: bool,
    table_count: usize,
    has_source_note: bool,
    yaxis_lines: Vec<usize>,
}

/// Analyzes TypeScript/TSX/JSX/JS visualization source with `ast-grep` for data-integrity defects.
pub fn analyze_ts(path: &Path, source: &str, catalog: &Catalog) -> Vec<Defect> {
    let lang = match path.extension().and_then(|e| e.to_str()) {
        Some("tsx") => SupportLang::Tsx,
        Some("ts") => SupportLang::TypeScript,
        _ => SupportLang::JavaScript,
    };
    let grep = AstGrep::new(source, lang);
    let root = grep.root();
    let file = path.display().to_string();
    let mut state = TsScanState::default();
    let mut defects = Vec::new();

    for node in root.dfs() {
        let kind = node.kind();
        let text = node.text();
        let line = node.start_pos().line() + 1;
        inspect_ts_node(&kind, &text, line, &file, catalog, &mut state, &mut defects);
    }

    if state.yaxis_lines.len() >= 2 {
        defects.push(Defect {
            rule_id: "dual-axis".to_string(),
            tier: Tier::Wrong,
            source: "ast-ts".to_string(),
            location: format!("{file}:{}", state.yaxis_lines[1]),
            measured: format!("{} <YAxis> elements in one chart", state.yaxis_lines.len()),
            fix: "Replace dual y-axes with stacked small-multiple panels.".to_string(),
            citation: catalog.short_citation("dual-axis"),
        });
    }

    if state.has_bar {
        check_ts_bar_lines(&file, source, catalog, &mut defects);
    }

    if (state.has_viz || state.table_count > 0) && !state.has_source_note {
        defects.push(Defect {
            rule_id: "missing-source".to_string(),
            tier: Tier::Ugly,
            source: "ast-ts".to_string(),
            location: format!("{file}:1"),
            measured: "no source note or figcaption found in component".to_string(),
            fix: "Add a <figcaption> or source note naming dataset and period.".to_string(),
            citation: catalog.short_citation("missing-source"),
        });
    }

    let mut seen = BTreeSet::new();
    defects
        .into_iter()
        .filter(|d| seen.insert((d.rule_id.clone(), d.location.clone())))
        .collect()
}

fn inspect_ts_node(
    kind: &str,
    text: &str,
    line: usize,
    file: &str,
    catalog: &Catalog,
    state: &mut TsScanState,
    defects: &mut Vec<Defect>,
) {
    match kind {
        "jsx_opening_element" | "jsx_self_closing_element" => {
            inspect_jsx_element(text, line, file, catalog, state, defects);
        }
        "call_expression" => {
            if text.contains("Plot.barY(") || text.contains("Plot.barX(") {
                state.has_bar = true;
                state.has_viz = true;
            } else if text.contains("useReactTable(") {
                state.table_count += 1;
            } else if text.contains("Plot.plot(")
                || text.contains("echarts.init(")
                || text.contains("new Chart(")
                || text.contains("d3.select(")
            {
                state.has_viz = true;
            }
        }
        "pair" => inspect_ts_pair(text, line, file, catalog, state, defects),
        "string" | "jsx_text" => {
            let lower = text.to_ascii_lowercase();
            if lower.contains("source:") || lower.contains("data:") {
                state.has_source_note = true;
            }
            if ts_rainbow_re().is_match(text) {
                defects.push(Defect {
                    rule_id: "rainbow-colorscale".to_string(),
                    tier: Tier::Bad,
                    source: "ast-ts".to_string(),
                    location: format!("{file}:{line}"),
                    measured: format!("non-monotonic rainbow scale {}", text.trim()),
                    fix: "Replace with a perceptually uniform palette (viridis, cividis, or Okabe-Ito).".to_string(),
                    citation: catalog.short_citation("rainbow-colorscale"),
                });
            }
        }
        _ => {}
    }
}

fn inspect_jsx_element(
    text: &str,
    line: usize,
    file: &str,
    catalog: &Catalog,
    state: &mut TsScanState,
    defects: &mut Vec<Defect>,
) {
    if is_jsx_bar(text) {
        state.has_bar = true;
        state.has_viz = true;
    } else if is_jsx_viz(text) {
        state.has_viz = true;
    }
    if text.contains("<table") || text.contains("<AgGridReact") || text.contains("<DataTable") {
        state.table_count += 1;
    }
    if text.contains("<YAxis") {
        state.yaxis_lines.push(line);
        if text.contains("orientation=\"right\"") || text.contains("orientation='right'") {
            defects.push(Defect {
                rule_id: "dual-axis".to_string(),
                tier: Tier::Wrong,
                source: "ast-ts".to_string(),
                location: format!("{file}:{line}"),
                measured: "right-side secondary <YAxis> detected".to_string(),
                fix: "Use stacked small multiples or indexed values instead of dual y-axes."
                    .to_string(),
                citation: catalog.short_citation("dual-axis"),
            });
        }
    }
    if text.contains("<PieChart") || text.contains("<Pie") || text.contains("<ResponsivePie") {
        defects.push(Defect {
            rule_id: "pie-chart".to_string(),
            tier: Tier::Bad,
            source: "ast-ts".to_string(),
            location: format!("{file}:{line}"),
            measured: "pie chart component encodes values as angle/area".to_string(),
            fix: "Use a sorted horizontal bar or dot chart on a shared baseline.".to_string(),
            citation: catalog.short_citation("pie-chart"),
        });
    }
    if text.contains("<figcaption") || text.contains("<caption") || text.contains("<footer") {
        state.has_source_note = true;
    }
    if state.table_count > 0 && ts_vertical_border_re().is_match(text) {
        defects.push(Defect {
            rule_id: "table-vertical-rules".to_string(),
            tier: Tier::Ugly,
            source: "ast-ts".to_string(),
            location: format!("{file}:{line}"),
            measured: "vertical cell border class/style in table".to_string(),
            fix: "Remove vertical table gridlines and separate columns with horizontal padding."
                .to_string(),
            citation: catalog.short_citation("table-vertical-rules"),
        });
    }
    if state.table_count > 0 && ts_zebra_re().is_match(text) {
        defects.push(Defect {
            rule_id: "table-zebra-striping".to_string(),
            tier: Tier::Ugly,
            source: "ast-ts".to_string(),
            location: format!("{file}:{line}"),
            measured: "zebra/alternating row striping in table".to_string(),
            fix: "Drop zebra striping and use clean row spacing or subtle horizontal hairlines."
                .to_string(),
            citation: catalog.short_citation("table-zebra-striping"),
        });
    }
}

fn inspect_ts_pair(
    text: &str,
    line: usize,
    file: &str,
    catalog: &Catalog,
    state: &mut TsScanState,
    defects: &mut Vec<Defect>,
) {
    if (text.contains("type:") || text.contains("type :"))
        && (text.contains("'bar'") || text.contains("\"bar\""))
    {
        state.has_bar = true;
        state.has_viz = true;
    }
    if (text.contains("type:") || text.contains("type :"))
        && (text.contains("'pie'")
            || text.contains("\"pie\"")
            || text.contains("'doughnut'")
            || text.contains("\"doughnut\""))
    {
        defects.push(Defect {
            rule_id: "pie-chart".to_string(),
            tier: Tier::Bad,
            source: "ast-ts".to_string(),
            location: format!("{file}:{line}"),
            measured: "pie/doughnut series configuration".to_string(),
            fix: "Replace with a sorted horizontal bar or dot chart.".to_string(),
            citation: catalog.short_citation("pie-chart"),
        });
    }
    if text.contains("bar3D") || text.contains("scatter3D") || text.contains("is3D: true") {
        defects.push(Defect {
            rule_id: "extra-dimensions".to_string(),
            tier: Tier::Wrong,
            source: "ast-ts".to_string(),
            location: format!("{file}:{line}"),
            measured: "3D chart encoding distorts quantitative reading".to_string(),
            fix: "Switch to a 2D chart or faceted small multiples.".to_string(),
            citation: catalog.short_citation("extra-dimensions"),
        });
    }
    if text.starts_with("yAxis:") && text.contains('[') && text.matches('{').count() >= 2 {
        defects.push(Defect {
            rule_id: "dual-axis".to_string(),
            tier: Tier::Wrong,
            source: "ast-ts".to_string(),
            location: format!("{file}:{line}"),
            measured: "multiple yAxis entries in chart config".to_string(),
            fix: "Split dual-axis series into stacked panels with aligned x-axes.".to_string(),
            citation: catalog.short_citation("dual-axis"),
        });
    }
    if text.starts_with("caption:") || text.starts_with("source:") {
        state.has_source_note = true;
    }
}

fn check_ts_bar_lines(file: &str, source: &str, catalog: &Catalog, defects: &mut Vec<Defect>) {
    for (idx, line_text) in source.lines().enumerate() {
        let line = idx + 1;
        if let Some(caps) = ts_domain_re().captures(line_text)
            && let Ok(lo) = caps[1].parse::<f64>()
            && lo > 0.0
        {
            defects.push(Defect {
                rule_id: "non-zero-baseline".to_string(),
                tier: Tier::Wrong,
                source: "ast-ts".to_string(),
                location: format!("{file}:{line}"),
                measured: format!("bar chart domain starts at {lo} instead of 0"),
                fix: "Set bar chart domain/min to 0, or switch to a dot/line plot.".to_string(),
                citation: catalog.short_citation("non-zero-baseline"),
            });
        }
        if line_text.contains("beginAtZero: false") {
            defects.push(Defect {
                rule_id: "non-zero-baseline".to_string(),
                tier: Tier::Wrong,
                source: "ast-ts".to_string(),
                location: format!("{file}:{line}"),
                measured: "Chart.js bar chart disables beginAtZero".to_string(),
                fix: "Set beginAtZero: true for bar charts.".to_string(),
                citation: catalog.short_citation("non-zero-baseline"),
            });
        }
        if line_text.contains("scale=\"log\"")
            || line_text.contains("scale='log'")
            || line_text.contains("type: 'logarithmic'")
            || line_text.contains("type: \"logarithmic\"")
        {
            defects.push(Defect {
                rule_id: "log-scale-bars".to_string(),
                tier: Tier::Wrong,
                source: "ast-ts".to_string(),
                location: format!("{file}:{line}"),
                measured: "bar chart drawn on logarithmic scale".to_string(),
                fix: "Switch to a dot/scatter plot when using logarithmic scales.".to_string(),
                citation: catalog.short_citation("log-scale-bars"),
            });
        }
    }
}

fn is_jsx_bar(text: &str) -> bool {
    text.contains("<BarChart")
        || text.contains("<Bar ")
        || text.contains("<Bar>")
        || text.contains("<Bar/")
        || text.contains("<ResponsiveBar")
}

fn is_jsx_viz(text: &str) -> bool {
    text.contains("<LineChart")
        || text.contains("<AreaChart")
        || text.contains("<ScatterChart")
        || text.contains("<ComposedChart")
        || text.contains("<ResponsiveLine")
        || text.contains("<Plot")
        || text.contains("<ReactECharts")
}
