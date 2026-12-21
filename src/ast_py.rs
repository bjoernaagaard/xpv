//! Python tree-sitter frontend lowering visualization source into typed [`AstFacts`].
//! Covers Plotly, Matplotlib, Seaborn, Altair, and Great Tables.
//!
//! A figure name identifies a bar chart only within its Python scope.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::LazyLock;

use ast_grep_core::AstGrep;
use ast_grep_core::tree_sitter::StrDoc;
use ast_grep_language::SupportLang;
use regex::Regex;

use crate::facts::{AstFacts, AstLang, AstSignal, AstSignalKind, ValueAxis};

type Node<'a> = ast_grep_core::Node<'a, StrDoc<SupportLang>>;

const RAINBOW: &[&str] = &[
    "jet",
    "rainbow",
    "hsv",
    "turbo",
    "gist_rainbow",
    "nipy_spectral",
    "portland",
];
const THREE_D: &[&str] = &[
    "go.Scatter3d",
    "go.Surface",
    "go.Mesh3d",
    "go.Cone",
    "go.Volume",
    "px.scatter_3d",
    "px.line_3d",
];

/// Resolves import aliases (`import plotly.express as pe`) to canonical module names.
struct Aliases {
    modules: BTreeMap<String, &'static str>,
    functions: BTreeMap<String, String>,
}

impl Aliases {
    fn new() -> Self {
        Self {
            modules: ["px", "go", "plt", "sns", "alt"]
                .into_iter()
                .map(|name| (name.to_owned(), name))
                .collect(),
            functions: BTreeMap::new(),
        }
    }

    fn register_import(&mut self, node: &Node<'_>) {
        let module = node.field("module_name").map(|m| m.text());
        for name in node.field_children("name") {
            let (item, alias) = split_alias(&name);
            let dotted = module.as_ref().map(|module| format!("{module}.{item}"));
            if let Some(canon) = canonical_module(dotted.as_deref().unwrap_or(&item)) {
                self.modules.insert(alias.unwrap_or(item), canon);
            } else if let Some(canon) = module.as_deref().and_then(canonical_module) {
                let function = format!("{canon}.{item}");
                self.functions.insert(alias.unwrap_or(item), function);
            }
        }
    }

    /// Canonical callee (`px.bar`) for module calls, or `None` for method calls on values.
    fn canon(&self, function: &Node<'_>) -> Option<String> {
        match function.kind().as_ref() {
            "identifier" => self.functions.get(function.text().as_ref()).cloned(),
            "attribute" => {
                let object = function.field("object")?;
                let attr = function.field("attribute")?;
                let module = self.modules.get(object.text().as_ref())?;
                Some(format!("{module}.{}", attr.text()))
            }
            _ => None,
        }
    }
}

fn split_alias(name: &Node<'_>) -> (String, Option<String>) {
    if name.kind() == "aliased_import" {
        let dotted = name.field("name").map_or_default(|n| n.text().to_string());
        (dotted, name.field("alias").map(|a| a.text().to_string()))
    } else {
        (name.text().to_string(), None)
    }
}

fn canonical_module(dotted: &str) -> Option<&'static str> {
    match dotted {
        "plotly.express" => Some("px"),
        "plotly.graph_objects" | "plotly.graph_objs" => Some("go"),
        "matplotlib.pyplot" => Some("plt"),
        "seaborn" => Some("sns"),
        "altair" => Some("alt"),
        "plotly.subplots" => Some("subplots"),
        "great_tables" => Some("gt"),
        _ => None,
    }
}

struct Call<'a> {
    node: Node<'a>,
    canon: Option<String>,
    receiver: Option<String>,
    method: Option<String>,
}

impl<'a> Call<'a> {
    fn new(node: Node<'a>, aliases: &Aliases) -> Option<Self> {
        let function = node.field("function")?;
        let canon = aliases.canon(&function);
        let (receiver, method) = if canon.is_none() && function.kind() == "attribute" {
            (
                function.field("object").map(|o| o.text().to_string()),
                function.field("attribute").map(|a| a.text().to_string()),
            )
        } else {
            (None, None)
        };
        Some(Self {
            node,
            canon,
            receiver,
            method,
        })
    }

    fn line(&self) -> usize {
        self.node.start_pos().line() + 1
    }

    fn is(&self, canon: &str) -> bool {
        self.canon.as_deref() == Some(canon)
    }

