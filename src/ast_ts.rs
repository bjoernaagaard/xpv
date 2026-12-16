//! TypeScript/TSX/JS tree-sitter frontend lowering source files into typed [`AstFacts`].
//! Covers Recharts, Observable Plot, Vega-Lite, `ECharts`, `uPlot`, Chart.js, `TanStack` Table,
//! Nivo, D3/SVG, Plotly, and AG Grid.
//!
//! Axis checks are scoped to one chart: a Recharts chart element and the axes inside it, or
//! the configuration object that holds a bar series (`ECharts`, Chart.js, Observable Plot,
//! `uPlot`, Nivo). Plotly calls are read trace by trace in [`inspect_plotly`].

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::LazyLock;

use ast_grep_core::{AstGrep, Language};
use ast_grep_language::SupportLang;
use regex::Regex;

use crate::facts::{AstFacts, AstLang, AstSignal, AstSignalKind, ValueAxis};

static TS_RAINBOW_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^(?:rainbow|jet|hsv|turbo|nipy_spectral)$|interpolateRainbow|interpolateSinebow",
    )
    .expect("rainbow scale regex")
});

static TS_VERTICAL_BORDER_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:border-r|border-l|border-x|borderLeft|borderRight)").expect("valid regex")
});

static TS_ZEBRA_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:even:bg-|odd:bg-|zebra|striped)").expect("valid regex"));

type Node<'a> = ast_grep_core::Node<'a, ast_grep_core::tree_sitter::StrDoc<SupportLang>>;

fn property<'a>(object: &Node<'a>, key: &str) -> Option<Node<'a>> {
    object
        .named_children()
        .find(|pair| pair.kind() == "pair" && key_text(pair).as_deref() == Some(key))?
        .field("value")
}

fn string_property(object: &Node<'_>, key: &str) -> Option<String> {
    string_text(&property(object, key)?)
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
    let mut values = args.named_children().filter(|n| !n.is_extra());
    let (Some(data), Some(layout)) = (values.nth(1), values.next()) else {
        return;
    };
    let mut visited = BTreeSet::new();
    for trace in data.named_children().filter(|n| n.kind() == "object") {
        if string_property(&trace, "type").as_deref() != Some("bar") {
            continue;
        }
        let axis = if string_property(&trace, "orientation").as_deref() == Some("h") {
            "x"
        } else {
            "y"
        };
        let key = format!("{axis}axis");
        let suffix = string_property(&trace, &key).unwrap_or_default();
        let key = format!("{key}{}", suffix.strip_prefix(axis).unwrap_or_default());
        let Some(axis) = property(&layout, &key) else {
            continue;
        };
        if !visited.insert(axis.node_id()) {
            continue;
        }
        if let Some(range) = property(&axis, "range")
            && range.kind() == "array"
            && let Some(start) = range.named_children().find(|n| !n.is_extra())
            && let Some(lo) = number_text(&start)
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
        if string_property(&axis, "type").as_deref() == Some("log") {
            lowerer.log_bars(axis.start_pos().line() + 1);
        }
    }
}

const TABLE_ELEMENTS: &[&str] = &["table", "AgGridReact", "DataTable"];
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
const THREE_D_TYPES: &[&str] = &["scatter3d", "surface", "mesh3d", "bar3d", "line3d", "globe"];
const THREE_D_KEYS: &[&str] = &["grid3D", "xAxis3D", "yAxis3D", "zAxis3D", "globe"];
const LOG_TYPES: &[&str] = &["log", "logarithmic", "symlog"];

fn key_text<'a>(pair: &Node<'a>) -> Option<Cow<'a, str>> {
    let key = pair.field("key")?;
    Some(string_text(&key).map_or_else(|| key.text(), Cow::Owned))
}

fn string_text(node: &Node<'_>) -> Option<String> {
    matches!(node.kind().as_ref(), "string" | "template_string")
        .then(|| node.text().trim_matches(['\'', '"', '`']).to_owned())
}

fn number_text(node: &Node<'_>) -> Option<f64> {
    match node.kind().as_ref() {
        "number" | "unary_expression" => node
            .text()
            .replace(|c: char| c == '_' || c.is_whitespace(), "")
            .parse()
            .ok(),
        _ => None,
    }
}

