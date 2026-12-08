//! Focused TypeScript/TSX/JS AST data-integrity checks across modern web visualization libraries:
//! Recharts, Observable Plot, Vega-Lite, `ECharts`, Chart.js, `TanStack` Table, Nivo, D3/SVG, Plotly, AG Grid.

use std::path::Path;
use std::sync::LazyLock;

use ast_grep_core::AstGrep;
use ast_grep_language::SupportLang;
use regex::Regex;

use crate::catalog::{BookCatalog, Tier};
use crate::ir::{FindingId, RuleSource};
use crate::report::{DefectRule, VisualDefect, dedup_defects};

#[expect(clippy::expect_used, reason = "compile-time constant regex")]
static TS_DOMAIN_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:domain\s*=\s*\{\s*\[|domain\s*:\s*\[|min\s*:\s*)(-?\d+(?:\.\d+)?)")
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

struct TsScanner<'a> {
    file: String,
    catalog: &'a BookCatalog,
    has_bar: bool,
    has_viz: bool,
    table_count: usize,
    has_source_note: bool,
    yaxis_lines: Vec<usize>,
    defects: Vec<VisualDefect>,
}

impl<'a> TsScanner<'a> {
    fn new(path: &Path, catalog: &'a BookCatalog) -> Self {
        Self {
            file: path.display().to_string(),
            catalog,
            has_bar: false,
            has_viz: false,
            table_count: 0,
            has_source_note: false,
            yaxis_lines: Vec::new(),
            defects: Vec::new(),
        }
    }

    fn push(
        &mut self,
        rule_id: FindingId,
        tier: Tier,
        line: usize,
        measured_and_fix: (String, &str),
    ) {
        let (measured, fix) = measured_and_fix;
        self.defects.push(VisualDefect::from_catalog(
            self.catalog,
            DefectRule {
                rule_id,
                tier,
                source: RuleSource::AstTs,
                fix,
            },
            format!("{}:{line}", self.file),
            measured,
        ));
    }

    fn inspect_node(&mut self, kind: &str, text: &str, line: usize) {
        match kind {
            "jsx_opening_element" | "jsx_self_closing_element" => {
                self.inspect_jsx_element(text, line);
            }
            "call_expression" => self.inspect_call(text),
            "pair" => self.inspect_pair(text, line),
            "string" | "jsx_text" => self.inspect_text(text, line),
            _ => {}
        }
    }

    fn inspect_call(&mut self, text: &str) {
        if text.contains("Plot.barY(") || text.contains("Plot.barX(") {
            self.has_bar = true;
            self.has_viz = true;
        } else if text.contains("useReactTable(") {
            self.table_count += 1;
        } else if text.contains("Plot.plot(")
            || text.contains("echarts.init(")
            || text.contains("new Chart(")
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
                FindingId::RainbowColorscale,
                Tier::Bad,
                line,
                (
                    format!("non-monotonic rainbow scale {}", text.trim()),
                    "Replace with a perceptually uniform palette (viridis, cividis, or Okabe-Ito).",
                ),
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
                    FindingId::DualAxis,
                    Tier::Wrong,
                    line,
                    (
                        "right-side secondary <YAxis> detected".to_string(),
                        "Use stacked small multiples or indexed values instead of dual y-axes.",
                    ),
                );
            }
        }
        if text.contains("<PieChart") || text.contains("<Pie") || text.contains("<ResponsivePie") {
            self.push(
                FindingId::PieChart,
                Tier::Bad,
                line,
                (
                    "pie chart component encodes values as angle/area".to_string(),
                    "Use a sorted horizontal bar or dot chart on a shared baseline.",
                ),
            );
        }
    }

    fn inspect_jsx_table_styles(&mut self, text: &str, line: usize) {
        if self.table_count == 0 {
            return;
        }
        if TS_VERTICAL_BORDER_RE.is_match(text) {
            self.push(
                FindingId::TableVerticalRules,
                Tier::Ugly,
                line,
                (
                    "vertical cell border class/style in table".to_string(),
                    "Remove vertical table gridlines and separate columns with horizontal padding.",
                ),
            );
        }
        if TS_ZEBRA_RE.is_match(text) {
            self.push(
                FindingId::TableZebraStriping,
                Tier::Ugly,
                line,
                (
                    "zebra/alternating row striping in table".to_string(),
                    "Drop zebra striping and use clean row spacing or subtle horizontal hairlines.",
                ),
            );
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
                FindingId::PieChart,
                Tier::Bad,
                line,
                (
                    "pie/doughnut series configuration".to_string(),
                    "Replace with a sorted horizontal bar or dot chart.",
                ),
            );
        }
        if text.contains("bar3D") || text.contains("scatter3D") || text.contains("is3D: true") {
            self.push(
                FindingId::ExtraDimensions,
                Tier::Wrong,
                line,
                (
                    "3D chart encoding distorts quantitative reading".to_string(),
                    "Switch to a 2D chart or faceted small multiples.",
                ),
            );
        }
        if text.starts_with("yAxis:") && text.contains('[') && text.matches('{').count() >= 2 {
            self.push(
                FindingId::DualAxis,
                Tier::Wrong,
                line,
                (
                    "multiple yAxis entries in chart config".to_string(),
                    "Split dual-axis series into stacked panels with aligned x-axes.",
                ),
            );
        }
        if text.starts_with("caption:") || text.starts_with("source:") {
            self.has_source_note = true;
        }
    }

    fn check_bar_lines(&mut self, source: &str) {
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
                    FindingId::NonZeroBaseline,
                    Tier::Wrong,
                    line,
                    (
                        format!("bar chart domain starts at {lo} instead of 0"),
                        "Set bar chart domain/min to 0, or switch to a dot/line plot.",
                    ),
                );
            }
            if line_text.contains("beginAtZero: false") {
                self.push(
                    FindingId::NonZeroBaseline,
                    Tier::Wrong,
                    line,
                    (
                        "Chart.js bar chart disables beginAtZero".to_string(),
                        "Set beginAtZero: true for bar charts.",
                    ),
                );
            }
            if is_ts_log_scale(line_text) {
                self.push(
                    FindingId::LogScaleBars,
                    Tier::Wrong,
                    line,
                    (
                        "bar chart drawn on logarithmic scale".to_string(),
                        "Switch to a dot/scatter plot when using logarithmic scales.",
                    ),
                );
            }
        }
    }
}

