//! Thin TypeScript/TSX/JS tree-sitter frontend lowering source files into typed [`AstFacts`].
//! Covers Recharts, Observable Plot, Vega-Lite, `ECharts`, `uPlot`, Chart.js, `TanStack` Table,
//! Nivo, D3/SVG, Plotly, and AG Grid.

use std::path::Path;
use std::sync::LazyLock;

use ast_grep_core::AstGrep;
use ast_grep_language::SupportLang;
use regex::Regex;

use crate::facts::{AstFacts, AstLang, AstSignal, AstSignalKind};

#[expect(clippy::expect_used, reason = "compile-time constant regex")]
static TS_DOMAIN_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:domain\s*=\s*\{\s*\[|domain\s*:\s*\[|range\s*:\s*\[|min\s*:\s*)(-?\d+(?:\.\d+)?)",
    )
    .expect("valid regex")
});

#[expect(clippy::expect_used, reason = "compile-time constant regex")]
static TS_RAINBOW_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)(?:['"](?:rainbow|jet|hsv|turbo|spectral)['"]|interpolateRainbow|interpolateSinebow)"#,
    )
    .expect("valid regex")
});

#[expect(clippy::expect_used, reason = "compile-time constant regex")]
static TS_VERTICAL_BORDER_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:border-r|border-l|border-x|borderLeft|borderRight)").expect("valid regex")
});

#[expect(clippy::expect_used, reason = "compile-time constant regex")]
static TS_ZEBRA_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:even:bg-|odd:bg-|zebra|striped)").expect("valid regex"));

type Node<'a> = ast_grep_core::Node<'a, ast_grep_core::tree_sitter::StrDoc<SupportLang>>;

fn property<'a>(object: &Node<'a>, key: &str) -> Option<Node<'a>> {
    object
        .children()
        .filter(|n| n.kind() == "pair")
        .find(|n| {
            n.field("key")
                .is_some_and(|k| k.text().trim_matches(['\'', '"']) == key)
        })?
        .field("value")
}

fn literal(object: &Node<'_>, key: &str) -> Option<String> {
    property(object, key)
        .filter(|n| n.kind() == "string")
        .map(|v| v.text().trim_matches(['\'', '"']).to_owned())
}

fn plotly_call(node: &Node<'_>) -> bool {
    node.kind() == "call_expression"
        && node
            .field("function")
            .is_some_and(|f| matches!(f.text().as_ref(), "Plotly.newPlot" | "Plotly.react"))
}

fn inspect_plotly(node: &Node<'_>, lowerer: &mut TsLowerer) {
    let Some(args) = node.field("arguments") else {
        return;
    };
    let mut values = args
        .children()
        .filter(|n| n.is_named() && n.kind() != "comment");
    let (Some(data), Some(layout)) = (values.nth(1), values.next()) else {
        return;
    };
    let mut visited = std::collections::BTreeSet::new();
    for trace in data.children().filter(|n| n.kind() == "object") {
        if literal(&trace, "type").as_deref() != Some("bar") {
            continue;
        }
        let axis = if literal(&trace, "orientation").as_deref() == Some("h") {
            "x"
        } else {
            "y"
        };
        let key = format!("{axis}axis");
        let suffix = literal(&trace, &key).unwrap_or_default();
        let key = format!("{key}{}", suffix.strip_prefix(axis).unwrap_or_default());
        if !visited.insert(key.clone()) {
            continue;
        }
        let Some(axis) = property(&layout, &key) else {
            continue;
        };
        if let Some(range) = property(&axis, "range")
            && range.kind() == "array"
            && let Some(start) = range
                .children()
                .find(|n| n.is_named() && n.kind() != "comment")
            && let Ok(lo) = start.text().parse::<f64>()
            && lo > 0.0
        {
            lowerer.push(
                start.start_pos().line() + 1,
                AstSignalKind::NonZeroBaseline {
                    measured: format!("bar chart {key} starts at {lo} instead of 0"),
                    fix: "Include zero on the value axis or switch to a dot chart.",
                },
            );
        }
        if literal(&axis, "type").as_deref() == Some("log") {
            lowerer.push(
                axis.start_pos().line() + 1,
                AstSignalKind::LogScaleBars {
                    measured: "bar chart drawn on logarithmic scale",
                    fix: "Switch to a dot/scatter plot when using logarithmic scales.",
                },
            );
        }
    }
}

struct TsLowerer {
    has_bar: bool,
    has_viz: bool,
    table_count: usize,
    has_source_note: bool,
    yaxis_lines: Vec<usize>,
    signals: Vec<AstSignal>,
}

