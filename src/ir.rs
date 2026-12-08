//! Strictly typed Intermediate Representation (IR) for `xpv` findings, chart/table
//! semantics, and physical/perceptual measurement units.
//!
//! Wire serialization stays kebab-case / lowercase JSON compatible with `probe.js`,
//! `probe_facts.js`, and `LookReport` schema v1.

use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

include!(concat!(env!("OUT_DIR"), "/finding_ids.rs"));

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
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum MarkKind {
    Bar,
    Area,
    Line,
    Point,
    Arc,
    Cell,
    Box,
    Violin,
    Rule,
    Geo,
    Other(String),
}

impl MarkKind {
    pub(crate) fn from_wire(raw: &str) -> Self {
        match raw {
            "bar" => Self::Bar,
            "area" => Self::Area,
            "line" => Self::Line,
            "point" => Self::Point,
            "arc" => Self::Arc,
            "cell" => Self::Cell,
            "box" => Self::Box,
            "violin" => Self::Violin,
            "rule" => Self::Rule,
            "geo" => Self::Geo,
            other => Self::Other(other.to_string()),
        }
    }

    pub(crate) fn as_str(&self) -> &str {
        match self {
            Self::Bar => "bar",
            Self::Area => "area",
            Self::Line => "line",
            Self::Point => "point",
            Self::Arc => "arc",
            Self::Cell => "cell",
            Self::Box => "box",
            Self::Violin => "violin",
            Self::Rule => "rule",
            Self::Geo => "geo",
            Self::Other(s) => s.as_str(),
        }
    }
}

impl Serialize for MarkKind {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for MarkKind {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Ok(Self::from_wire(&raw))
    }
}

impl JsonSchema for MarkKind {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        std::borrow::Cow::Borrowed("MarkKind")
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        String::json_schema(generator)
    }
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
#[derive(
    Debug, Clone, Copy, Default, PartialEq, PartialOrd, Serialize, Deserialize, JsonSchema,
)]
#[serde(transparent)]
pub(crate) struct Contrast(pub(crate) f64);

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
