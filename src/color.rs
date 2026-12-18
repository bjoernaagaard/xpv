//! Pure color-science routines for `xpv`: CSS/hex/RGB/HSL parsing,
//! Machado et al. (2009) color-vision deficiency simulation, `OKLab` perceptual
//! distance and chroma checks, and WCAG 2.1 contrast ratio.

use std::fmt;

use schemars::JsonSchema;
use serde::Serialize;

pub(crate) const WCAG_AA_NORMAL: f64 = 4.5;
pub(crate) const WCAG_AA_LARGE: f64 = 3.0;
pub(crate) const WCAG_AAA_NORMAL: f64 = 7.0;

#[derive(Debug, Clone, Copy, Serialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum WcagLevel {
    Fail,
    AaLargeOrUi,
    AaNormal,
    AaaNormal,
}

impl WcagLevel {
    pub(crate) fn for_ratio(ratio: f64) -> Self {
        if ratio >= WCAG_AAA_NORMAL {
            Self::AaaNormal
        } else if ratio >= WCAG_AA_NORMAL {
            Self::AaNormal
        } else if ratio >= WCAG_AA_LARGE {
            Self::AaLargeOrUi
        } else {
            Self::Fail
        }
    }
}

/// sRGB color with channels normalized to `0.0..=1.0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SrgbColor {
    pub(crate) r: f64,
    pub(crate) g: f64,
    pub(crate) b: f64,
}

impl SrgbColor {
    pub(crate) const WHITE: Self = Self {
        r: 1.0,
        g: 1.0,
        b: 1.0,
    };
}

/// Color-vision deficiency modes simulated with Machado et al. (2009) severity-0.8 matrices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CvdKind {
    Deuteranomaly,
    Protanomaly,
    Tritanomaly,
}

impl fmt::Display for CvdKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Deuteranomaly => f.write_str("deuteranomaly"),
            Self::Protanomaly => f.write_str("protanomaly"),
            Self::Tritanomaly => f.write_str("tritanomaly"),
        }
    }
}

const MIN_NORMAL_DELTA: f64 = 0.12;
const CVD_COLLISION_DELTA: f64 = 0.075;
const OVERSATURATED_CHROMA: f64 = 0.22;

/// Parses CSS hex and named colors, `rgb()`, `rgba()`, `hsl()`, `hsla()`, `oklch()`,
/// `oklab()`, `lab()`, `lch()` and `color()` into normalized sRGB, ignoring alpha.
/// Use [`parse_css_color_alpha`] when transparency matters.
pub(crate) fn parse_css_color(input: &str) -> Option<SrgbColor> {
    parse_css_color_alpha(input).map(|(color, _)| color)
}

/// Parses a CSS color string into normalized sRGB plus its alpha (`0.0..=1.0`).
pub(crate) fn parse_css_color_alpha(input: &str) -> Option<(SrgbColor, f64)> {
    let trimmed = input.trim();
    if let Some(hex) = trimmed.strip_prefix('#') {
        return parse_hex(hex);
    }
    let lowercase;
    let trimmed = if trimmed.bytes().any(|b| b.is_ascii_uppercase()) {
        lowercase = trimmed.to_ascii_lowercase();
        &lowercase
    } else {
        trimmed
    };
    if trimmed == "transparent" {
        return Some((
            SrgbColor {
                r: 0.0,
                g: 0.0,
                b: 0.0,
            },
            0.0,
        ));
    }
    if let Some(named) = named_css_color(trimmed) {
        return Some((named, 1.0));
    }
    let (function, body) = trimmed.strip_suffix(')')?.split_once('(')?;
    let (body, alpha) = body
        .split_once('/')
        .map_or((body, None), |(channels, a)| (channels, Some(a)));
    if matches!(function, "rgb" | "rgba" | "hsl" | "hsla") {
        let (channels, alpha) = rgb_hsl_components(body, alpha)?;
        let color = if matches!(function, "rgb" | "rgba") {
            parse_rgb_fn(channels)?
        } else {
            parse_hsl_fn(channels)?
        };
        return Some((color, alpha));
    }
    let color = match function {
        "oklch" => parse_oklch_fn(body),
        "oklab" => parse_oklab_fn(body),
        "color" => parse_color_fn(body),
        "lab" => parse_lab_fn(body),
        "lch" => parse_lch_fn(body),
        _ => None,
    }?;
    // Finite inputs can still overflow during conversion from wide-gamut color spaces.
    if ![color.r, color.g, color.b].into_iter().all(f64::is_finite) {
        return None;
    }
    Some((color, alpha_of(alpha)?))
}

