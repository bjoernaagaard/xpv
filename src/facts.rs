//! Static chart signals and rendered text measurements for the rule engine.

use std::borrow::Cow;
use std::sync::LazyLock;

use regex::Regex;

use crate::ir::RuleSource;
use crate::probe_metrics::{DomMetrics, MeasuredFigure, MeasuredText, PageRect, VirtualText};

/// Bar values run along the x axis for horizontal bars and y for vertical bars.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ValueAxis {
    X,
    Y,
}

impl ValueAxis {
    /// Axis letter in Python plotting APIs.
    pub(crate) const fn letter(self) -> &'static str {
        match self {
            Self::X => "x",
            Self::Y => "y",
        }
    }

    /// Axis keys for `ECharts`, Chart.js, Observable Plot, `uPlot` and Nivo.
    pub(crate) const fn ts_keys(self) -> &'static [&'static str] {
        match self {
            Self::Y => &["y", "yAxis", "yaxis", "y1", "valueScale"],
            Self::X => &["x", "xAxis", "xaxis", "x1", "valueScale"],
        }
    }
}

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
    StepFunctionInterpolation,
    RainbowColorscale {
        token: String,
        fix: &'static str,
    },
    TableVerticalRules,
    TableZebraStriping,
}

/// Match source notes in mixed-case text while excluding `data:image/png` and `metadata:`.
pub(crate) fn has_source_note(text: &str) -> bool {
    static LABEL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:(?:sources?|notes?):(?:\s|$)|data:\s|source[sd]?(?:[^\w:]|$)|(?:data\s+(?:from|by)|courtesy|based\s+on)\b)")
            .expect("valid source label regex")
    });
    LABEL.is_match(text)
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
    pub(crate) signals: Vec<AstSignal>,
}

/// Lowered rendered-page facts combining DOM elements and canvas `virtual_texts`.
#[derive(Debug)]
pub(crate) struct DomView<'a> {
    pub(crate) metrics: &'a DomMetrics,
    /// Unified text runs: DOM text items plus positioned canvas `virtual_texts`.
    pub(crate) texts: Cow<'a, [MeasuredText]>,
    /// Per-figure aggregated text strings (DOM text, canvas strings, title, caption).
    pub(crate) figure_texts: Vec<Vec<&'a str>>,
}

impl<'a> DomView<'a> {
    /// Borrow DOM runs until a positioned canvas label needs to join them.
    pub(crate) fn lower(metrics: &'a DomMetrics) -> Self {
        let mut texts = Cow::Borrowed(metrics.text_items.as_slice());
        let mut figure_texts = vec![Vec::new(); metrics.figures.len()];
        for item in &metrics.text_items {
            if let Some(group) = item.figure.and_then(|index| figure_texts.get_mut(index)) {
                group.push(item.text.as_str());
            }
        }
        for (index, figure) in metrics.figures.iter().enumerate() {
            let group = &mut figure_texts[index];
            if let Some(facts) = figure.valid_facts() {
                group.extend(facts.texts.iter().map(String::as_str));
                group.extend(facts.title.as_deref());
                let background = facts.background.as_deref().unwrap_or("rgb(255, 255, 255)");
                for label in &facts.virtual_texts {
                    if let Some(run) = positioned_canvas_text(figure, index, label, background) {
                        texts.to_mut().push(run);
                    }
                }
            }
            group.extend(figure.caption.as_deref());
        }
        Self {
            metrics,
            texts,
            figure_texts,
        }
    }
}

fn positioned_canvas_text(
    figure: &MeasuredFigure,
    index: usize,
    label: &VirtualText,
    background: &str,
) -> Option<MeasuredText> {
    let (x, y, width, height) = (label.x?, label.y?, label.width?, label.height?);
    Some(MeasuredText {
        selector: format!("{} canvas text", figure.selector),
        text: label.text.clone(),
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
        font_size_px: label.font_size_px,
        font_weight: 400.0,
        color: label.color.clone(),
        background: background.to_owned(),
        rotation_deg: label.rotation_deg,
        is_svg: true,
        is_code: false,
        figure: Some(index),
        visible: None,
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn source_label_boundaries() {
        for (text, expected) in [
            ("Source: X", true),
            ("Source:", true),
            ("(SoUrCeS: survey)", true),
            ("Note: y", true),
            ("Note:", true),
            ("Data: archive", true),
            ("Data:", false),
            ("Data from survey", true),
            ("Data by A", true),
            ("Courtesy of A", true),
            ("Based on estimates", true),
            ("Sourced from A", true),
            ("resource: archive", false),
            ("data:image/png", false),
            ("metadata: x", false),
            ("source:X", false),
            ("", false),
        ] {
            assert_eq!(super::has_source_note(text), expected, "{text:?}");
        }
    }
}
