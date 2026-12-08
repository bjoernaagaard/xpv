//! Thin Python tree-sitter frontend lowering source files into typed [`AstFacts`].
//! Covers Plotly, Matplotlib, Seaborn, Altair, and Great Tables.

use std::path::Path;
use std::sync::LazyLock;

use ast_grep_core::AstGrep;
use ast_grep_language::SupportLang;
use regex::Regex;

use crate::facts::{AstFacts, AstLang, AstSignal, AstSignalKind};

#[expect(clippy::expect_used, reason = "compile-time constant regex")]
static NUM_LIST_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(?:range_y|range_x|range|domain|ylim|set_ylim)\s*[=(]\s*[\[(]\s*(-?\d+(?:\.\d+)?)\s*,",
    )
    .expect("valid regex")
});

#[expect(clippy::expect_used, reason = "compile-time constant regex")]
static RAINBOW_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)['"](?:jet|rainbow|hsv|turbo|gist_rainbow|nipy_spectral|portland)['"]"#)
        .expect("valid regex")
});

struct PyLowerer {
    has_bar: bool,
    has_chart_call: bool,
    has_source_note: bool,
    signals: Vec<AstSignal>,
}

impl PyLowerer {
    const fn new() -> Self {
        Self {
            has_bar: false,
            has_chart_call: false,
            has_source_note: false,
            signals: Vec::new(),
        }
    }

    fn push(&mut self, line: usize, kind: AstSignalKind) {
        self.signals.push(AstSignal { line, kind });
    }

    fn inspect_call(&mut self, line: usize, call: &str) {
        self.inspect_bar_axis(line, call);
        self.inspect_dual_axis_and_3d(line, call);
        self.inspect_pie_and_dynamite(line, call);
    }

    fn inspect_bar_axis(&mut self, line: usize, call: &str) {
        if !self.has_bar {
            return;
        }
        if let Some(caps) = NUM_LIST_RE.captures(call)
            && let Ok(lo) = caps[1].parse::<f64>()
            && lo > 0.0
        {
            self.push(
                line,
                AstSignalKind::NonZeroBaseline {
                    measured: format!("bar chart axis starts at {lo} instead of 0"),
                    fix: "Start bar-chart quantitative axes at 0, or switch to a dot/line plot when comparing small differences.",
                },
            );
        }
        if is_log_scale_call(call) {
            self.push(
                line,
                AstSignalKind::LogScaleBars {
                    measured: "bar chart drawn on a logarithmic axis",
                    fix: "Use points (dot plot or scatter) on logarithmic scales because bar length requires a zero baseline.",
                },
            );
        }
    }

    fn inspect_dual_axis_and_3d(&mut self, line: usize, call: &str) {
        if is_dual_axis_call(call) {
            self.push(
                line,
                AstSignalKind::DualAxis {
                    measured: "dual independent y-axes detected".to_string(),
                    fix: "Replace dual axes with stacked small-multiple panels or indexed percentage change.",
                },
            );
        }
        if is_3d_call(call) {
            self.push(
                line,
                AstSignalKind::ExtraDimensions {
                    measured: "3D projection used for quantitative display",
                    fix: "Use a 2D view (small multiples, contour, or heatmap) to avoid perspective distortion.",
                },
            );
        }
    }

    fn inspect_pie_and_dynamite(&mut self, line: usize, call: &str) {
        if call.contains("px.pie(")
            || call.contains("go.Pie(")
            || call.contains(".pie(")
            || call.contains("mark_arc(")
        {
            self.push(
                line,
                AstSignalKind::PieChart {
                    measured: "pie/arc chart encodes values as angle/area",
                    fix: "Replace with a sorted horizontal bar or dot chart on a common baseline.",
                },
            );
        }
        if is_bar_call(call) && (call.contains("error_y=") || call.contains("yerr=")) {
            self.push(line, AstSignalKind::DynamitePlot);
        }
    }
}

/// Lowers Python visualization source into backend-neutral [`AstFacts`].
pub(crate) fn lower_python_source(path: &Path, source: &str) -> AstFacts {
    let grep = AstGrep::new(source, SupportLang::Python);
    let root = grep.root();
    let mut lowerer = PyLowerer::new();
    let mut call_nodes = Vec::new();

    for node in root.dfs() {
        let kind = node.kind();
        let text = node.text();
        let line = node.start_pos().line() + 1;

        if kind == "call" {
            if is_bar_call(&text) {
                lowerer.has_bar = true;
                lowerer.has_chart_call = true;
            } else if is_chart_call(&text) {
                lowerer.has_chart_call = true;
            }
            if is_source_note_call(&text) {
                lowerer.has_source_note = true;
            }
            call_nodes.push((line, text.to_string()));
        } else if kind == "string" {
            let lower = text.to_ascii_lowercase();
            if lower.contains("source:") || lower.contains("data:") || lower.contains("note:") {
                lowerer.has_source_note = true;
            }
            if RAINBOW_RE.is_match(&text) {
                lowerer.push(
                    line,
                    AstSignalKind::RainbowColorscale {
                        token: text.trim().to_string(),
                        fix: "Switch to a perceptually uniform colorscale such as viridis, cividis, or plasma.",
                    },
                );
            }
        }
    }

    for (line, call) in &call_nodes {
        lowerer.inspect_call(*line, call);
    }

    AstFacts {
        file: path.display().to_string(),
        lang: AstLang::Python,
        has_viz_or_table: lowerer.has_chart_call,
        has_source_note: lowerer.has_source_note,
        signals: lowerer.signals,
    }
}

fn is_dual_axis_call(call: &str) -> bool {
    call.contains("secondary_y=True")
        || call.contains("secondary_y = True")
        || call.contains(".twinx(")
        || call.contains(".twiny(")
        || call.contains("yaxis2=")
        || (call.contains("resolve_scale(")
            && (call.contains("y=\"independent\"")
                || call.contains("y='independent'")
                || call.contains("y = \"independent\"")
                || call.contains("y = 'independent'")))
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