fn alpha_of(token: Option<&str>) -> Option<f64> {
    match token {
        None => Some(1.0),
        Some(token) => Some(parse_channel(token.trim(), 1.0)?.clamp(0.0, 1.0)),
    }
}

/// Paints `fg` at `alpha` over the opaque `bg` (sRGB channel blending, as browsers do).
pub(crate) fn blend_over(fg: SrgbColor, alpha: f64, bg: SrgbColor) -> SrgbColor {
    let mix = |f: f64, b: f64| f.mul_add(alpha, b * (1.0 - alpha));
    SrgbColor {
        r: mix(fg.r, bg.r),
        g: mix(fg.g, bg.g),
        b: mix(fg.b, bg.b),
    }
}

fn named_css_color(name: &str) -> Option<SrgbColor> {
    let (red, green, blue) = match name {
        "black" => (0, 0, 0),
        "white" => return Some(SrgbColor::WHITE),
        "gray" | "grey" => (128, 128, 128),
        "darkgray" | "darkgrey" => (169, 169, 169),
        "lightgray" | "lightgrey" => (211, 211, 211),
        "red" => (255, 0, 0),
        "crimson" => (220, 20, 60),
        "firebrick" => (178, 34, 34),
        "darkred" => (139, 0, 0),
        "green" => (0, 128, 0),
        "lime" => (0, 255, 0),
        "forestgreen" => (34, 139, 34),
        "darkgreen" => (0, 100, 0),
        "seagreen" => (46, 139, 87),
        "teal" => (0, 128, 128),
        "blue" => (0, 0, 255),
        "navy" => (0, 0, 128),
        "royalblue" => (65, 105, 225),
        "steelblue" => (70, 130, 180),
        "dodgerblue" => (30, 144, 255),
        "cyan" | "aqua" => (0, 255, 255),
        "orange" => (255, 165, 0),
        "darkorange" => (255, 140, 0),
        "gold" => (255, 215, 0),
        "yellow" => (255, 255, 0),
        "purple" => (128, 0, 128),
        "violet" => (238, 130, 238),
        "magenta" | "fuchsia" => (255, 0, 255),
        "pink" => (255, 192, 203),
        "brown" => (165, 42, 42),
        _ => return None,
    };
    Some(SrgbColor {
        r: f64::from(red) / 255.0,
        g: f64::from(green) / 255.0,
        b: f64::from(blue) / 255.0,
    })
}

/// Parses `rgb`, `rgba`, `rrggbb` or `rrggbbaa` hex digits into sRGB plus alpha.
fn parse_hex(hex: &str) -> Option<(SrgbColor, f64)> {
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let channel = |i: usize, width: usize| -> Option<f64> {
        let digits = hex.get(i * width..(i + 1) * width)?;
        let value = u8::from_str_radix(digits, 16).ok()?;
        Some(if width == 1 {
            f64::from(value * 17) / 255.0
        } else {
            f64::from(value) / 255.0
        })
    };
    let width = match hex.len() {
        3 | 4 => 1,
        6 | 8 => 2,
        _ => return None,
    };
    let alpha = if hex.len() == 4 || hex.len() == 8 {
        channel(3, width)?
    } else {
        1.0
    };
    Some((
        SrgbColor {
            r: channel(0, width)?,
            g: channel(1, width)?,
            b: channel(2, width)?,
        },
        alpha,
    ))
}

