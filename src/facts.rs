//! Unified, backend-neutral `FactView` IR lowered from all four `xpv` frontends:
//! headless Chrome DOM (`probe.js`), library adapters (`probe_facts.js`),
//! Python tree-sitter AST (`ast_py`), and TypeScript/JS tree-sitter AST (`ast_ts`).

use crate::ir::RuleSource;
use crate::report::{DomMetrics, MeasuredFigure, MeasuredText, PageRect};

/// Static-source language provenance for lowered AST facts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AstLang {
    Python,
    TypeScript,
}

impl AstLang {
    pub(crate) const fn rule_source(self) -> RuleSource {
        match self {
            Self::Python => RuleSource::AstPy,
            Self::TypeScript => RuleSource::AstTs,
        }
    }
}

/// Strictly typed data-integrity or table-style signal extracted from source AST.
#[derive(Debug, Clone)]
pub(crate) enum AstSignalKind {
    NonZeroBaseline {
        measured: String,
        fix: &'static str,
    },
    LogScaleBars {
        measured: &'static str,
        fix: &'static str,
    },
    DualAxis {
        measured: String,
        fix: &'static str,
    },
    ExtraDimensions {
        measured: &'static str,
        fix: &'static str,
    },
    PieChart {
        measured: &'static str,
        fix: &'static str,
    },
    DynamitePlot,
    RainbowColorscale {
        token: String,
        fix: &'static str,
    },
    TableVerticalRules,
    TableZebraStriping,
}

/// Whether lowercase text holds a `Source:`, `Data:` or `Note:` label followed by
/// whitespace, so `data:image/png` URIs and `metadata:` keys do not count as source notes.
pub(crate) fn is_source_label(lower: &str) -> bool {
    ["source:", "sources:", "data:", "note:", "notes:"]
        .iter()
        .any(|label| {
            lower.match_indices(label).any(|(at, _)| {
                let starts_word = lower[..at]
                    .chars()
                    .next_back()
                    .is_none_or(|c| !c.is_ascii_alphanumeric());
                let rest = &lower[at + label.len()..];
                starts_word && rest.chars().next().is_none_or(char::is_whitespace)
            })
        })
}

/// One line-anchored AST observation produced by a thin language frontend.
#[derive(Debug, Clone)]
pub(crate) struct AstSignal {
    pub(crate) line: usize,
    pub(crate) kind: AstSignalKind,
}

/// Normalized static-source facts lowered from `ast_py` or `ast_ts`.
#[derive(Debug, Clone)]
pub(crate) struct AstFacts {
    pub(crate) file: String,
    pub(crate) lang: AstLang,
    pub(crate) has_viz_or_table: bool,
    pub(crate) has_source_note: bool,
    pub(crate) signals: Vec<AstSignal>,
}

/// Lowered rendered-page facts combining DOM elements and canvas `virtual_texts`.
#[derive(Debug)]
pub(crate) struct DomView<'a> {
    pub(crate) metrics: &'a DomMetrics,
    /// Unified text runs: DOM text items plus positioned canvas `virtual_texts`.
    pub(crate) texts: Vec<MeasuredText>,
    /// Per-figure aggregated text strings (DOM text, canvas strings, title, caption).
    pub(crate) figure_texts: Vec<Vec<String>>,
}

impl<'a> DomView<'a> {
    /// Lowers raw `DomMetrics` into a unified `DomView` once per inspection.
    pub(crate) fn lower(metrics: &'a DomMetrics) -> Self {
        let texts = lower_texts_with_canvas(metrics);
        let figure_texts = metrics
            .figures
            .iter()
            .enumerate()
            .map(|(index, fig)| lower_figure_texts(metrics, fig, index))
            .collect();
        Self {
            metrics,
            texts,
            figure_texts,
        }
    }
}

/// Single unified view consumed by typed `xpv` rules across rendered and static targets.
#[derive(Debug)]
pub(crate) enum FactView<'a> {
    Dom(DomView<'a>),
    Ast(&'a AstFacts),
}

impl<'a> FactView<'a> {
    /// Lowers rendered `DomMetrics` into a `FactView::Dom`.
    pub(crate) fn from_dom(metrics: &'a DomMetrics) -> Self {
        Self::Dom(DomView::lower(metrics))
    }

    /// Wraps lowered `AstFacts` into a `FactView::Ast`.
    pub(crate) const fn from_ast(facts: &'a AstFacts) -> Self {
        Self::Ast(facts)
    }
}

/// DOM text plus text that canvas libraries report with a page box, so the same text
/// rules (size, angle, contrast, clipping, collisions) cover canvas charts.
fn lower_texts_with_canvas(metrics: &DomMetrics) -> Vec<MeasuredText> {
    let mut texts = metrics.text_items.clone();
    for (index, figure) in metrics.figures.iter().enumerate() {
        let Some(facts) = &figure.facts else { continue };
        for vt in &facts.virtual_texts {
            let (Some(x), Some(y), Some(width), Some(height)) = (vt.x, vt.y, vt.width, vt.height)
            else {
                continue;
            };
            texts.push(MeasuredText {
                selector: format!("{} canvas text", figure.selector),
                text: vt.text.clone(),
                x,
                y,
                width,
                height,
                lines: vec![[x, y, width, height]],
                clip: Some(PageRect {
                    x: figure.x,
                    y: figure.y,
                    width: figure.width,
                    height: figure.height,
                }),
                font_size_px: vt.font_size_px,
                font_weight: 400.0,
                color: vt.color.clone(),
                background: facts
                    .background
                    .clone()
                    .unwrap_or_else(|| "rgb(255, 255, 255)".to_string()),
                rotation_deg: vt.rotation_deg,
                is_svg: true,
                is_code: false,
                figure: Some(index),
                visible: None,
            });
        }
    }
    texts
}

/// Every string drawn in or attached to a figure: DOM text, canvas text, title, and caption.
fn lower_figure_texts(metrics: &DomMetrics, figure: &MeasuredFigure, index: usize) -> Vec<String> {
    let mut texts: Vec<String> = metrics
        .text_items
        .iter()
        .filter(|t| t.figure == Some(index))
        .map(|t| t.text.clone())
        .collect();
    if let Some(facts) = &figure.facts {
        texts.extend(facts.texts.iter().cloned());
        texts.extend(facts.title.iter().cloned());
    }
    texts.extend(figure.caption.iter().cloned());
    texts
}
