//! TypeScript/TSX/JS tree-sitter frontend lowering source files into typed [`AstFacts`].
//! Covers Recharts, Observable Plot, Vega-Lite, `ECharts`, `uPlot`, Chart.js, `TanStack` Table,
//! Nivo, D3/SVG, Plotly, and AG Grid.
//!
//! Axis checks are scoped to one chart: a Recharts chart element and the axes inside it, or
//! the configuration object that holds a bar series (`ECharts`, Chart.js, Observable Plot,
//! `uPlot`, Nivo). Plotly calls are read trace by trace in [`inspect_plotly`].

use std::path::Path;
use std::sync::LazyLock;

use ast_grep_core::AstGrep;
use ast_grep_language::SupportLang;
use regex::Regex;

use crate::facts::{AstFacts, AstLang, AstSignal, AstSignalKind, is_source_label};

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

const VIZ_ELEMENTS: &[&str] = &[
    "BarChart",
    "LineChart",
    "AreaChart",
    "ScatterChart",
    "ComposedChart",
    "PieChart",
    "RadarChart",
    "ResponsiveBar",
    "ResponsiveLine",
    "ResponsivePie",
    "Plot",
    "ReactECharts",
];
const VIZ_CALLS: &[&str] = &[
    "Plot.plot",
    "Plot.barY",
    "Plot.barX",
    "echarts.init",
    "Plotly.newPlot",
    "Plotly.react",
    "Chart",
    "uPlot",
    "d3.select",
];
const THREE_D_TYPES: &[&str] = &["scatter3d", "surface", "mesh3d", "bar3d", "line3d"];
const LOG_TYPES: &[&str] = &["log", "logarithmic", "symlog"];

/// Which axis carries a bar chart's values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ValueAxis {
    X,
    Y,
}

impl ValueAxis {
    /// Config keys that name this axis across `ECharts`, Chart.js, Observable Plot, `uPlot`
    /// and Nivo.
    fn keys(self) -> &'static [&'static str] {
        match self {
            Self::Y => &["y", "yAxis", "yaxis", "y1", "valueScale"],
            Self::X => &["x", "xAxis", "xaxis", "x1", "valueScale"],
        }
    }
}

fn key_text(pair: &Node<'_>) -> Option<String> {
    pair.field("key")
        .map(|k| k.text().trim_matches(['\'', '"', '`']).to_owned())
}

fn string_text(node: &Node<'_>) -> Option<String> {
    matches!(node.kind().as_ref(), "string" | "template_string")
        .then(|| node.text().trim_matches(['\'', '"', '`']).to_owned())
}

fn number_text(node: &Node<'_>) -> Option<f64> {
    match node.kind().as_ref() {
        "number" => node.text().replace('_', "").parse().ok(),
        "unary_expression" => node.text().replace(' ', "").parse().ok(),
        _ => None,
    }
}

fn named_children<'a>(node: &Node<'a>) -> impl Iterator<Item = Node<'a>> {
    node.children()
        .filter(|n| n.is_named() && n.kind() != "comment")
        .collect::<Vec<_>>()
        .into_iter()
}

/// First number of an array literal, looking through a JSX `{...}` expression wrapper.
fn array_start(node: &Node<'_>) -> Option<f64> {
    let array = if node.kind() == "jsx_expression" {
        named_children(node).next()?
    } else {
        node.clone()
    };
    (array.kind() == "array")
        .then(|| named_children(&array).next())
        .flatten()
        .and_then(|first| number_text(&first))
}

/// Callee text of a call or `new` expression (`Plot.barY`, `Chart`).
fn callee(node: &Node<'_>) -> Option<String> {
    let field = if node.kind() == "new_expression" {
        "constructor"
    } else {
        "function"
    };
    node.field(field).map(|f| f.text().to_string())
}

fn jsx_name(element: &Node<'_>) -> Option<String> {
    element.field("name").map(|n| n.text().to_string())
}

/// Attributes of a JSX opening or self-closing element as `(name, value)` pairs.
fn jsx_attributes<'a>(element: &Node<'a>) -> Vec<(String, Option<Node<'a>>)> {
    element
        .children()
        .filter(|n| n.kind() == "jsx_attribute")
        .filter_map(|attr| {
            let mut parts = named_children(&attr);
            let name = parts.next()?.text().to_string();
            Some((name, parts.next()))
        })
        .collect()
}

fn jsx_attr<'a>(element: &Node<'a>, name: &str) -> Option<Node<'a>> {
    jsx_attributes(element)
        .into_iter()
        .find(|(n, _)| n == name)
        .and_then(|(_, v)| v)
}