fn array_start(array: &Node<'_>) -> Option<f64> {
    if array.kind() != "array" {
        return None;
    }
    number_text(&array.named_children().find(|n| !n.is_extra())?)
}

fn callee<'a>(node: &Node<'a>) -> Option<Cow<'a, str>> {
    let field = if node.kind() == "new_expression" {
        "constructor"
    } else {
        "function"
    };
    node.field(field).map(|f| f.text())
}

fn jsx_name<'a>(element: &Node<'a>) -> Option<Cow<'a, str>> {
    element.field("name").map(|n| n.text())
}

fn jsx_attr<'a>(element: &Node<'a>, name: &str) -> Option<Node<'a>> {
    element
        .named_children()
        .filter(|n| n.kind() == "jsx_attribute")
        .find_map(|attr| {
            let mut parts = attr.named_children().filter(|n| !n.is_extra());
            if parts.next()?.text() != name {
                return None;
            }
            let value = parts.next()?;
            if value.kind() == "jsx_expression" {
                value.named_children().find(|n| !n.is_extra())
            } else {
                Some(value)
            }
        })
}

fn component_scope(node: &Node<'_>) -> Option<usize> {
    node.ancestors()
        .find(|ancestor| {
            matches!(
                ancestor.kind().as_ref(),
                "function_declaration"
                    | "function_expression"
                    | "arrow_function"
                    | "method_definition"
            )
        })
        .map(|scope| scope.node_id())
}

fn inside_jsx(element: &Node<'_>, names: &[&str]) -> bool {
    element
        .ancestors()
        .filter_map(|ancestor| ancestor.field("open_tag"))
        .filter_map(|opening| jsx_name(&opening))
        .any(|name| names.contains(&name.as_ref()))
}