/// Analyzes TypeScript/TSX/JSX/JS visualization source with `ast-grep` for data-integrity defects.
pub(crate) fn analyze_typescript_source(
    path: &Path,
    source: &str,
    catalog: &BookCatalog,
) -> Vec<VisualDefect> {
    let lang = match path.extension().and_then(|e| e.to_str()) {
        Some("tsx") => SupportLang::Tsx,
        Some("ts") => SupportLang::TypeScript,
        _ => SupportLang::JavaScript,
    };
    let grep = AstGrep::new(source, lang);
    let root = grep.root();
    let mut scanner = TsScanner::new(path, catalog);

    for node in root.dfs() {
        let kind = node.kind();
        let text = node.text();
        let line = node.start_pos().line() + 1;
        scanner.inspect_node(&kind, &text, line);
    }

    if scanner.yaxis_lines.len() >= 2 {
        let line = scanner.yaxis_lines[1];
        let count = scanner.yaxis_lines.len();
        scanner.push(
            FindingId::DualAxis,
            Tier::Wrong,
            line,
            (
                format!("{count} <YAxis> elements in one chart"),
                "Replace dual y-axes with stacked small-multiple panels.",
            ),
        );
    }

    if scanner.has_bar {
        scanner.check_bar_lines(source);
    }

    if (scanner.has_viz || scanner.table_count > 0) && !scanner.has_source_note {
        scanner.push(
            FindingId::MissingSource,
            Tier::Ugly,
            1,
            (
                "no source note or figcaption found in component".to_string(),
                "Add a <figcaption> or source note naming dataset and period.",
            ),
        );
    }

    dedup_defects(scanner.defects)
}

fn is_ts_log_scale(line_text: &str) -> bool {
    line_text.contains("scale=\"log\"")
        || line_text.contains("scale='log'")
        || line_text.contains("type: 'logarithmic'")
        || line_text.contains("type: \"logarithmic\"")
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
