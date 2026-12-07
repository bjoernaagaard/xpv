//! Pure-Rust PNG pixel-level comparison for `xpv look --compare` and MCP `look_compare`.

use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use anyhow::{Context as _, Result};
use serde::Serialize;

/// Pixel diff summary between two PNG screenshots.
#[derive(Debug, Clone, Serialize)]
pub struct CompareReport {
    pub before_path: String,
    pub after_path: String,
    pub before_dimensions: [u32; 2],
    pub after_dimensions: [u32; 2],
    pub total_pixels: usize,
    pub changed_pixels: usize,
    pub changed_pixel_ratio: f64,
    pub mean_abs_diff: f64,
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
    let mut buf = vec![0; reader.output_buffer_size()];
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
        png::ColorType::Rgba | png::ColorType::Indexed => raw.to_vec(),
    };
    Ok(DecodedImage {
        width: info.width,
        height: info.height,
        rgba,
    })
}

/// Compares two PNG files pixel-by-pixel and returns changed pixel counts and ratios.
pub fn compare_pngs(before: &Path, after: &Path) -> Result<CompareReport> {
    let img_a = decode_png(before)?;
    let img_b = decode_png(after)?;
    let pixels_a = img_a.rgba.len() / 4;
    let pixels_b = img_b.rgba.len() / 4;
    let total_pixels = pixels_a.max(pixels_b).max(1);
    let common = pixels_a.min(pixels_b);

    let mut changed_pixels = total_pixels - common;
    let mut channel_diff_sum: u64 = u64::try_from(changed_pixels).unwrap_or(0) * 255 * 3;

    for idx in 0..common {
        let base = idx * 4;
        let dr = img_a.rgba[base].abs_diff(img_b.rgba[base]);
        let dg = img_a.rgba[base + 1].abs_diff(img_b.rgba[base + 1]);
        let db = img_a.rgba[base + 2].abs_diff(img_b.rgba[base + 2]);
        channel_diff_sum += u64::from(dr) + u64::from(dg) + u64::from(db);
        if dr > 4 || dg > 4 || db > 4 {
            changed_pixels += 1;
        }
    }

    let changed_pixel_ratio = (changed_pixels as f64) / (total_pixels as f64);
    let mean_abs_diff = (channel_diff_sum as f64) / ((total_pixels as f64) * 3.0 * 255.0);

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
