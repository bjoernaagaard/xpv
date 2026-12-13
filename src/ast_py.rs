//! Python tree-sitter frontend lowering visualization source into typed [`AstFacts`].
//! Covers Plotly, Matplotlib, Seaborn, Altair, and Great Tables.
//!
//! Every check reads tree-sitter structure (callee, keyword arguments, dictionary pairs),
//! never raw text, and axis checks are scoped to the chart they belong to: the receiver
//! variable a bar chart was assigned to, and the method calls made on that receiver.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use ast_grep_core::AstGrep;
use ast_grep_core::tree_sitter::StrDoc;
use ast_grep_language::SupportLang;

use crate::facts::{AstFacts, AstLang, AstSignal, AstSignalKind, is_source_label};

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
const NOTE_CALLS: &[&str] = &["tab_source_note", "add_annotation", "figtext"];

/// Value axis of a bar chart: `y` for vertical bars, `x` for horizontal ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ValueAxis {
    X,
    Y,
}

impl ValueAxis {
    const fn letter(self) -> &'static str {
        match self {
            Self::X => "x",
            Self::Y => "y",
        }
    }
}

/// Resolves import aliases (`import plotly.express as pe`) to canonical module names.
struct Aliases {
    modules: BTreeMap<String, &'static str>,
    functions: BTreeMap<String, String>,
}

impl Aliases {
    fn collect(root: &Node<'_>) -> Self {
        let mut modules: BTreeMap<String, &'static str> = [
            ("px", "px"),
            ("go", "go"),
            ("plt", "plt"),
            ("sns", "sns"),
            ("alt", "alt"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect();
        let mut functions = BTreeMap::new();
        for node in root.dfs() {
            match node.kind().as_ref() {
                "import_statement" => {
                    for name in node.field_children("name") {
                        let (dotted, alias) = split_alias(&name);
                        if let Some(canon) = canonical_module(&dotted) {
                            modules.insert(alias.unwrap_or(dotted), canon);
                        }
                    }
                }
                "import_from_statement" => {
                    let Some(module) = node.field("module_name").map(|m| m.text().to_string())
                    else {
                        continue;
                    };
                    let canon = canonical_module(&module);
                    for name in node.field_children("name") {
                        let (item, alias) = split_alias(&name);
                        let local = alias.unwrap_or_else(|| item.clone());
                        if let Some(canon) = canonical_module(&format!("{module}.{item}")) {
                            modules.insert(local, canon);
                        } else if let Some(canon) = canon {
                            functions.insert(local, format!("{canon}.{item}"));
                        }
                    }
                }
                _ => {}
            }
        }
        Self { modules, functions }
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

/// One call site with its resolved callee and, for method calls, its receiver text.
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
        kwargs(&self.node)
            .into_iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value)
    }

    /// Bar charts drawn by this call and the axis that carries their values.
    fn bar_axis(&self) -> Option<ValueAxis> {
        let horizontal = self
            .kwarg("orientation")
            .is_some_and(|v| string_value(&v).as_deref() == Some("h"));
        let vertical_bar = self.is("px.bar")
            || self.is("go.Bar")
            || self.is("sns.barplot")
            || self.is_method("mark_bar")
            || self.is_method("bar");
        if self.is_method("barh") || ((self.is("px.bar") || self.is("go.Bar")) && horizontal) {
            Some(ValueAxis::X)
        } else if vertical_bar {
            Some(ValueAxis::Y)
        } else {
            None
        }
    }
}

fn kwargs<'a>(call: &Node<'a>) -> Vec<(String, Node<'a>)> {
    let Some(args) = call.field("arguments") else {
        return Vec::new();
    };
    args.children()
        .filter(|n| n.kind() == "keyword_argument")
        .filter_map(|n| Some((n.field("name")?.text().to_string(), n.field("value")?)))
        .collect()
}

fn positional<'a>(call: &Node<'a>) -> Vec<Node<'a>> {
    call.field("arguments").map_or_else(Vec::new, |args| {
        args.children()
            .filter(|n| {
                n.is_named() && !matches!(n.kind().as_ref(), "keyword_argument" | "comment")
            })
            .collect()
    })
}

/// Entries of a `{...}` literal or a `dict(...)` call, keyed by string.
fn mapping<'a>(node: &Node<'a>) -> Vec<(String, Node<'a>)> {
    match node.kind().as_ref() {
        "dictionary" => node
            .children()
            .filter(|n| n.kind() == "pair")
            .filter_map(|n| Some((string_value(&n.field("key")?)?, n.field("value")?)))
            .collect(),
        "call" if node.field("function").is_some_and(|f| f.text() == "dict") => kwargs(node),
        _ => Vec::new(),
    }
}

fn string_value(node: &Node<'_>) -> Option<String> {
    (node.kind() == "string").then(|| {
        node.children()
            .filter(|c| c.kind() == "string_content")
            .map(|c| c.text().to_string())
            .collect()
    })
}

fn number_value(node: &Node<'_>) -> Option<f64> {
    match node.kind().as_ref() {
        "integer" | "float" => node.text().replace('_', "").parse().ok(),
        "unary_operator" => node.text().replace(' ', "").parse().ok(),
        _ => None,
    }
}

/// First element of a `[lo, hi]` or `(lo, hi)` literal.
fn range_start(node: &Node<'_>) -> Option<f64> {
    if !matches!(node.kind().as_ref(), "list" | "tuple") {
        return None;
    }
    node.children()
        .find(|c| c.is_named() && c.kind() != "comment")
        .and_then(|c| number_value(&c))
}