    fn is_method(&self, name: &str) -> bool {
        self.method.as_deref() == Some(name)
            || self
                .canon
                .as_deref()
                .and_then(|c| c.split_once('.'))
                .is_some_and(|(_, m)| m == name)
    }

    fn kwarg(&self, name: &str) -> Option<Node<'a>> {
        keyword_value(&self.node, name)
    }

    fn axes(&self) -> Option<&str> {
        self.receiver.as_deref().or_else(|| {
            self.canon
                .as_deref()
                .filter(|c| c.starts_with("plt."))
                .map(|_| "plt")
        })
    }

    fn scope_start(&self) -> Option<usize> {
        self.node
            .ancestors()
            .find(|a| {
                matches!(
                    a.kind().as_ref(),
                    "function_definition" | "class_definition" | "lambda"
                )
            })
            .map(|scope| scope.range().start)
    }

    fn bar_axis(&self) -> Option<ValueAxis> {
        let plotly_bar = self.is("px.bar") || self.is("go.Bar");
        if self.is_method("barh")
            || (plotly_bar
                && self
                    .kwarg("orientation")
                    .is_some_and(|v| string_value(&v).as_deref() == Some("h")))
        {
            Some(ValueAxis::X)
        } else if plotly_bar
            || self.is("sns.barplot")
            || self.is_method("mark_bar")
            || self.is_method("bar")
        {
            Some(ValueAxis::Y)
        } else {
            None
        }
    }
}

fn keyword_value<'a>(call: &Node<'a>, name: &str) -> Option<Node<'a>> {
    call.field("arguments")?
        .named_children()
        .find(|arg| {
            arg.kind() == "keyword_argument"
                && arg.field("name").is_some_and(|key| key.text() == name)
        })?
        .field("value")
}

fn first_positional<'a>(call: &Node<'a>) -> Option<Node<'a>> {
    call.field("arguments")?
        .named_children()
        .find(|n| !n.is_extra() && n.kind() != "keyword_argument")
}

fn axis_setting<'a>(node: &Node<'a>, name: &str) -> Option<Node<'a>> {
    match node.kind().as_ref() {
        "dictionary" => node
            .named_children()
            .find(|n| {
                n.kind() == "pair"
                    && n.field("key").and_then(|key| string_value(&key)).as_deref() == Some(name)
            })?
            .field("value"),
        "call" => keyword_value(node, name),
        _ => None,
    }
}

fn string_value(node: &Node<'_>) -> Option<String> {
    (node.kind() == "string").then(|| {
        node.named_children()
            .filter(|c| c.kind() == "string_content")
            .map(|c| c.text().to_string())
            .collect()
    })
}

fn number_value(node: &Node<'_>) -> Option<f64> {
    match node.kind().as_ref() {
        "integer" | "float" | "unary_operator" => node
            .text()
            .replace(|c: char| c == '_' || c.is_whitespace(), "")
            .parse()
            .ok(),
        _ => None,
    }
}

fn range_start(node: &Node<'_>) -> Option<f64> {
    if !matches!(node.kind().as_ref(), "list" | "tuple") {
        return None;
    }
    node.named_children()
        .find(|c| !c.is_extra())
        .and_then(|c| number_value(&c))
}

/// Figure key a bar call belongs to: the variable it is assigned to, the receiver of the
/// `add_trace`/`add_traces` call it is passed to, or the receiver of `ax.bar(...)`.
fn figure_key(call: &Call<'_>) -> Option<String> {
    if let Some(ax) = call.kwarg("ax") {
        return Some(ax.text().to_string());
    }
    if call
        .method
        .as_deref()
        .is_some_and(|m| m == "bar" || m == "barh")
    {
        return call.receiver.clone();
    }
    if call
        .canon
        .as_deref()
        .is_some_and(|c| c == "plt.bar" || c == "plt.barh")
    {
        return Some("plt".to_owned());
    }
    for ancestor in call.node.ancestors() {
        match ancestor.kind().as_ref() {
            "assignment" => {
                let left = ancestor.field("left")?;
                return Some(match left.kind().as_ref() {
                    "pattern_list" | "tuple_pattern" => left
                        .named_children()
                        .find(|n| !n.is_extra())
                        .map(|c| c.text().to_string())?,
                    _ => left.text().to_string(),
                });
            }
            "call" => {
                let function = ancestor.field("function")?;
                if function.kind() == "attribute"
                    && function
                        .field("attribute")
                        .is_some_and(|a| matches!(a.text().as_ref(), "add_trace" | "add_traces"))
                {
                    return function.field("object").map(|o| o.text().to_string());
                }
            }
            "expression_statement" | "module" => return None,
            _ => {}
        }
    }
    None
}