fn attr_string(value: &Node<'_>) -> Option<String> {
    string_text(value).or_else(|| {
        (value.kind() == "jsx_expression")
            .then(|| named_children(value).next())
            .flatten()
            .and_then(|inner| string_text(&inner))
    })
}

struct TsLowerer {
    has_viz: bool,
    table_count: usize,
    has_source_note: bool,
    signals: Vec<AstSignal>,
}

impl TsLowerer {
    fn push(&mut self, line: usize, kind: AstSignalKind) {
        self.signals.push(AstSignal { line, kind });
    }

    fn non_zero(&mut self, line: usize, lo: f64) {
        self.push(
            line,
            AstSignalKind::NonZeroBaseline {
                measured: format!("bar chart domain starts at {lo} instead of 0"),
                fix: "Set bar chart domain/min to 0, or switch to a dot/line plot.",
            },
        );
    }

    fn log_bars(&mut self, line: usize) {
        self.push(
            line,
            AstSignalKind::LogScaleBars {
                measured: "bar chart drawn on logarithmic scale",
                fix: "Switch to a dot/scatter plot when using logarithmic scales.",
            },
        );
    }

    fn inspect_call(&mut self, node: &Node<'_>) {
        let Some(name) = callee(node) else { return };
        if name == "useReactTable" {
            self.table_count += 1;
        } else if VIZ_CALLS.contains(&name.as_str()) {
            self.has_viz = true;
        }
    }

    fn inspect_text(&mut self, node: &Node<'_>) {
        let text = node.text();
        if is_source_label(&text.to_ascii_lowercase()) {
            self.has_source_note = true;
        }
        if TS_RAINBOW_RE.is_match(&text) {
            self.push(
                node.start_pos().line() + 1,
                AstSignalKind::RainbowColorscale {
                    token: text.trim().to_string(),
                    fix: "Replace with a perceptually uniform palette (viridis, cividis, or Okabe-Ito).",
                },
            );
        }
    }

    fn inspect_jsx_element(&mut self, element: &Node<'_>) {
        let Some(name) = jsx_name(element) else {
            return;
        };
        let line = element.start_pos().line() + 1;
        if VIZ_ELEMENTS.contains(&name.as_str()) {
            self.has_viz = true;
        }
        if matches!(name.as_str(), "table" | "AgGridReact" | "DataTable") {
            self.table_count += 1;
        }
        if matches!(name.as_str(), "figcaption" | "caption" | "footer") {
            self.has_source_note = true;
        }
        let inside_pie_chart = element
            .ancestors()
            .filter(|a| a.kind() == "jsx_element")
            .filter_map(|a| a.children().find(|c| c.kind() == "jsx_opening_element"))
            .any(|o| jsx_name(&o).as_deref() == Some("PieChart"));
        if matches!(name.as_str(), "PieChart" | "ResponsivePie")
            || (name == "Pie" && !inside_pie_chart)
        {
            self.push(
                line,
                AstSignalKind::PieChart {
                    measured: "pie chart component encodes values as angle/area",
                    fix: "Use a sorted horizontal bar or dot chart on a shared baseline.",
                },
            );
        }
        if self.table_count > 0 {
            let text = element.text();
            if TS_VERTICAL_BORDER_RE.is_match(&text) {
                self.push(line, AstSignalKind::TableVerticalRules);
            }
            if TS_ZEBRA_RE.is_match(&text) {
                self.push(line, AstSignalKind::TableZebraStriping);
            }
        }
    }

    /// Axes inside one Recharts chart element: two `<YAxis>` mean a dual axis; on a bar chart
    /// the value axis must keep zero and a linear scale.
    fn inspect_recharts_chart(&mut self, chart: &Node<'_>) {
        let Some(opening) = chart.children().find(|c| c.kind() == "jsx_opening_element") else {
            return;
        };
        let name = jsx_name(&opening).unwrap_or_default();
        if !name.ends_with("Chart") {
            return;
        }
        let elements: Vec<Node<'_>> = chart
            .dfs()
            .filter(|n| {
                matches!(
                    n.kind().as_ref(),
                    "jsx_opening_element" | "jsx_self_closing_element"
                )
            })
            .filter(|n| owning_chart(n).is_some_and(|c| c.range() == chart.range()))
            .collect();
        let named = |wanted: &str| {
            elements
                .iter()
                .filter(|e| jsx_name(e).as_deref() == Some(wanted))
                .cloned()
                .collect::<Vec<_>>()
        };
        let y_axes = named("YAxis");
        if y_axes.len() >= 2 {
            self.push(
                y_axes[1].start_pos().line() + 1,
                AstSignalKind::DualAxis {
                    measured: format!("{} <YAxis> elements in one chart", y_axes.len()),
                    fix: "Replace dual y-axes with stacked small-multiple panels.",
                },
            );
        }
        let has_bars = name == "BarChart" || !named("Bar").is_empty();
        if !has_bars {
            return;
        }
        let horizontal = jsx_attr(&opening, "layout")
            .and_then(|v| attr_string(&v))
            .is_some_and(|l| l == "vertical");
        let value_axes = if horizontal { named("XAxis") } else { y_axes };
        for axis in value_axes {
            let line = axis.start_pos().line() + 1;
            if let Some(lo) = jsx_attr(&axis, "domain").and_then(|v| array_start(&v))
                && lo > 0.0
            {
                self.non_zero(line, lo);
            }
            if jsx_attr(&axis, "scale")
                .and_then(|v| attr_string(&v))
                .is_some_and(|s| LOG_TYPES.contains(&s.as_str()))
            {
                self.log_bars(line);
            }
        }
    }

