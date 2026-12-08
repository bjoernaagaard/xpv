//! Focused Python AST data-integrity checks (Plotly, Matplotlib, Seaborn, Altair, Great Tables).

use std::path::Path;
use std::sync::LazyLock;

use ast_grep_core::AstGrep;
use ast_grep_language::SupportLang;
use regex::Regex;

use crate::catalog::{BookCatalog, Tier};
use crate::ir::{FindingId, RuleSource};
use crate::report::{DefectRule, VisualDefect, dedup_defects};

#[expect(clippy::expect_used, reason = "compile-time constant regex")]
static NUM_LIST_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:range_y|range_x|range|domain|ylim|set_ylim)\s*[=(]\s*[\[(]\s*(-?\d+(?:\.\d+)?)\s*,",
    )
    .expect("valid regex")
});

#[expect(clippy::expect_used, reason = "compile-time constant regex")]
static RAINBOW_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)['"](?:jet|rainbow|hsv|turbo|gist_rainbow|nipy_spectral|portland)['"]"#)
        .expect("valid regex")
});

struct PyScanContext<'a> {
    file: String,
    catalog: &'a BookCatalog,
    has_bar: bool,
    has_chart_call: bool,
    has_source_note: bool,
    defects: Vec<VisualDefect>,
}

impl<'a> PyScanContext<'a> {
    fn new(path: &Path, catalog: &'a BookCatalog) -> Self {
        Self {
            file: path.display().to_string(),
            catalog,
            has_bar: false,
            has_chart_call: false,
            has_source_note: false,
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
                source: RuleSource::AstPy,
                fix,
            },
            format!("{}:{line}", self.file),
            measured,
        ));
    }

    fn check_call(&mut self, line: usize, call: &str) {
        self.check_bar_axis_rules(line, call);
        self.check_dual_axis_and_3d(line, call);
        self.check_pie_and_dynamite(line, call);
    }

    fn check_bar_axis_rules(&mut self, line: usize, call: &str) {
        if !self.has_bar {
            return;
        }
        if let Some(caps) = NUM_LIST_RE.captures(call)
            && let Ok(lo) = caps[1].parse::<f64>()
            && lo > 0.0
        {
            self.push(
                FindingId::NonZeroBaseline,
                Tier::Wrong,
                line,
                (
                    format!("bar chart axis starts at {lo} instead of 0"),
                    "Start bar-chart quantitative axes at 0, or switch to a dot/line plot when comparing small differences.",
                ),
            );
        }
        if is_log_scale_call(call) {
            self.push(
                FindingId::LogScaleBars,
                Tier::Wrong,
                line,
                (
                    "bar chart drawn on a logarithmic axis".to_string(),
                    "Use points (dot plot or scatter) on logarithmic scales because bar length requires a zero baseline.",
                ),
            );
        }
    }

    fn check_dual_axis_and_3d(&mut self, line: usize, call: &str) {
        if is_dual_axis_call(call) {
            self.push(
                FindingId::DualAxis,
                Tier::Wrong,
                line,
                (
                    "dual independent y-axes detected".to_string(),
                    "Replace dual axes with stacked small-multiple panels or indexed percentage change.",
                ),
            );
        }
        if is_3d_call(call) {
            self.push(
                FindingId::ExtraDimensions,
                Tier::Wrong,
                line,
                (
                    "3D projection used for quantitative display".to_string(),
                    "Use a 2D view (small multiples, contour, or heatmap) to avoid perspective distortion.",
                ),
            );
        }
    }

    fn check_pie_and_dynamite(&mut self, line: usize, call: &str) {
        if call.contains("px.pie(")
            || call.contains("go.Pie(")
            || call.contains(".pie(")
            || call.contains("mark_arc(")
        {
            self.push(
                FindingId::PieChart,
                Tier::Bad,
                line,
                (
                    "pie/arc chart encodes values as angle/area".to_string(),
                    "Replace with a sorted horizontal bar or dot chart on a common baseline.",
                ),
            );
        }
        if is_bar_call(call) && (call.contains("error_y=") || call.contains("yerr=")) {
            self.push(
                FindingId::DynamitePlot,
                Tier::Bad,
                line,
                (
                    "bar chart with error bars hides distribution shape".to_string(),
                    "Show raw points with a point-interval or violin/strip summary instead of a dynamite plot.",
                ),
            );
        }
    }
}

/// Analyzes Python visualization source using tree-sitter (`ast-grep`) for data-integrity defects.
pub(crate) fn analyze_python_source(
    path: &Path,
    source: &str,
    catalog: &BookCatalog,
) -> Vec<VisualDefect> {
    let grep = AstGrep::new(source, SupportLang::Python);
    let root = grep.root();
    let mut ctx = PyScanContext::new(path, catalog);
    let mut call_nodes = Vec::new();

    for node in root.dfs() {
        let kind = node.kind();
        let text = node.text();
        let line = node.start_pos().line() + 1;

        if kind == "call" {
            if is_bar_call(&text) {
                ctx.has_bar = true;
                ctx.has_chart_call = true;
            } else if is_chart_call(&text) {
                ctx.has_chart_call = true;
            }
            if is_source_note_call(&text) {
                ctx.has_source_note = true;
            }
            call_nodes.push((line, text.to_string()));
        } else if kind == "string" {
            let lower = text.to_ascii_lowercase();
            if lower.contains("source:") || lower.contains("data:") || lower.contains("note:") {
                ctx.has_source_note = true;
            }
            if RAINBOW_RE.is_match(&text) {
                ctx.push(
                    FindingId::RainbowColorscale,
                    Tier::Bad,
                    line,
                    (
                        format!("non-monotonic rainbow scale {}", text.trim()),
                        "Switch to a perceptually uniform colorscale such as viridis, cividis, or plasma.",
                    ),
                );
            }
        }
    }

    for (line, call) in &call_nodes {
        ctx.check_call(*line, call);
    }

    if ctx.has_chart_call && !ctx.has_source_note {
        ctx.push(
            FindingId::MissingSource,
            Tier::Ugly,
            1,
            (
                "no data source or caption annotation found".to_string(),
                "Add a short source note naming the dataset and time window.",
            ),
        );
    }

    dedup_defects(ctx.defects)
}

fn is_dual_axis_call(call: &str) -> bool {
    call.contains("secondary_y=True")
        || call.contains("secondary_y = True")
        || call.contains(".twinx(")
        || call.contains(".twiny(")
        || call.contains("yaxis2=")
        || (call.contains("resolve_scale(") && call.contains("independent"))
}

fn is_log_scale_call(call: &str) -> bool {
    call.contains("log_y=True")
        || call.contains("log_x=True")
        || call.contains("yscale(\"log\"")
        || call.contains("yscale('log'")
        || call.contains("type=\"log\"")
        || call.contains("type='log'")
}

fn is_3d_call(call: &str) -> bool {
    call.contains("projection=\"3d\"")
        || call.contains("projection='3d'")
        || call.contains("Scatter3d(")
        || call.contains("Surface(")
        || call.contains("Mesh3d(")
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