#[derive(Default)]
struct PyLowerer {
    has_chart_call: bool,
    signals: Vec<AstSignal>,
}

impl PyLowerer {
    fn push(&mut self, line: usize, kind: AstSignalKind) {
        self.signals.push(AstSignal { line, kind });
    }

    fn non_zero(&mut self, line: usize, lo: f64, axis: ValueAxis) {
        self.push(
            line,
            AstSignalKind::NonZeroBaseline {
                measured: format!(
                    "bar chart {} axis starts at {lo} instead of 0",
                    axis.letter()
                ),
                fix: "Start bar-chart quantitative axes at 0, or switch to a dot/line plot when comparing small differences.",
            },
        );
    }

    fn log_bars(&mut self, line: usize) {
        self.push(
            line,
            AstSignalKind::LogScaleBars {
                measured: "bar chart drawn on a logarithmic axis",
                fix: "Use points (dot plot or scatter) on logarithmic scales because bar length requires a zero baseline.",
            },
        );
    }

    fn inspect_bar_kwargs(&mut self, call: &Call<'_>, axis: ValueAxis) {
        let a = axis.letter();
        if let Some(lo) = call
            .kwarg(&format!("range_{a}"))
            .and_then(|v| range_start(&v))
            && lo > 0.0
        {
            self.non_zero(call.line(), lo, axis);
        }
        if call
            .kwarg(&format!("log_{a}"))
            .is_some_and(|v| v.kind() == "true")
        {
            self.log_bars(call.line());
        }
    }

    fn inspect_axis_call(&mut self, call: &Call<'_>, axis: ValueAxis) {
        let a = axis.letter();
        let Some(method) = call
            .method
            .as_deref()
            .or_else(|| call.canon.as_deref().and_then(|c| c.strip_prefix("plt.")))
        else {
            return;
        };
        let line = call.line();
        let update_axes = format!("update_{a}axes");
        let set_lim = format!("set_{a}lim");
        let lim = format!("{a}lim");
        let set_scale = format!("set_{a}scale");
        let scale = format!("{a}scale");
        if method == update_axes {
            self.inspect_axis_mapping(&call.node, line, axis);
        } else if method == "update_layout" {
            if let Some(config) = call.kwarg(&format!("{a}axis"))
                && (config.kind() == "dictionary"
                    || config.field("function").is_some_and(|f| f.text() == "dict"))
            {
                self.inspect_axis_mapping(&config, line, axis);
            }
            if let Some(lo) = call
                .kwarg(&format!("{a}axis_range"))
                .and_then(|value| range_start(&value))
                && lo > 0.0
            {
                self.non_zero(line, lo, axis);
            }
            if call
                .kwarg(&format!("{a}axis_type"))
                .and_then(|v| string_value(&v))
                .as_deref()
                == Some("log")
            {
                self.log_bars(line);
            }
        } else if method == set_lim || method == lim {
            let lo = first_positional(&call.node)
                .and_then(|first| number_value(&first).or_else(|| range_start(&first)))
                .or_else(|| {
                    call.kwarg("bottom")
                        .or_else(|| call.kwarg("left"))
                        .or_else(|| call.kwarg(&format!("{a}min")))
                        .and_then(|v| number_value(&v))
                });
            if let Some(lo) = lo
                && lo > 0.0
            {
                self.non_zero(line, lo, axis);
            }
        } else if (method == set_scale || method == scale)
            && first_positional(&call.node)
                .and_then(|value| string_value(&value))
                .is_some_and(|s| s == "log" || s == "symlog")
        {
            self.log_bars(line);
        }
    }

    fn inspect_axis_mapping(&mut self, config: &Node<'_>, line: usize, axis: ValueAxis) {
        if let Some(lo) = axis_setting(config, "range").and_then(|value| range_start(&value))
            && lo > 0.0
        {
            self.non_zero(line, lo, axis);
        }
        if axis_setting(config, "type")
            .and_then(|value| string_value(&value))
            .as_deref()
            == Some("log")
        {
            self.log_bars(line);
        }
    }