    fn inspect_pair(&mut self, pair: &Node<'_>) {
        let (Some(key), Some(value)) = (key_text(pair), pair.field("value")) else {
            return;
        };
        let line = pair.start_pos().line() + 1;
        let value_str = string_text(&value).map(|v| v.to_ascii_lowercase());
        if key == "type" {
            match value_str.as_deref() {
                Some("bar") => self.has_viz = true,
                Some("pie" | "doughnut") => self.push(
                    line,
                    AstSignalKind::PieChart {
                        measured: "pie/doughnut series configuration",
                        fix: "Replace with a sorted horizontal bar or dot chart.",
                    },
                ),
                Some(t) if THREE_D_TYPES.contains(&t) => self.three_d(line),
                _ => {}
            }
        }
        if key == "is3D" && value.kind() == "true" {
            self.three_d(line);
        }
        let dual = match key.as_str() {
            "yAxis" => object_children(&value).len() >= 2,
            "yaxis2" => true,
            "axes" => {
                let axes = object_children(&value);
                axes.len() >= 3
                    && axes
                        .iter()
                        .any(|a| property(a, "side").and_then(|s| number_text(&s)) == Some(1.0))
            }
            _ => false,
        };
        if dual {
            self.push(
                line,
                AstSignalKind::DualAxis {
                    measured: "multiple y-axis entries in chart config".to_string(),
                    fix: "Split dual-axis series into stacked panels with aligned x-axes.",
                },
            );
        }
        if matches!(key.as_str(), "caption" | "source") {
            self.has_source_note = true;
        }
    }

    fn three_d(&mut self, line: usize) {
        self.push(
            line,
            AstSignalKind::ExtraDimensions {
                measured: "3D chart encoding distorts quantitative reading",
                fix: "Switch to a 2D chart or faceted small multiples.",
            },
        );
    }

    /// Value-axis settings inside the configuration object that holds a bar series.
    fn inspect_bar_config(&mut self, root: &Node<'_>, axis: ValueAxis) {
        for pair in root.dfs().filter(|n| n.kind() == "pair") {
            if !key_text(&pair).is_some_and(|k| axis.keys().contains(&k.as_str())) {
                continue;
            }
            let Some(value) = pair.field("value") else {
                continue;
            };
            let configs: Vec<Node<'_>> = match value.kind().as_ref() {
                "object" => vec![value],
                "array" => named_children(&value)
                    .filter(|n| n.kind() == "object")
                    .collect(),
                _ => continue,
            };
            for config in configs {
                for setting in named_children(&config).filter(|n| n.kind() == "pair") {
                    self.inspect_axis_setting(&setting);
                }
            }
        }
    }

    fn inspect_axis_setting(&mut self, setting: &Node<'_>) {
        let (Some(key), Some(value)) = (key_text(setting), setting.field("value")) else {
            return;
        };
        let line = setting.start_pos().line() + 1;
        match key.as_str() {
            "min" => {
                if let Some(lo) = number_text(&value)
                    && lo > 0.0
                {
                    self.non_zero(line, lo);
                }
            }
            "domain" | "range" => {
                if let Some(lo) = array_start(&value)
                    && lo > 0.0
                {
                    self.non_zero(line, lo);
                }
            }
            "beginAtZero" if value.kind() == "false" => self.push(
                line,
                AstSignalKind::NonZeroBaseline {
                    measured: "Chart.js bar chart disables beginAtZero".to_string(),
                    fix: "Set beginAtZero: true for bar charts.",
                },
            ),
            "type" | "scale"
                if string_text(&value).is_some_and(|t| LOG_TYPES.contains(&t.as_str())) =>
            {
                self.log_bars(line);
            }
            "distr" if number_text(&value) == Some(3.0) => self.log_bars(line),
            _ => {}
        }
    }
}

