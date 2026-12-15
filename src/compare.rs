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
    samples: Vec<u8>,
    color_type: png::ColorType,
}

impl DecodedImage {
    /// Compare stored RGB channels in scan order, ignoring alpha in both PNG layouts.
    fn rgb_pixels(&self) -> impl ExactSizeIterator<Item = [u8; 3]> {
        self.samples
            .chunks_exact(self.color_type.samples())
            .map(|pixel| {
                if let [r, g, b, ..] = *pixel {
                    [r, g, b]
                } else {
                    [pixel[0]; 3]
                }
            })
    }
}

fn decode_png(path: &Path) -> Result<DecodedImage> {
    let file =
        File::open(path).with_context(|| format!("failed to open PNG {}", path.display()))?;
    let mut decoder = png::Decoder::new(BufReader::new(file));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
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
    if info.color_type == png::ColorType::Indexed {
        bail!(
            "xpv compare encountered unexpanded indexed PNG {}",
            path.display()
        );
    }
    buf.truncate(info.buffer_size());
    Ok(DecodedImage {
        width: info.width,
        height: info.height,
        color_type: info.color_type,
        samples: buf,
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
    let pixels_a = img_a.rgb_pixels();
    let pixels_b = img_b.rgb_pixels();
    let total_pixels = pixels_a.len().max(pixels_b.len());
    let mut changed_pixels = pixels_a.len().abs_diff(pixels_b.len());
    let extra_u32 =
        u32::try_from(changed_pixels).context("xpv compare mismatched pixel count exceeds u32")?;
    let mut channel_diff_sum = f64::from(extra_u32) * 765.0;

    for ([r, g, b], [other_r, other_g, other_b]) in pixels_a.zip(pixels_b) {
        let dr = r.abs_diff(other_r);
        let dg = g.abs_diff(other_g);
        let db = b.abs_diff(other_b);
        channel_diff_sum += f64::from(u16::from(dr) + u16::from(dg) + u16::from(db));
        if dr > 4 || dg > 4 || db > 4 {
            changed_pixels += 1;
        }
    }

    let pixel_count =
        u32::try_from(total_pixels).context("xpv compare image exceeds u32 pixels")?;
    let changed_count =
        u32::try_from(changed_pixels).context("xpv compare changed pixels exceed u32")?;
    let pixel_denom = f64::from(pixel_count.max(1));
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