#[derive(Default)]
struct TsLowerer {
    has_viz: bool,
    table_hooks: BTreeSet<usize>,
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
            self.has_viz = true;
            self.table_hooks.extend(component_scope(node));
        } else if VIZ_CALLS.contains(&name.as_ref())
            || name.ends_with(".setOption")
            || name.ends_with("?.setOption")
        {
            self.has_viz = true;
        }
    }

    fn inspect_text(&mut self, node: &Node<'_>) {
        let text = node.text();
        let content = text.trim_matches(['\'', '"', '`']).trim();
        if TS_RAINBOW_RE.is_match(content) {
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
        self.inspect_table_style(element, &name);
        if VIZ_ELEMENTS.contains(&name.as_ref()) || TABLE_ELEMENTS.contains(&name.as_ref()) {
            self.has_viz = true;
        }
        if matches!(name.as_ref(), "PieChart" | "ResponsivePie")
            || (name == "Pie" && !inside_jsx(element, &["PieChart"]))
        {
            self.push(
                line,
                AstSignalKind::PieChart {
                    measured: "pie chart component encodes values as angle/area",
                    fix: "Use a sorted horizontal bar or dot chart on a shared baseline.",
                },
            );
        }
    }

    fn inspect_table_style(&mut self, element: &Node<'_>, name: &str) {
        let text = element.text();
        let vertical = TS_VERTICAL_BORDER_RE.is_match(&text);
        let striped = TS_ZEBRA_RE.is_match(&text);
        if !vertical && !striped {
            return;
        }
        if !TABLE_ELEMENTS.contains(&name)
            && !inside_jsx(element, TABLE_ELEMENTS)
            && !component_scope(element).is_some_and(|scope| self.table_hooks.contains(&scope))
        {
            return;
        }
        let line = element.start_pos().line() + 1;
        if vertical {
            self.push(line, AstSignalKind::TableVerticalRules);
        }
        if striped {
            self.push(line, AstSignalKind::TableZebraStriping);
        }
    }

    /// Axes inside one Recharts chart element: two `<YAxis>` mean a dual axis; on a bar chart
    /// the value axis must keep zero and a linear scale.
    fn inspect_recharts_chart(&mut self, chart: &Node<'_>) {
        let Some(opening) = chart.field("open_tag") else {
            return;
        };
        let name = jsx_name(&opening).unwrap_or_default();
        if !name.ends_with("Chart") {
            return;
        }
        let mut has_bars = name == "BarChart";
        let mut x_axes = Vec::new();
        let mut y_axes = Vec::new();
        for element in chart.dfs().filter(|n| {
            matches!(
                n.kind().as_ref(),
                "jsx_opening_element" | "jsx_self_closing_element"
            )
        }) {
            let Some(tag) = jsx_name(&element) else {
                continue;
            };
            if !matches!(tag.as_ref(), "Bar" | "XAxis" | "YAxis")
                || owning_chart(&element).is_none_or(|owner| owner.node_id() != chart.node_id())
            {
                continue;
            }
            match tag.as_ref() {
                "Bar" => has_bars = true,
                "XAxis" => x_axes.push(element),
                _ => y_axes.push(element),
            }
        }
        if y_axes.len() >= 2 {
            self.push(
                y_axes[1].start_pos().line() + 1,
                AstSignalKind::DualAxis {
                    measured: format!("{} <YAxis> elements in one chart", y_axes.len()),
                    fix: "Replace dual y-axes with stacked small-multiple panels.",
                },
            );
        }
        if !has_bars {
            return;
        }
        let horizontal = jsx_attr(&opening, "layout")
            .and_then(|v| string_text(&v))
            .is_some_and(|l| l == "vertical");
        let value_axes = if horizontal { x_axes } else { y_axes };
        for axis in value_axes {
            let line = axis.start_pos().line() + 1;
            if let Some(lo) = jsx_attr(&axis, "domain").and_then(|v| array_start(&v))
                && lo > 0.0
            {
                self.non_zero(line, lo);
            }
            if jsx_attr(&axis, "scale")
                .and_then(|v| string_text(&v))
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
        if key == "type" {
            let value_str = string_text(&value).map(|v| v.to_ascii_lowercase());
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
        if (key == "is3D" && value.kind() == "true") || THREE_D_KEYS.contains(&key.as_ref()) {
            self.three_d(line);
        }
        let dual = match key.as_ref() {
            "yAxis" if value.kind() == "array" => object_children(&value).nth(1).is_some(),
            "yaxis2" => true,
            "axes" if value.kind() == "array" => {
                object_children(&value).nth(2).is_some()
                    && object_children(&value)
                        .any(|a| property(&a, "side").and_then(|s| number_text(&s)) == Some(1.0))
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

    fn inspect_bar_config(&mut self, root: &Node<'_>, axis: ValueAxis) {
        for pair in root.dfs().filter(|n| n.kind() == "pair") {
            if !key_text(&pair).is_some_and(|k| axis.ts_keys().contains(&k.as_ref())) {
                continue;
            }
            let Some(value) = pair.field("value") else {
                continue;
            };
            match value.kind().as_ref() {
                "object" => self.inspect_axis_object(&value),
                "array" => {
                    for config in object_children(&value) {
                        self.inspect_axis_object(&config);
                    }
                }
                _ => {}
            }
        }
    }

    fn inspect_axis_object(&mut self, config: &Node<'_>) {
        for setting in config.named_children().filter(|n| n.kind() == "pair") {
            self.inspect_axis_setting(&setting);
        }
    }

    fn inspect_axis_setting(&mut self, setting: &Node<'_>) {
        let (Some(key), Some(value)) = (key_text(setting), setting.field("value")) else {
            return;
        };
        let line = setting.start_pos().line() + 1;
        match key.as_ref() {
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
            "scale" if value.kind() == "true" => self.push(
                line,
                AstSignalKind::NonZeroBaseline {
                    measured: "ECharts bar value axis sets scale: true (drops zero baseline)"
                        .to_string(),
                    fix: "Remove scale: true on bar value axes so bars originate at 0.",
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

fn object_children<'a, 'tree>(node: &'a Node<'tree>) -> impl Iterator<Item = Node<'tree>> + 'a {
    node.named_children().filter(|n| n.kind() == "object")
}

fn owning_chart<'a>(node: &Node<'a>) -> Option<Node<'a>> {
    node.ancestors().find(|a| {
        a.kind() == "jsx_element"
            && a.field("open_tag")
                .and_then(|o| jsx_name(&o))
                .is_some_and(|n| n.ends_with("Chart"))
    })
}

/// Bar series markers outside Plotly calls, with the axis that carries their values.
fn bar_marker(node: &Node<'_>) -> Option<ValueAxis> {
    match node.kind().as_ref() {
        "call_expression" => match callee(node)?.as_ref() {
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
                .and_then(|v| string_text(&v))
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
        let Some(value) = pair.field("value") else {
            return false;
        };
        match key_text(&pair).as_deref() {
            Some("indexAxis") => string_text(&value).as_deref() == Some("y"),
            Some("yAxis") => {
                value.kind() == "object"
                    && string_property(&value, "type").as_deref() == Some("category")
            }
            _ => false,
        }
    })
}

fn source_language(path: &Path) -> SupportLang {
    SupportLang::from_path(path)
        .or_else(|| {
            // ast-grep 0.51 matches registered file extensions case-sensitively.
            SupportLang::from_path(path.with_extension(path.extension()?.to_ascii_lowercase()))
        })
        .unwrap_or(SupportLang::JavaScript)
}

/// Lowers TypeScript and JavaScript with the corresponding JSX grammar when needed.
pub(crate) fn lower_typescript_source(path: &Path, source: &str) -> AstFacts {
    let grep = AstGrep::new(source, source_language(path));
    let root = grep.root();
    let mut lowerer = TsLowerer::default();
    // A component may define JSX rows before calling useReactTable.
    let mut jsx_elements = Vec::new();
    let mut configs: Vec<(Node<'_>, ValueAxis)> = Vec::new();

    for node in root.dfs() {
        if plotly_call(&node) {
            inspect_plotly(&node, &mut lowerer);
            lowerer.has_viz = true;
        }
        if let Some(axis) = bar_marker(&node)
            && !node.ancestors().any(|a| plotly_call(&a))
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
        match node.kind().as_ref() {
            "jsx_opening_element" | "jsx_self_closing_element" => jsx_elements.push(node),
            "jsx_element" => lowerer.inspect_recharts_chart(&node),
            "call_expression" | "new_expression" => lowerer.inspect_call(&node),
            "pair" => lowerer.inspect_pair(&node),
            "string" | "template_string" | "jsx_text" => lowerer.inspect_text(&node),
            _ => {}
        }
    }
    for element in &jsx_elements {
        lowerer.inspect_jsx_element(element);
    }
    for (config, axis) in &configs {
        lowerer.inspect_bar_config(config, *axis);
    }

    AstFacts {
        file: path.display().to_string(),
        lang: AstLang::TypeScript,
        has_viz_or_table: lowerer.has_viz,
        signals: lowerer.signals,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AstGrep, Path, SupportLang, lower_typescript_source, number_text, source_language,
    };
    use crate::ir::FindingId;
    use crate::rules::tests::finding_count;

    #[test]
    fn javascript_and_typescript_extensions() {
        for (file, language) in [
            ("chart.ts", SupportLang::TypeScript),
            ("chart.tsx", SupportLang::Tsx),
            ("chart.mts", SupportLang::TypeScript),
            ("chart.cts", SupportLang::TypeScript),
            ("chart.jsx", SupportLang::JavaScript),
            ("chart.mjs", SupportLang::JavaScript),
            ("chart.unknown", SupportLang::JavaScript),
        ] {
            assert_eq!(source_language(Path::new(file)), language, "{file}");
            assert_eq!(
                source_language(Path::new(&file.to_ascii_uppercase())),
                language,
                "{file}"
            );
        }
    }

    #[test]
    fn plotly_value_axis_boundaries() {
        for (case, source, expected) in [
            (
                "category",
                "Plotly.newPlot('c',[{type:'bar',y:[11,12]}],{xaxis:{range:[10,13]},yaxis:{range:[0,13]}})",
                0,
            ),
            (
                "unrelated",
                "Plotly.react('c',[{type:'bar',y:[11,12]}],{yaxis:{range:[0,13]}})\nconst options={min:10}",
                0,
            ),
            (
                "multiline",
                "Plotly.newPlot('c',[{type:'bar',y:[11,12]}],{yaxis:{range:[\n 10,13]}})",
                1,
            ),
            (
                "horizontal",
                "Plotly.react('c',[{type:'bar',orientation:'h',x:[11,12]}],{xaxis:{range:[10,13]}})",
                1,
            ),
            (
                "horizontal category",
                "Plotly.react('c',[{type:'bar',orientation:'h',x:[11,12]}],{yaxis:{range:[0,13]}})",
                0,
            ),
            (
                "two charts",
                "Plotly.newPlot('c',[{type:'bar'}],{yaxis:{range:[0,13]}});Plotly.react('d',[{type:'scatter'}],{yaxis:{range:[10,13]}})",
                0,
            ),
            (
                "second axis",
                "Plotly.react('c',[{type:'bar',yaxis:'y2'}],{yaxis:{range:[0,13]},yaxis2:{range:[10,13]}})",
                1,
            ),
        ] {
            let facts = lower_typescript_source(Path::new("chart.ts"), source);
            assert_eq!(
                finding_count(facts, FindingId::NonZeroBaseline),
                expected,
                "{case}"
            );
        }
    }

    #[test]
    fn jsx_and_config_boundaries() {
        use FindingId::{
            DualAxis, ExtraDimensions, NonZeroBaseline, PieChart, RainbowColorscale,
            TableVerticalRules,
        };
        for (case, source, rule, expected) in [
            (
                "other component",
                "function Grid(){useReactTable({})} const Nav=()=> <div className='border-r'/>",
                TableVerticalRules,
                0,
            ),
            (
                "same component before hook",
                "function Grid(){const cell=<div className='border-r'/>; useReactTable({}); return cell}",
                TableVerticalRules,
                1,
            ),
            (
                "echarts setOption clean line component",
                "chartRef.current?.setOption({ xAxis: { type: 'category' }, yAxis: { type: 'value' }, series: [{ type: 'line', data: [1, 2] }] })",
                DualAxis,
                0,
            ),
            (
                "echarts setOption dual yAxis",
                "chartRef.current?.setOption({ yAxis: [{ type: 'value' }, { type: 'value' }], series: [{ type: 'line' }] })",
                DualAxis,
                1,
            ),
            (
                "echarts setOption bar truncated min",
                "chartRef.current?.setOption({ xAxis: { type: 'category' }, yAxis: { type: 'value', min: 20 }, series: [{ type: 'bar', data: [25, 30] }] })",
                NonZeroBaseline,
                1,
            ),
            (
                "echarts setOption bar scale true",
                "chartRef.current?.setOption({ xAxis: { type: 'category' }, yAxis: { type: 'value', scale: true }, series: [{ type: 'bar', data: [25, 30] }] })",
                NonZeroBaseline,
                1,
            ),
            (
                "echarts setOption pie series",
                "chartRef.current?.setOption({ series: [{ type: 'pie', data: [{ value: 10 }] }] })",
                PieChart,
                1,
            ),
            (
                "echarts setOption 3D grid",
                "chartRef.current?.setOption({ grid3D: {}, series: [{ type: 'bar3D', data: [] }] })",
                ExtraDimensions,
                1,
            ),
            (
                "diverging",
                "Plot.plot({color:{scheme:'spectral'}})",
                RainbowColorscale,
                0,
            ),
            (
                "rainbow",
                "Plot.plot({color:{scheme:'rainbow'}})",
                RainbowColorscale,
                1,
            ),
            (
                "nipy",
                "Plot.plot({color:{scheme:'nipy_spectral'}})",
                RainbowColorscale,
                1,
            ),
        ] {
            let facts = lower_typescript_source(Path::new("chart.TSX"), source);
            assert_eq!(finding_count(facts, rule), expected, "{case}");
        }
    }

    #[test]
    fn typescript_signed_numeric_literal_boundaries() {
        for (input, expected) in [
            ("-1_000", Some(-1000.0)),
            ("+1_000", Some(1000.0)),
            ("-offset", None),
        ] {
            let tree = AstGrep::new(input, SupportLang::TypeScript);
            let expression = tree
                .root()
                .dfs()
                .find(|n| n.kind() == "unary_expression")
                .expect(input);
            assert_eq!(number_text(&expression), expected, "{input}");
        }
    }
}