/// Array elements that are object literals (`yAxis: [{...}, {...}]`).
fn object_children<'a>(node: &Node<'a>) -> Vec<Node<'a>> {
    if node.kind() == "array" {
        named_children(node)
            .filter(|n| n.kind() == "object")
            .collect()
    } else {
        Vec::new()
    }
}

/// The nearest enclosing Recharts chart element (`<BarChart>`, `<LineChart>`, ...).
fn owning_chart<'a>(node: &Node<'a>) -> Option<Node<'a>> {
    node.ancestors().find(|a| {
        a.kind() == "jsx_element"
            && a.children()
                .find(|c| c.kind() == "jsx_opening_element")
                .and_then(|o| jsx_name(&o))
                .is_some_and(|n| n.ends_with("Chart"))
    })
}

/// Bar series markers outside Plotly calls, with the axis that carries their values.
fn bar_marker(node: &Node<'_>) -> Option<ValueAxis> {
    match node.kind().as_ref() {
        "call_expression" => match callee(node)?.as_str() {
            "Plot.barY" | "uPlot.paths.bars" => Some(ValueAxis::Y),
            "Plot.barX" => Some(ValueAxis::X),
            _ => None,
        },
        "pair" => {
            let is_bar = key_text(node).as_deref() == Some("type")
                && node
                    .field("value")
                    .and_then(|v| string_text(&v))
                    .is_some_and(|v| v == "bar");
            is_bar.then_some(ValueAxis::Y)
        }
        "jsx_self_closing_element" | "jsx_opening_element"
            if jsx_name(node).as_deref() == Some("ResponsiveBar") =>
        {
            let horizontal = jsx_attr(node, "layout")
                .and_then(|v| attr_string(&v))
                .is_some_and(|l| l == "horizontal");
            Some(if horizontal {
                ValueAxis::X
            } else {
                ValueAxis::Y
            })
        }
        _ => None,
    }
}

/// The configuration a bar marker belongs to: its outermost enclosing object literal, or the
/// JSX element itself for Nivo.
fn bar_config_root<'a>(marker: &Node<'a>) -> Option<Node<'a>> {
    if marker.kind().starts_with("jsx_") {
        return Some(marker.clone());
    }
    marker.ancestors().filter(|a| a.kind() == "object").last()
}

/// Horizontal-bar switches stored in the config itself (Chart.js `indexAxis`, `ECharts`
/// category y axis).
fn config_is_horizontal(root: &Node<'_>) -> bool {
    root.dfs().filter(|n| n.kind() == "pair").any(|pair| {
        let key = key_text(&pair);
        let value = pair.field("value");
        (key.as_deref() == Some("indexAxis")
            && value.and_then(|v| string_text(&v)).as_deref() == Some("y"))
            || (key.as_deref() == Some("yAxis")
                && pair.field("value").is_some_and(|v| {
                    v.kind() == "object" && literal(&v, "type").as_deref() == Some("category")
                }))
    })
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
    let mut lowerer = TsLowerer {
        has_viz: false,
        table_count: 0,
        has_source_note: false,
        signals: Vec::new(),
    };
    let mut configs: Vec<(Node<'_>, ValueAxis)> = Vec::new();

    for node in root.dfs() {
        if plotly_call(&node) {
            inspect_plotly(&node, &mut lowerer);
            lowerer.has_viz = true;
        }
        match node.kind().as_ref() {
            "jsx_opening_element" | "jsx_self_closing_element" => {
                lowerer.inspect_jsx_element(&node);
            }
            "jsx_element" => lowerer.inspect_recharts_chart(&node),
            "call_expression" | "new_expression" => lowerer.inspect_call(&node),
            "pair" => lowerer.inspect_pair(&node),
            "string" | "template_string" | "jsx_text" => lowerer.inspect_text(&node),
            _ => {}
        }
        let in_plotly = node.ancestors().any(|a| plotly_call(&a));
        if !in_plotly
            && let Some(axis) = bar_marker(&node)
            && let Some(config) = bar_config_root(&node)
            && !configs.iter().any(|(c, _)| c.range() == config.range())
        {
            let axis = if config_is_horizontal(&config) {
                ValueAxis::X
            } else {
                axis
            };
            configs.push((config, axis));
        }
    }
    for (config, axis) in &configs {
        lowerer.inspect_bar_config(config, *axis);
    }

    AstFacts {
        file: path.display().to_string(),
        lang: AstLang::TypeScript,
        has_viz_or_table: lowerer.has_viz || lowerer.table_count > 0,
        has_source_note: lowerer.has_source_note,
        signals: lowerer.signals,
    }
}
