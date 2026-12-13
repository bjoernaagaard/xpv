//! Pure-Rust PNG pixel-level comparison for `xpv look --compare` and MCP `look_compare`.

use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use anyhow::{Context as _, Result, bail};
use schemars::JsonSchema;
use serde::Serialize;

/// Pixel diff summary between two PNG screenshots.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub(crate) struct CompareReport {
    pub(crate) before_path: String,
    pub(crate) after_path: String,
    pub(crate) before_dimensions: [u32; 2],
    pub(crate) after_dimensions: [u32; 2],
    pub(crate) total_pixels: usize,
    pub(crate) changed_pixels: usize,
    pub(crate) changed_pixel_ratio: f64,
    pub(crate) mean_abs_diff: f64,
}

struct DecodedImage {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

fn decode_png(path: &Path) -> Result<DecodedImage> {
    let file =
        File::open(path).with_context(|| format!("failed to open PNG {}", path.display()))?;
    let mut decoder = png::Decoder::new(BufReader::new(file));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder
        .read_info()
        .with_context(|| format!("failed to decode PNG header {}", path.display()))?;
    let size = reader
        .output_buffer_size()
        .with_context(|| format!("PNG frame too large to buffer {}", path.display()))?;
    let mut buf = vec![0; size];
    let info = reader
        .next_frame(&mut buf)
        .with_context(|| format!("failed to decode PNG frame {}", path.display()))?;
    let raw = &buf[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgb => raw
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|px| [px[0], px[1], px[2], 255])
            .collect(),
        png::ColorType::Grayscale => raw.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::GrayscaleAlpha => raw
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|px| [px[0], px[0], px[0], px[1]])
            .collect(),
        png::ColorType::Rgba => raw.to_vec(),
        png::ColorType::Indexed => {
            bail!(
                "xpv compare encountered unexpanded indexed PNG {}",
                path.display()
            );
        }
    };
    Ok(DecodedImage {
        width: info.width,
        height: info.height,
        rgba,
    })
}

/// Compares two PNG files pixel-by-pixel (flagging pixels with any RGB channel delta `> 4`)
/// and returns changed pixel counts and ratios.
///
/// # Errors
///
/// Returns an error if either PNG cannot be opened or decoded, uses an unsupported indexed layout,
/// or exceeds `u32::MAX` pixels.
pub(crate) fn compare_pngs(before: &Path, after: &Path) -> Result<CompareReport> {
    let img_a = decode_png(before)?;
    let img_b = decode_png(after)?;
    let pixels_a = img_a.rgba.len() / 4;
    let pixels_b = img_b.rgba.len() / 4;
    let total_pixels = pixels_a.max(pixels_b);
    let common = pixels_a.min(pixels_b);

    if total_pixels == 0 {
        return Ok(CompareReport {
            before_path: before.display().to_string(),
            after_path: after.display().to_string(),
            before_dimensions: [img_a.width, img_a.height],
            after_dimensions: [img_b.width, img_b.height],
            total_pixels: 0,
            changed_pixels: 0,
            changed_pixel_ratio: 0.0,
            mean_abs_diff: 0.0,
        });
    }

    let mut changed_pixels = total_pixels - common;
    let extra_u32 =
        u32::try_from(changed_pixels).context("xpv compare mismatched pixel count exceeds u32")?;
    let mut channel_diff_sum = f64::from(extra_u32) * 765.0;

    for idx in 0..common {
        let base = idx * 4;
        let dr = img_a.rgba[base].abs_diff(img_b.rgba[base]);
        let dg = img_a.rgba[base + 1].abs_diff(img_b.rgba[base + 1]);
        let db = img_a.rgba[base + 2].abs_diff(img_b.rgba[base + 2]);
        channel_diff_sum += f64::from(u16::from(dr) + u16::from(dg) + u16::from(db));
        if dr > 4 || dg > 4 || db > 4 {
            changed_pixels += 1;
        }
    }

    let pixel_count =
        u32::try_from(total_pixels).context("xpv compare image exceeds u32 pixels")?;
    let changed_count =
        u32::try_from(changed_pixels).context("xpv compare changed pixels exceed u32")?;
    let pixel_denom = f64::from(pixel_count);
    let changed_pixel_ratio = f64::from(changed_count) / pixel_denom;
    let mean_abs_diff = channel_diff_sum / (pixel_denom * 3.0 * 255.0);

    Ok(CompareReport {
        before_path: before.display().to_string(),
        after_path: after.display().to_string(),
        before_dimensions: [img_a.width, img_a.height],
        after_dimensions: [img_b.width, img_b.height],
        total_pixels,
        changed_pixels,
        changed_pixel_ratio,
        mean_abs_diff,
    })
}