fn rgb_hsl_components<'a>(body: &'a str, alpha: Option<&str>) -> Option<([&'a str; 3], f64)> {
    if !body.contains(',') {
        return Some((color_components(body)?, alpha_of(alpha)?));
    }
    // Legacy comma syntax takes alpha as a fourth component, never after a slash.
    if alpha.is_some() {
        return None;
    }
    let mut parts = body.split(',').map(str::trim);
    let channels = [parts.next()?, parts.next()?, parts.next()?];
    let alpha = alpha_of(parts.next())?;
    parts.next().is_none().then_some((channels, alpha))
}

fn parse_rgb_fn([r, g, b]: [&str; 3]) -> Option<SrgbColor> {
    let channel = |token| Some((parse_channel(token, 255.0)? / 255.0).clamp(0.0, 1.0));
    Some(SrgbColor {
        r: channel(r)?,
        g: channel(g)?,
        b: channel(b)?,
    })
}

fn parse_hsl_fn([h, s, l]: [&str; 3]) -> Option<SrgbColor> {
    let percentage = |token: &str| match token {
        "none" => Some(0.0),
        _ => Some((finite_number(token.strip_suffix('%')?)? / 100.0).clamp(0.0, 1.0)),
    };
    let hue = parse_css_angle(h)?.rem_euclid(360.0);
    let sat = percentage(s)?;
    let light = percentage(l)?;
    let chroma = (1.0 - (2.0 * light - 1.0).abs()) * sat;
    let second = chroma * (1.0 - ((hue / 60.0) % 2.0 - 1.0).abs());
    let offset = light - chroma / 2.0;
    let (r1, g1, b1) = match hue {
        val if val < 60.0 => (chroma, second, 0.0),
        val if val < 120.0 => (second, chroma, 0.0),
        val if val < 180.0 => (0.0, chroma, second),
        val if val < 240.0 => (0.0, second, chroma),
        val if val < 300.0 => (second, 0.0, chroma),
        _ => (chroma, 0.0, second),
    };
    Some(SrgbColor {
        r: (r1 + offset).clamp(0.0, 1.0),
        g: (g1 + offset).clamp(0.0, 1.0),
        b: (b1 + offset).clamp(0.0, 1.0),
    })
}

fn finite_number(token: &str) -> Option<f64> {
    token.parse::<f64>().ok().filter(|v| v.is_finite())
}

fn parse_css_angle(token: &str) -> Option<f64> {
    let degrees = if token == "none" {
        0.0
    } else if let Some(v) = token.strip_suffix("grad") {
        finite_number(v)? * 0.9
    } else if let Some(v) = token.strip_suffix("rad") {
        finite_number(v)?.to_degrees()
    } else if let Some(v) = token.strip_suffix("turn") {
        finite_number(v)? * 360.0
    } else {
        finite_number(token.strip_suffix("deg").unwrap_or(token))?
    };
    degrees.is_finite().then_some(degrees)
}

fn parse_channel(token: &str, pct_scale: f64) -> Option<f64> {
    if token == "none" {
        return Some(0.0);
    }
    if let Some(pct) = token.strip_suffix('%') {
        let value = finite_number(pct)? * pct_scale / 100.0;
        return value.is_finite().then_some(value);
    }
    finite_number(token)
}

fn oklab_to_srgb(light: f64, a_axis: f64, b_axis: f64) -> SrgbColor {
    let l_ = light + 0.396_337_777_4 * a_axis + 0.215_803_757_3 * b_axis;
    let m_ = light - 0.105_561_345_8 * a_axis - 0.063_854_172_8 * b_axis;
    let s_ = light - 0.089_484_177_5 * a_axis - 1.291_485_548_0 * b_axis;
    let l3 = l_ * l_ * l_;
    let m3 = m_ * m_ * m_;
    let s3 = s_ * s_ * s_;
    let red = 4.076_741_662_1 * l3 - 3.307_711_591_3 * m3 + 0.230_969_929_2 * s3;
    let green = -1.268_438_004_6 * l3 + 2.609_757_401_1 * m3 - 0.341_319_396_5 * s3;
    let blue = -0.004_196_086_3 * l3 - 0.703_418_614_7 * m3 + 1.707_614_701_0 * s3;
    SrgbColor {
        r: linear_to_srgb(red),
        g: linear_to_srgb(green),
        b: linear_to_srgb(blue),
    }
}

fn color_components<const N: usize>(body: &str) -> Option<[&str; N]> {
    let mut parts = body.split_whitespace();
    let mut components = [""; N];
    for component in &mut components {
        *component = parts.next()?;
    }
    parts.next().is_none().then_some(components)
}

fn parse_oklch_fn(inner: &str) -> Option<SrgbColor> {
    let tokens = color_components::<3>(inner)?;
    let l = parse_channel(tokens[0], 1.0)?.clamp(0.0, 1.0);
    let c = parse_channel(tokens[1], 0.4)?.max(0.0);
    let h_rad = parse_css_angle(tokens[2])?.to_radians();
    Some(oklab_to_srgb(l, c * h_rad.cos(), c * h_rad.sin()))
}

fn parse_oklab_fn(inner: &str) -> Option<SrgbColor> {
    let tokens = color_components::<3>(inner)?;
    let l = parse_channel(tokens[0], 1.0)?.clamp(0.0, 1.0);
    let a = parse_channel(tokens[1], 0.4)?;
    let b = parse_channel(tokens[2], 0.4)?;
    Some(oklab_to_srgb(l, a, b))
}

fn mat3_to_srgb(m: [[f64; 3]; 3], v: [f64; 3]) -> SrgbColor {
    SrgbColor {
        r: linear_to_srgb(m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2]),
        g: linear_to_srgb(m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2]),
        b: linear_to_srgb(m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2]),
    }
}