    fn inspect_unscoped(&mut self, call: &Call<'_>, bar_axis: Option<ValueAxis>) {
        let line = call.line();
        if call.is("px.pie")
            || call.is("go.Pie")
            || call.is_method("pie")
            || call.is_method("mark_arc")
        {
            self.push(
                line,
                AstSignalKind::PieChart {
                    measured: "pie/arc chart encodes values as angle/area",
                    fix: "Replace with a sorted horizontal bar or dot chart on a common baseline.",
                },
            );
        }
        let three_d = THREE_D.iter().any(|c| call.is(c))
            || call
                .kwarg("projection")
                .is_some_and(|v| string_value(&v).as_deref() == Some("3d"));
        if three_d {
            self.push(
                line,
                AstSignalKind::ExtraDimensions {
                    measured: "3D projection used for quantitative display",
                    fix: "Use a 2D view (small multiples, contour, or heatmap) to avoid perspective distortion.",
                },
            );
        }
        if is_dual_axis(call) {
            self.push(
                line,
                AstSignalKind::DualAxis {
                    measured: "dual independent y-axes detected".to_string(),
                    fix: "Replace dual axes with stacked small-multiple panels or indexed percentage change.",
                },
            );
        }
        if bar_axis.is_some()
            && ["error_y", "error_x", "yerr", "xerr"]
                .iter()
                .any(|k| call.kwarg(k).is_some())
        {
            self.push(line, AstSignalKind::DynamitePlot);
        }
        if call.canon.as_deref().is_some_and(|c| {
            ["px.", "go.", "plt.", "sns.", "alt.", "gt."]
                .iter()
                .any(|p| c.starts_with(p))
        }) || bar_axis.is_some()
        {
            self.has_chart_call = true;
        }
    }

    fn inspect_string(&mut self, node: &Node<'_>) {
        let Some(content) = string_value(node) else {
            return;
        };
        let lower = content.trim().to_ascii_lowercase();
        if RAINBOW.contains(&lower.as_str()) {
            self.push(
                node.start_pos().line() + 1,
                AstSignalKind::RainbowColorscale {
                    token: node.text().trim().to_string(),
                    fix: "Switch to a perceptually uniform colorscale such as viridis, cividis, or plasma.",
                },
            );
        }
    }
}

fn step_label(value: &Node<'_>) -> bool {
    static STEP: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(?:^|[^a-z0-9])(?:ecdf|empirical[ _-]+cdf|piecewise[ _-]+constant|staircase|bid[ _-]+curve|step[ _-]+(?:series|curve|function|fn|values|y)|(?:auction|plot|y)[ _-]+step)(?:$|[^a-z0-9])").expect("step label")
    });
    let text = value.text();
    STEP.is_match(&text) || text.trim_matches(['\'', '"']).eq_ignore_ascii_case("step")
}

fn linear_step(call: &Call<'_>, titled: bool) -> bool {
    let interpolation = if call.is_method("plot") {
        if call
            .kwarg("linestyle")
            .or_else(|| call.kwarg("ls"))
            .and_then(|v| string_value(&v))
            .is_some_and(|s| s.trim().is_empty() || s.eq_ignore_ascii_case("none"))
        {
            return false;
        }
        call.kwarg("drawstyle").or_else(|| call.kwarg("ds"))
    } else if call.is("go.Scatter") || call.is("px.line") {
        if call
            .kwarg("mode")
            .is_some_and(|m| !string_value(&m).is_some_and(|s| s.contains("lines")))
        {
            return false;
        }
        call.kwarg("line_shape")
            .or_else(|| call.kwarg("shape"))
            .or_else(|| {
                call.kwarg("line")
                    .and_then(|line| axis_setting(&line, "shape"))
            })
    } else if call.is_method("mark_line") {
        call.kwarg("interpolate")
    } else {
        return false;
    };
    if interpolation
        .is_some_and(|v| !matches!(string_value(&v).as_deref(), Some("linear" | "default")))
    {
        return false;
    }

    let labeled = |node: &Node<'_>| {
        ["y", "name", "label", "title"]
            .iter()
            .any(|key| keyword_value(node, key).as_ref().is_some_and(step_label))
    };
    if titled || labeled(&call.node) {
        return true;
    }
    if call.is_method("plot")
        && let Some(args) = call.node.field("arguments")
    {
        let mut positional = args
            .named_children()
            .filter(|a| !a.is_extra() && a.kind() != "keyword_argument");
        let first = positional.next();
        if positional.next().or(first).as_ref().is_some_and(step_label) {
            return true;
        }
    }
    if call.is_method("mark_line") {
        // Follow only this chart's fluent chain, never a sibling layer.
        let parents = call
            .node
            .ancestors()
            .take_while(|n| matches!(n.kind().as_ref(), "attribute" | "call"));
        let receiver = call.node.field("function").and_then(|f| f.field("object"));
        if parents.chain(receiver).any(|node| labeled(&node)) {
            return true;
        }
    }
    call.node
        .ancestors()
        .find(|n| n.kind() == "function_definition")
        .and_then(|n| n.field("name"))
        .as_ref()
        .is_some_and(step_label)
}