impl TsLowerer {
    const fn new() -> Self {
        Self {
            has_bar: false,
            has_viz: false,
            table_count: 0,
            has_source_note: false,
            yaxis_lines: Vec::new(),
            signals: Vec::new(),
        }
    }

    fn push(&mut self, line: usize, kind: AstSignalKind) {
        self.signals.push(AstSignal { line, kind });
    }

    fn inspect_node(&mut self, kind: &str, text: &str, line: usize) {
        match kind {
            "jsx_opening_element" | "jsx_self_closing_element" => {
                self.inspect_jsx_element(text, line);
            }
            "call_expression" | "new_expression" => self.inspect_call(text),
            "pair" => self.inspect_pair(text, line),
            "string" | "jsx_text" => self.inspect_text(text, line),
            _ => {}
        }
    }

    fn inspect_call(&mut self, text: &str) {
        if text.contains("Plot.barY(")
            || text.contains("Plot.barX(")
            || text.contains("uPlot.paths.bars(")
        {
            self.has_bar = true;
            self.has_viz = true;
        } else if text.contains("useReactTable(") {
            self.table_count += 1;
        } else if text.contains("Plot.plot(")
            || text.contains("echarts.init(")
            || text.contains("Plotly.newPlot(")
            || text.contains("Plotly.react(")
            || text.contains("new Chart(")
            || text.contains("new uPlot(")
            || text.contains("d3.select(")
        {
            self.has_viz = true;
        }
    }

    fn inspect_text(&mut self, text: &str, line: usize) {
        let lower = text.to_ascii_lowercase();
        if lower.contains("source:") || lower.contains("data:") {
            self.has_source_note = true;
        }
        if TS_RAINBOW_RE.is_match(text) {
            self.push(
                line,
                AstSignalKind::RainbowColorscale {
                    token: text.trim().to_string(),
                    fix: "Replace with a perceptually uniform palette (viridis, cividis, or Okabe-Ito).",
                },
            );
        }
    }

    fn inspect_jsx_element(&mut self, text: &str, line: usize) {
        if is_jsx_bar(text) {
            self.has_bar = true;
            self.has_viz = true;
        } else if is_jsx_viz(text) {
            self.has_viz = true;
        }
        if text.contains("<table") || text.contains("<AgGridReact") || text.contains("<DataTable") {
            self.table_count += 1;
        }
        if text.contains("<figcaption") || text.contains("<caption") || text.contains("<footer") {
            self.has_source_note = true;
        }
        self.inspect_jsx_axes_and_marks(text, line);
        self.inspect_jsx_table_styles(text, line);
    }

    fn inspect_jsx_axes_and_marks(&mut self, text: &str, line: usize) {
        if text.contains("<YAxis") {
            self.yaxis_lines.push(line);
            if text.contains("orientation=\"right\"") || text.contains("orientation='right'") {
                self.push(
                    line,
                    AstSignalKind::DualAxis {
                        measured: "right-side secondary <YAxis> detected".to_string(),
                        fix: "Use stacked small multiples or indexed values instead of dual y-axes.",
                    },
                );
            }
        }
        if text.contains("<PieChart") || text.contains("<Pie") || text.contains("<ResponsivePie") {
            self.push(
                line,
                AstSignalKind::PieChart {
                    measured: "pie chart component encodes values as angle/area",
                    fix: "Use a sorted horizontal bar or dot chart on a shared baseline.",
                },
            );
        }
    }

    fn inspect_jsx_table_styles(&mut self, text: &str, line: usize) {
        if self.table_count == 0 {
            return;
        }
        if TS_VERTICAL_BORDER_RE.is_match(text) {
            self.push(line, AstSignalKind::TableVerticalRules);
        }
        if TS_ZEBRA_RE.is_match(text) {
            self.push(line, AstSignalKind::TableZebraStriping);
        }
    }