fn signed_srgb_to_linear(c: f64) -> f64 {
    c.signum() * srgb_to_linear(c.abs())
}

fn a98_to_linear(c: f64) -> f64 {
    c.signum() * c.abs().powf(563.0 / 256.0)
}

fn prophoto_to_linear(c: f64) -> f64 {
    let a = c.abs();
    let lin = if a <= 16.0 / 512.0 {
        a / 16.0
    } else {
        a.powf(1.8)
    };
    c.signum() * lin
}

fn rec2020_to_linear(c: f64) -> f64 {
    let a = c.abs();
    let alpha = 1.099_296_826_809_44;
    let beta = 0.018_053_968_510_807;
    let lin = if a < beta * 4.5 {
        a / 4.5
    } else {
        ((a + alpha - 1.0) / alpha).powf(1.0 / 0.45)
    };
    c.signum() * lin
}

fn parse_color_fn(inner: &str) -> Option<SrgbColor> {
    let tokens = color_components::<4>(inner)?;
    let c0 = parse_channel(tokens[1], 1.0)?;
    let c1 = parse_channel(tokens[2], 1.0)?;
    let c2 = parse_channel(tokens[3], 1.0)?;
    match tokens[0] {
        "srgb" => Some(SrgbColor {
            r: c0.clamp(0.0, 1.0),
            g: c1.clamp(0.0, 1.0),
            b: c2.clamp(0.0, 1.0),
        }),
        "srgb-linear" => Some(SrgbColor {
            r: linear_to_srgb(c0),
            g: linear_to_srgb(c1),
            b: linear_to_srgb(c2),
        }),
        "display-p3" => Some(mat3_to_srgb(
            [
                [1.224_940_176_3, -0.224_940_176_3, 0.0],
                [-0.042_056_954_7, 1.042_056_954_7, 0.0],
                [-0.019_637_554_6, -0.078_636_045_6, 1.098_273_600_1],
            ],
            [
                signed_srgb_to_linear(c0),
                signed_srgb_to_linear(c1),
                signed_srgb_to_linear(c2),
            ],
        )),
        "a98-rgb" => Some(mat3_to_srgb(
            [
                [1.398_355_744_0, -0.398_355_744_0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, -0.042_928_989_3, 1.042_928_989_3],
            ],
            [a98_to_linear(c0), a98_to_linear(c1), a98_to_linear(c2)],
        )),
        "prophoto-rgb" => Some(mat3_to_srgb(
            [
                [2.034_380_836_3, -0.727_636_013_7, -0.306_744_832_0],
                [-0.228_825_698_0, 1.231_742_672_8, -0.002_916_927_7],
                [-0.008_558_858_1, -0.153_266_751_3, 1.161_825_549_7],
            ],
            [
                prophoto_to_linear(c0),
                prophoto_to_linear(c1),
                prophoto_to_linear(c2),
            ],
        )),
        "rec2020" => Some(mat3_to_srgb(
            [
                [1.660_491_002_1, -0.587_641_138_8, -0.072_849_863_3],
                [-0.124_550_474_5, 1.132_899_897_1, -0.008_349_422_6],
                [-0.018_150_763_4, -0.100_578_898_0, 1.118_729_661_4],
            ],
            [
                rec2020_to_linear(c0),
                rec2020_to_linear(c1),
                rec2020_to_linear(c2),
            ],
        )),
        "xyz" | "xyz-d65" => Some(mat3_to_srgb(
            [
                [3.240_969_941_9, -1.537_383_177_6, -0.498_610_760_3],
                [-0.969_243_636_3, 1.875_967_501_5, 0.041_555_057_4],
                [0.055_630_079_7, -0.203_976_958_9, 1.056_971_514_2],
            ],
            [c0, c1, c2],
        )),
        "xyz-d50" => Some(xyz_d50_to_srgb(c0, c1, c2)),
        _ => None,
    }
}

