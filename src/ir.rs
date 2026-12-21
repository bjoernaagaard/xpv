//! Strictly typed Intermediate Representation (IR) for `xpv` findings, chart/table
//! semantics, and physical/perceptual measurement units.
//!
//! Wire serialization stays kebab-case / lowercase JSON compatible with `probe.js`,
//! `probe_facts.js`, and `LookReport` schema v1.

use std::fmt;
use std::str::FromStr;

use anyhow::{Context as _, bail};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

include!(concat!(env!("OUT_DIR"), "/finding_ids.rs"));

pub(crate) const DEFAULT_VIEWPORT: &str = "1280x720";
pub(crate) const MIN_VIEWPORT_PX: u32 = 100;
pub(crate) const MAX_VIEWPORT_PX: u32 = 16_384;

/// Validated browser viewport dimensions in CSS pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Viewport {
    pub(crate) width: u32,
    pub(crate) height: u32,
}

impl FromStr for Viewport {
    type Err = anyhow::Error;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        let Some((w, h)) = raw.split_once(['x', 'X']) else {
            bail!(
                "xpv look invalid --viewport '{raw}': expected WIDTHxHEIGHT such as {DEFAULT_VIEWPORT}"
            );
        };
        let width: u32 = w
            .trim()
            .parse()
            .with_context(|| format!("xpv look invalid viewport width in '{raw}'"))?;
        let height: u32 = h
            .trim()
            .parse()
            .with_context(|| format!("xpv look invalid viewport height in '{raw}'"))?;
        if width.min(height) < MIN_VIEWPORT_PX {
            bail!(
                "xpv look viewport '{raw}' is too small (minimum {MIN_VIEWPORT_PX}x{MIN_VIEWPORT_PX})"
            );
        }
        if width.max(height) > MAX_VIEWPORT_PX {
            bail!(
                "xpv look viewport '{raw}' is too large (maximum {MAX_VIEWPORT_PX}x{MAX_VIEWPORT_PX})"
            );
        }
        Ok(Self { width, height })
    }
}

impl Default for Viewport {
    fn default() -> Self {
        DEFAULT_VIEWPORT
            .parse()
            .expect("default viewport must be within bounds")
    }
}

impl fmt::Display for Viewport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}x{}", self.width, self.height)
    }
}

/// Provenance layer that emitted a [`crate::report::VisualDefect`].
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum RuleSource {
    Dom,
    Figure,
    AstPy,
    AstTs,
}

impl RuleSource {
    /// Wire-compatible kebab-case label (`"dom"`, `"figure"`, `"ast-py"`, `"ast-ts"`).
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Dom => "dom",
            Self::Figure => "figure",
            Self::AstPy => "ast-py",
            Self::AstTs => "ast-ts",
        }
    }
}

impl fmt::Display for RuleSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Top-level rendering container kind of a measured figure.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub(crate) enum FigureKind {
    Svg,
    Canvas,
    Table,
    Img,
    Html,
    #[default]
    #[serde(other)]
    Unknown,
}

/// Coordinate dimension of a Cartesian axis.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub(crate) enum AxisDim {
    X,
    Y,
    #[default]
    #[serde(other)]
    Unknown,
}

impl AxisDim {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::X => "x",
            Self::Y => "y",
            Self::Unknown => "unknown",
        }
    }
}

impl fmt::Display for AxisDim {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Placement side of an axis relative to its panel.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub(crate) enum AxisSide {
    Left,
    Right,
    Top,
    Bottom,
    #[default]
    #[serde(other)]
    Unknown,
}

/// Mathematical scale type of an axis.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub(crate) enum ScaleKind {
    Linear,
    Log,
    Band,
    Time,
    #[default]
    #[serde(other)]
    Unknown,
}

/// Size-channel encoding mode for bubble/point marks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub(crate) enum SizeMode {
    Diameter,
    Area,
    #[default]
    #[serde(other)]
    Unknown,
}

/// Typed visual mark geometry family reported by backend adapters.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub(crate) enum MarkKind {
    Bar,
    Area,
    Ribbon,
    #[serde(rename = "interpolated_step")]
    InterpolatedStep,
    #[serde(rename = "unreferenced_axis")]
    UnreferencedAxis,
    #[serde(rename = "crossed_quantile")]
    CrossedQuantile,
    #[serde(rename = "occluded_text")]
    OccludedText,
    #[serde(rename = "interactive_control")]
    InteractiveControl,
    Line,
    Point,
    Arc,
    Cell,
    Box,
    Violin,
    Rule,
    Geo,
    /// Preserve mark names introduced by newer rendering backends.
    #[serde(untagged)]
    Other(String),
}

/// CSS pixels (linear dimension: font size, stroke width, padding, overflow).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, PartialOrd, Serialize, Deserialize, JsonSchema,
)]
#[serde(transparent)]
pub(crate) struct Px(pub(crate) f64);

impl Px {
    pub(crate) const fn value(self) -> f64 {
        self.0
    }
}

/// Angular measurement in degrees (text rotation, segment slope).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, PartialOrd, Serialize, Deserialize, JsonSchema,
)]
#[serde(transparent)]
pub(crate) struct Deg(pub(crate) f64);

impl Deg {
    pub(crate) const fn value(self) -> f64 {
        self.0
    }
}

/// Dimensionless ratio (overlap share, opacity, domain tolerance, viewport fill).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, PartialOrd, Serialize, Deserialize, JsonSchema,
)]
#[serde(transparent)]
pub(crate) struct Ratio(pub(crate) f64);

impl Ratio {
    pub(crate) const fn value(self) -> f64 {
        self.0
    }
}

/// WCAG relative-luminance contrast ratio (1.0 to 21.0).
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub(crate) struct Contrast(pub(crate) f64);

impl Default for Contrast {
    fn default() -> Self {
        Self(1.0)
    }
}

impl Contrast {
    pub(crate) const fn value(self) -> f64 {
        self.0
    }
}

/// Rendered area in square CSS pixels.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, PartialOrd, Serialize, Deserialize, JsonSchema,
)]
#[serde(transparent)]
pub(crate) struct AreaPx(pub(crate) f64);

impl AreaPx {
    pub(crate) const fn value(self) -> f64 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::Viewport;

    #[test]
    fn viewport_boundaries() {
        for (raw, expected) in [
            ("99x100", None),
            ("100x99", None),
            ("100x100", Some((100, 100))),
            ("16384x16384", Some((16384, 16384))),
            ("16385x100", None),
            ("100x16385", None),
            ("1280X720", Some((1280, 720))),
            ("720", None),
            ("wide x tall", None),
            ("100x200x300", None),
        ] {
            assert_eq!(
                raw.parse::<Viewport>().ok().map(|v| (v.width, v.height)),
                expected,
                "{raw}"
            );
        }
    }
}