fn is_dual_axis(call: &Call<'_>) -> bool {
    if call
        .kwarg("secondary_y")
        .is_some_and(|v| v.kind() == "true")
        || call
            .method
            .as_deref()
            .is_some_and(|m| m == "twinx" || m == "twiny")
        || call.kwarg("yaxis2").is_some()
    {
        return true;
    }
    if call.is("subplots.make_subplots")
        && let Some(specs) = call.kwarg("specs")
    {
        return specs.dfs().any(|n| {
            n.kind() == "pair"
                && n.field("key").and_then(|k| string_value(&k)).as_deref() == Some("secondary_y")
                && n.field("value").is_some_and(|v| v.kind() == "true")
        });
    }
    call.is_method("resolve_scale")
        && call
            .kwarg("y")
            .is_some_and(|v| string_value(&v).as_deref() == Some("independent"))
}

/// Altair keeps scale settings inside the chained `alt.Chart(...).mark_bar().encode(...)`
/// expression, so a bar chart's scales are the `alt.Scale(...)` calls in that statement.
fn inspect_altair_scales(
    lowerer: &mut PyLowerer,
    calls: &[Call<'_>],
    statement_bars: &BTreeSet<usize>,
) {
    for call in calls.iter().filter(|c| c.is("alt.Scale")) {
        let Some(statement) = call
            .node
            .ancestors()
            .find(|a| matches!(a.kind().as_ref(), "expression_statement" | "assignment"))
        else {
            continue;
        };
        if !statement_bars.contains(&statement.range().start) {
            continue;
        }
        if let Some(lo) = call.kwarg("domain").and_then(|v| range_start(&v))
            && lo > 0.0
        {
            lowerer.non_zero(call.line(), lo, ValueAxis::Y);
        }
        if call
            .kwarg("type")
            .is_some_and(|v| string_value(&v).as_deref() == Some("log"))
        {
            lowerer.log_bars(call.line());
        }
    }
}

/// Resolve Python plotting aliases before associating axis settings with scoped figures.
pub(crate) fn lower_python_source(path: &Path, source: &str) -> AstFacts {
    let grep = AstGrep::new(source, SupportLang::Python);
    let root = grep.root();
    let mut aliases = Aliases::new();
    let mut lowerer = PyLowerer::default();
    let mut call_nodes = Vec::new();
    for node in root.dfs() {
        match node.kind().as_ref() {
            "import_statement" | "import_from_statement" => aliases.register_import(&node),
            "call" => call_nodes.push(node),
            "string" => lowerer.inspect_string(&node),
            _ => {}
        }
    }

    // A module import can follow the function definition that references it.
    let calls: Vec<_> = call_nodes
        .into_iter()
        .filter_map(|node| Call::new(node, &aliases))
        .collect();
    let mut bar_figures = BTreeMap::new();
    let mut altair_bar_statements = BTreeSet::new();
    for call in &calls {
        let bar_axis = call.bar_axis();
        lowerer.inspect_unscoped(call, bar_axis);
        let Some(axis) = bar_axis else {
            continue;
        };
        if call.is_method("mark_bar") {
            if let Some(statement) = call
                .node
                .ancestors()
                .find(|a| matches!(a.kind().as_ref(), "expression_statement" | "assignment"))
            {
                altair_bar_statements.insert(statement.range().start);
            }
            continue;
        }
        lowerer.inspect_bar_kwargs(call, axis);
        if let Some(key) = figure_key(call) {
            bar_figures
                .entry(call.scope_start())
                .or_insert_with(BTreeMap::new)
                .insert(key, axis);
        }
    }
    let step_titles: BTreeSet<_> = calls
        .iter()
        .filter(|c| c.is_method("set_title") || c.is("plt.title"))
        .filter(|c| {
            first_positional(&c.node)
                .or_else(|| c.kwarg("label"))
                .as_ref()
                .is_some_and(step_label)
        })
        .map(|c| (c.scope_start(), c.axes()))
        .collect();
    for call in &calls {
        let receiver = call.axes();
        if call.is_method("plot") || call.is_method("mark_line") {
            lowerer.has_chart_call = true;
        }
        let titled =
            call.is_method("plot") && step_titles.contains(&(call.scope_start(), receiver));
        if linear_step(call, titled) {
            lowerer.push(call.line(), AstSignalKind::StepFunctionInterpolation);
        }
        if let Some(receiver) = receiver
            && let Some(&axis) = bar_figures
                .get(&call.scope_start())
                .and_then(|figures| figures.get(receiver))
        {
            lowerer.inspect_axis_call(call, axis);
        }
    }
    inspect_altair_scales(&mut lowerer, &calls, &altair_bar_statements);

    AstFacts {
        file: path.display().to_string(),
        lang: AstLang::Python,
        has_viz_or_table: lowerer.has_chart_call,
        signals: lowerer.signals,
    }
}

#[cfg(test)]
mod tests {
    use super::{AstGrep, Path, SupportLang, lower_python_source, number_value};
    use crate::ir::FindingId::{
        DualAxis, DynamitePlot, LogScaleBars, NonZeroBaseline, RainbowColorscale,
    };
    use crate::rules::tests::finding_count;

    #[test]
    fn python_signed_numeric_literal_boundaries() {
        for (input, expected) in [
            ("-1_000", Some(-1000.0)),
            ("+1_000", Some(1000.0)),
            ("-offset", None),
        ] {
            let tree = AstGrep::new(input, SupportLang::Python);
            let expression = tree
                .root()
                .dfs()
                .find(|n| n.kind() == "unary_operator")
                .expect(input);
            assert_eq!(number_value(&expression), expected, "{input}");
        }
    }

    #[test]
    fn bar_axis_scope_boundaries() {
        for (case, source, rule, expected) in [
            (
                "separate scopes",
                "def bars():\n fig=px.bar()\ndef trend():\n fig=px.line()\n fig.update_yaxes(range=[5,9])",
                NonZeroBaseline,
                0,
            ),
            (
                "same scope",
                "def bars():\n fig=px.bar()\n fig.update_yaxes(range=[5,9])",
                NonZeroBaseline,
                1,
            ),
            (
                "horizontal plotly",
                "px.bar(orientation='h', range_x=[5,9])",
                NonZeroBaseline,
                1,
            ),
            (
                "category axis",
                "px.bar(orientation='h', range_y=[5,9])",
                NonZeroBaseline,
                0,
            ),
            (
                "horizontal matplotlib",
                "ax.barh(labels, values)\nax.set_xlim(left=5)",
                NonZeroBaseline,
                1,
            ),
            (
                "matplotlib log",
                "plt.bar(x,y)\nplt.yscale('log')",
                LogScaleBars,
                1,
            ),
            (
                "altair domain",
                "alt.Chart(df).mark_bar().encode(y=alt.Y('v',scale=alt.Scale(domain=[2,10])))",
                NonZeroBaseline,
                1,
            ),
            (
                "separate altair line",
                "alt.Chart(df).mark_bar()\nalt.Chart(df).mark_line().encode(y=alt.Y('v',scale=alt.Scale(type='log')))",
                LogScaleBars,
                0,
            ),
        ] {
            let facts = lower_python_source(Path::new("chart.py"), source);
            assert_eq!(finding_count(facts, rule), expected, "{case}");
        }
    }

    #[test]
    fn chart_signal_boundaries() {
        for (source, rule, expected) in [
            ("plt.plot(x,y)\nax.twinx()", DualAxis, 1),
            ("px.line(df,secondary_y=False)", DualAxis, 0),
            ("px.bar(df,error_y='sd')", DynamitePlot, 1),
            ("px.scatter(df,error_y='sd')", DynamitePlot, 0),
            (
                "plt.imshow(data,cmap='nipy_spectral')",
                RainbowColorscale,
                1,
            ),
            ("plt.imshow(data,cmap='Spectral')", RainbowColorscale, 0),
        ] {
            let facts = lower_python_source(Path::new("chart.py"), source);
            assert_eq!(finding_count(facts, rule), expected, "{source}");
        }
    }
}