fn xyz_d50_to_srgb(x: f64, y: f64, z: f64) -> SrgbColor {
    mat3_to_srgb(
        [
            [3.134_135_957_0, -1.617_386_332_2, -0.490_661_946_0],
            [-0.978_795_502_9, 1.916_254_567_3, 0.033_442_731_2],
            [0.071_955_379_9, -0.228_976_826_4, 1.405_386_058_3],
        ],
        [x, y, z],
    )
}

fn cie_lab_to_srgb(l: f64, a: f64, b: f64) -> SrgbColor {
    let kappa = 24_389.0 / 27.0;
    let epsilon = 216.0 / 24_389.0;
    let fy = (l + 16.0) / 116.0;
    let fx = a / 500.0 + fy;
    let fz = fy - b / 200.0;
    let inv = |f: f64| {
        let f3 = f * f * f;
        if f3 > epsilon {
            f3
        } else {
            (116.0 * f - 16.0) / kappa
        }
    };
    let xr = inv(fx);
    let yr = if l > kappa * epsilon {
        ((l + 16.0) / 116.0).powi(3)
    } else {
        l / kappa
    };
    let zr = inv(fz);
    xyz_d50_to_srgb(xr * 0.964_295_676_4, yr, zr * 0.825_104_602_5)
}

fn parse_lab_fn(inner: &str) -> Option<SrgbColor> {
    let tokens = color_components::<3>(inner)?;
    let l = parse_channel(tokens[0], 100.0)?.clamp(0.0, 100.0);
    let a = parse_channel(tokens[1], 125.0)?;
    let b = parse_channel(tokens[2], 125.0)?;
    Some(cie_lab_to_srgb(l, a, b))
}

fn parse_lch_fn(inner: &str) -> Option<SrgbColor> {
    let tokens = color_components::<3>(inner)?;
    let l = parse_channel(tokens[0], 100.0)?.clamp(0.0, 100.0);
    let c = parse_channel(tokens[1], 150.0)?.max(0.0);
    let h_rad = parse_css_angle(tokens[2])?.to_radians();
    Some(cie_lab_to_srgb(l, c * h_rad.cos(), c * h_rad.sin()))
}