fn is_true(node: &Node<'_>) -> bool {
    node.kind() == "true"
}

/// Figure key a bar call belongs to: the variable it is assigned to, the receiver of the
/// `add_trace`/`add_bar` call it is passed to, or the receiver of `ax.bar(...)`.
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
                        .children()
                        .find(ast_grep_core::Node::is_named)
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

struct PyLowerer {
    has_chart_call: bool,
    has_source_note: bool,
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

    /// Range and scale keyword arguments passed straight to a bar constructor.
    fn inspect_bar_kwargs(&mut self, call: &Call<'_>, axis: ValueAxis) {
        let a = axis.letter();
        if let Some(lo) = call
            .kwarg(&format!("range_{a}"))
            .and_then(|v| range_start(&v))
            && lo > 0.0
        {
            self.non_zero(call.line(), lo, axis);
        }
        if call.kwarg(&format!("log_{a}")).is_some_and(|v| is_true(&v)) {
            self.log_bars(call.line());
        }
    }

    /// Axis settings made through a method call on a bar chart's figure or axes.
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
            self.inspect_axis_mapping(&kwargs(&call.node), line, axis);
        } else if method == "update_layout" {
            for (key, value) in kwargs(&call.node) {
                if key == format!("{a}axis") {
                    self.inspect_axis_mapping(&mapping(&value), line, axis);
                } else if key == format!("{a}axis_range")
                    && let Some(lo) = range_start(&value)
                    && lo > 0.0
                {
                    self.non_zero(line, lo, axis);
                } else if key == format!("{a}axis_type")
                    && string_value(&value).as_deref() == Some("log")
                {
                    self.log_bars(line);
                }
            }
        } else if method == set_lim || method == lim {
            let lo = positional(&call.node)
                .first()
                .and_then(|first| number_value(first).or_else(|| range_start(first)))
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
            && positional(&call.node)
                .first()
                .and_then(string_value)
                .is_some_and(|s| s == "log" || s == "symlog")
        {
            self.log_bars(line);
        }
    }

    fn inspect_axis_mapping(
        &mut self,
        entries: &[(String, Node<'_>)],
        line: usize,
        axis: ValueAxis,
    ) {
        for (key, value) in entries {
            if key == "range"
                && let Some(lo) = range_start(value)
                && lo > 0.0
            {
                self.non_zero(line, lo, axis);
            } else if key == "type" && string_value(value).as_deref() == Some("log") {
                self.log_bars(line);
            }
        }
    }

    fn inspect_unscoped(&mut self, call: &Call<'_>) {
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
        if call.bar_axis().is_some()
            && ["error_y", "error_x", "yerr", "xerr"]
                .iter()
                .any(|k| call.kwarg(k).is_some())
        {
            self.push(line, AstSignalKind::DynamitePlot);
        }
        if NOTE_CALLS.iter().any(|m| call.is_method(m))
            || call.kwarg("caption").is_some()
            || call.kwarg("subtitle").is_some()
        {
            self.has_source_note = true;
        }
        if call.canon.as_deref().is_some_and(|c| {
            ["px.", "go.", "plt.", "sns.", "alt.", "gt."]
                .iter()
                .any(|p| c.starts_with(p))
        }) || call.bar_axis().is_some()
        {
            self.has_chart_call = true;
        }
    }

    fn inspect_string(&mut self, node: &Node<'_>) {
        let Some(content) = string_value(node) else {
            return;
        };
        let lower = content.trim().to_ascii_lowercase();
        if is_source_label(&lower) {
            self.has_source_note = true;
        }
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

fn is_dual_axis(call: &Call<'_>) -> bool {
    if call.kwarg("secondary_y").is_some_and(|v| is_true(&v))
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
                && n.field("value").is_some_and(|v| is_true(&v))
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

/// Lowers Python visualization source into backend-neutral [`AstFacts`].
pub(crate) fn lower_python_source(path: &Path, source: &str) -> AstFacts {
    let grep = AstGrep::new(source, SupportLang::Python);
    let root = grep.root();
    let aliases = Aliases::collect(&root);
    let mut lowerer = PyLowerer {
        has_chart_call: false,
        has_source_note: false,
        signals: Vec::new(),
    };
    let mut calls = Vec::new();
    for node in root.dfs() {
        match node.kind().as_ref() {
            "call" => calls.extend(Call::new(node, &aliases)),
            "string" => lowerer.inspect_string(&node),
            _ => {}
        }
    }

    let mut bar_figures: BTreeMap<String, ValueAxis> = BTreeMap::new();
    let mut altair_bar_statements = BTreeSet::new();
    for call in &calls {
        lowerer.inspect_unscoped(call);
        let Some(axis) = call.bar_axis() else {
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
            bar_figures.insert(key, axis);
        }
    }
    for call in &calls {
        let receiver = call.receiver.clone().or_else(|| {
            call.canon
                .as_deref()
                .filter(|c| c.starts_with("plt."))
                .map(|_| "plt".to_owned())
        });
        if let Some(axis) = receiver.and_then(|r| bar_figures.get(&r).copied()) {
            lowerer.inspect_axis_call(call, axis);
        }
    }
    inspect_altair_scales(&mut lowerer, &calls, &altair_bar_statements);

    AstFacts {
        file: path.display().to_string(),
        lang: AstLang::Python,
        has_viz_or_table: lowerer.has_chart_call,
        has_source_note: lowerer.has_source_note,
        signals: lowerer.signals,
    }
}