    fn inspect_pair(&mut self, text: &str, line: usize) {
        let is_type = text.contains("type:") || text.contains("type :");
        if is_type && (text.contains("'bar'") || text.contains("\"bar\"")) {
            self.has_bar = true;
            self.has_viz = true;
        }
        if is_type
            && (text.contains("'pie'")
                || text.contains("\"pie\"")
                || text.contains("'doughnut'")
                || text.contains("\"doughnut\""))
        {
            self.push(
                line,
                AstSignalKind::PieChart {
                    measured: "pie/doughnut series configuration",
                    fix: "Replace with a sorted horizontal bar or dot chart.",
                },
            );
        }
        let lower = text.to_ascii_lowercase();
        let is_plotly_3d = is_type
            && (lower.contains("'scatter3d'")
                || lower.contains("\"scatter3d\"")
                || lower.contains("'surface'")
                || lower.contains("\"surface\"")
                || lower.contains("'mesh3d'")
                || lower.contains("\"mesh3d\"")
                || lower.contains("'bar3d'")
                || lower.contains("\"bar3d\""));
        if is_plotly_3d
            || text.contains("bar3D")
            || text.contains("scatter3D")
            || text.contains("is3D: true")
        {
            self.push(
                line,
                AstSignalKind::ExtraDimensions {
                    measured: "3D chart encoding distorts quantitative reading",
                    fix: "Switch to a 2D chart or faceted small multiples.",
                },
            );
        }
        if (text.starts_with("yAxis:") && text.contains('[') && text.matches('{').count() >= 2)
            || text.starts_with("yaxis2:")
            || text.starts_with("yaxis2 :")
            || (text.starts_with("axes:")
                && text.contains('[')
                && text.matches('{').count() >= 3
                && (text.contains("side: 1") || text.contains("side:1")))
        {
            self.push(
                line,
                AstSignalKind::DualAxis {
                    measured: "multiple y-axis entries in chart config".to_string(),
                    fix: "Split dual-axis series into stacked panels with aligned x-axes.",
                },
            );
        }
        if text.starts_with("caption:") || text.starts_with("source:") {
            self.has_source_note = true;
        }
    }

    fn inspect_bar_lines(&mut self, source: &str) {
        for (idx, line_text) in source.lines().enumerate() {
            let trimmed = line_text.trim_start();
            if trimmed.starts_with("//") || trimmed.starts_with('*') || trimmed.starts_with("/*") {
                continue;
            }
            let line = idx + 1;
            if let Some(caps) = TS_DOMAIN_RE.captures(line_text)
                && let Ok(lo) = caps[1].parse::<f64>()
                && lo > 0.0
            {
                self.push(
                    line,
                    AstSignalKind::NonZeroBaseline {
                        measured: format!("bar chart domain starts at {lo} instead of 0"),
                        fix: "Set bar chart domain/min to 0, or switch to a dot/line plot.",
                    },
                );
            }
            if line_text.contains("beginAtZero: false") {
                self.push(
                    line,
                    AstSignalKind::NonZeroBaseline {
                        measured: "Chart.js bar chart disables beginAtZero".to_string(),
                        fix: "Set beginAtZero: true for bar charts.",
                    },
                );
            }
            if is_ts_log_scale(line_text) {
                self.push(
                    line,
                    AstSignalKind::LogScaleBars {
                        measured: "bar chart drawn on logarithmic scale",
                        fix: "Switch to a dot/scatter plot when using logarithmic scales.",
                    },
                );
            }
        }
    }
}

/// Lowers TypeScript/TSX/JSX/JS visualization source into backend-neutral [`AstFacts`].
pub(crate) fn lower_typescript_source(path: &Path, source: &str) -> AstFacts {
    let lang = match path.extension().and_then(|e| e.to_str()) {
        Some("tsx") => SupportLang::Tsx,
        Some("ts") => SupportLang::TypeScript,
        _ => SupportLang::JavaScript,
    };
    let grep = AstGrep::new(source, lang);
    let root = grep.root();
    let mut lowerer = TsLowerer::new();

    for node in root.dfs() {
        let kind = node.kind();
        let text = node.text();
        let line = node.start_pos().line() + 1;
        if plotly_call(&node) {
            inspect_plotly(&node, &mut lowerer);
        }
        let prior = lowerer.has_bar;
        lowerer.inspect_node(&kind, &text, line);
        if kind == "pair" && !prior && lowerer.has_bar && node.ancestors().any(|n| plotly_call(&n))
        {
            lowerer.has_bar = false;
        }
    }

    if lowerer.yaxis_lines.len() >= 2 {
        let line = lowerer.yaxis_lines[1];
        let count = lowerer.yaxis_lines.len();
        lowerer.push(
            line,
            AstSignalKind::DualAxis {
                measured: format!("{count} <YAxis> elements in one chart"),
                fix: "Replace dual y-axes with stacked small-multiple panels.",
            },
        );
    }

    if lowerer.has_bar {
        lowerer.inspect_bar_lines(source);
    }

    AstFacts {
        file: path.display().to_string(),
        lang: AstLang::TypeScript,
        has_viz_or_table: lowerer.has_viz || lowerer.table_count > 0,
        has_source_note: lowerer.has_source_note,
        signals: lowerer.signals,
    }
}

fn is_ts_log_scale(line_text: &str) -> bool {
    line_text.contains("scale=\"log\"")
        || line_text.contains("scale='log'")
        || line_text.contains("type: 'log'")
        || line_text.contains("type: \"log\"")
        || line_text.contains("type: 'logarithmic'")
        || line_text.contains("type: \"logarithmic\"")
        || line_text.contains("distr: 3")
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