fn srgb_to_linear(channel: f64) -> f64 {
    if channel <= 0.04045 {
        channel / 12.92
    } else {
        ((channel + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(channel: f64) -> f64 {
    let clamped = channel.clamp(0.0, 1.0);
    if clamped <= 0.003_130_8 {
        12.92 * clamped
    } else {
        1.055 * clamped.powf(1.0 / 2.4) - 0.055
    }
}

fn simulate_cvd(rgb: SrgbColor, kind: CvdKind) -> SrgbColor {
    let red = srgb_to_linear(rgb.r);
    let green = srgb_to_linear(rgb.g);
    let blue = srgb_to_linear(rgb.b);
    let mat: [[f64; 3]; 3] = match kind {
        CvdKind::Deuteranomaly => [
            [0.367_322, 0.860_646, -0.227_968],
            [0.280_085, 0.672_501, 0.047_413],
            [-0.011_820, 0.042_940, 0.968_881],
        ],
        CvdKind::Protanomaly => [
            [0.152_286, 1.052_583, -0.204_868],
            [0.114_503, 0.786_281, 0.099_216],
            [-0.003_882, -0.048_116, 1.051_998],
        ],
        CvdKind::Tritanomaly => [
            [1.255_528, -0.076_749, -0.178_779],
            [-0.078_411, 0.930_809, 0.147_602],
            [0.004_733, 0.691_367, 0.303_900],
        ],
    };
    mat3_to_srgb(mat, [red, green, blue])
}

fn to_oklab(rgb: SrgbColor) -> (f64, f64, f64) {
    let red = srgb_to_linear(rgb.r);
    let green = srgb_to_linear(rgb.g);
    let blue = srgb_to_linear(rgb.b);
    let long = (0.412_221_470_8 * red + 0.536_332_536_3 * green + 0.051_445_992_9 * blue).cbrt();
    let med = (0.211_903_498_2 * red + 0.680_699_545_1 * green + 0.107_396_956_6 * blue).cbrt();
    let short = (0.088_302_461_9 * red + 0.281_718_837_6 * green + 0.629_978_700_5 * blue).cbrt();
    (
        0.210_454_255_3 * long + 0.793_617_785_0 * med - 0.004_072_046_8 * short,
        1.977_998_495_1 * long - 2.428_592_205_0 * med + 0.450_593_709_9 * short,
        0.025_904_037_1 * long + 0.782_771_766_2 * med - 0.808_675_766_0 * short,
    )
}

/// `OKLab` lightness, chroma, and hue angle in degrees (`0..360`).
pub(crate) fn oklch(rgb: SrgbColor) -> (f64, f64, f64) {
    let (l, a, b) = to_oklab(rgb);
    (l, a.hypot(b), b.atan2(a).to_degrees().rem_euclid(360.0))
}

/// Euclidean `OKLab` distance between two colors.
pub(crate) fn oklab_distance(a: SrgbColor, b: SrgbColor) -> f64 {
    let (l1, a1, b1) = to_oklab(a);
    let (l2, a2, b2) = to_oklab(b);
    let dl = l1 - l2;
    let da = a1 - a2;
    let db = b1 - b2;
    (dl * dl + da * da + db * db).sqrt()
}

/// Returns every CVD mode under which two distinct categorical colors collapse together.
pub(crate) fn cvd_collisions(a: SrgbColor, b: SrgbColor) -> Vec<CvdKind> {
    if oklab_distance(a, b) < MIN_NORMAL_DELTA {
        return Vec::new();
    }
    [
        CvdKind::Deuteranomaly,
        CvdKind::Protanomaly,
        CvdKind::Tritanomaly,
    ]
    .into_iter()
    .filter(|&kind| {
        oklab_distance(simulate_cvd(a, kind), simulate_cvd(b, kind)) < CVD_COLLISION_DELTA
    })
    .collect()
}

/// Whether `rgb` exceeds `OKLab` chroma bounds for large filled areas.
pub(crate) fn is_oversaturated_fill(rgb: SrgbColor) -> bool {
    let (_, a, b) = to_oklab(rgb);
    a.hypot(b) >= OVERSATURATED_CHROMA
}

fn relative_luminance(rgb: SrgbColor) -> f64 {
    0.2126 * srgb_to_linear(rgb.r) + 0.7152 * srgb_to_linear(rgb.g) + 0.0722 * srgb_to_linear(rgb.b)
}

/// WCAG 2.1 contrast ratio between foreground and background (`1.0..=21.0`).
pub(crate) fn contrast_ratio(fg: SrgbColor, bg: SrgbColor) -> f64 {
    let l1 = relative_luminance(fg);
    let l2 = relative_luminance(bg);
    let (bright, dark) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    (bright + 0.05) / (dark + 0.05)
}

/// Whether unordered colours form one sequential scale: hue moves steadily one way as
/// lightness rises (viridis, single-hue ramps including light near-white tints), unlike
/// categorical or rainbow sets.
pub(crate) fn looks_sequential(colors: &[SrgbColor]) -> bool {
    const MIN_STOPS: usize = 5;
    const MIN_CHROMA: f64 = 0.04;
    const MIN_CHROMATIC_COLORS: usize = 3;
    const MIN_LIGHTNESS_SPAN: f64 = 0.25;
    const HALF_TURN_DEG: f64 = 180.0;
    const HUE_TRAVEL_FACTOR: f64 = 1.3;
    const HUE_TOLERANCE_DEG: f64 = 25.0;

    if colors.len() < MIN_STOPS {
        return false;
    }
    let all_lch: Vec<(f64, f64, f64)> = colors.iter().map(|&c| oklch(c)).collect();
    let min_l = all_lch.iter().map(|c| c.0).fold(f64::INFINITY, f64::min);
    let max_l = all_lch
        .iter()
        .map(|c| c.0)
        .fold(f64::NEG_INFINITY, f64::max);
    if max_l - min_l < MIN_LIGHTNESS_SPAN {
        return false;
    }
    let mut lch: Vec<(f64, f64, f64)> = all_lch.into_iter().filter(|c| c.1 > MIN_CHROMA).collect();
    if lch.len() < MIN_CHROMATIC_COLORS {
        return false;
    }
    lch.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut travel = 0.0;
    let mut net = 0.0;
    for w in lch.windows(2) {
        let d = (w[1].2 - w[0].2 + HALF_TURN_DEG).rem_euclid(2.0 * HALF_TURN_DEG) - HALF_TURN_DEG;
        travel += d.abs();
        net += d;
    }
    travel <= net.abs() * HUE_TRAVEL_FACTOR + HUE_TOLERANCE_DEG
}

#[cfg(test)]
mod css_color_tests;
