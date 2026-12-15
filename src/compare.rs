//! Pure-Rust PNG pixel-level comparison for `xpv look --compare` and MCP `look_compare`.

use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use anyhow::{Context as _, Result, bail};
use schemars::JsonSchema;
use serde::Serialize;

/// Per-channel RGB delta above which a pixel counts as visibly changed.
const CHANNEL_DIFF_TOLERANCE: u8 = 4;
/// Maximum summed RGB channel delta for one pixel (`3 * 255`).
const MAX_PIXEL_CHANNEL_DIFF: u64 = 3 * 255;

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
    /// Iterates RGB triples for scanline `y`, ignoring alpha in both grayscale and RGB layouts.
    fn row_rgb_pixels(&self, y: usize) -> impl Iterator<Item = [u8; 3]> + '_ {
        let stride = self.color_type.samples();
        let row_bytes = usize::try_from(self.width)
            .unwrap_or(0)
            .saturating_mul(stride);
        let start = y.saturating_mul(row_bytes);
        let row = self
            .samples
            .get(start..start.saturating_add(row_bytes))
            .unwrap_or(&[]);
        row.chunks_exact(stride).map(|pixel| match *pixel {
            [r, g, b, ..] => [r, g, b],
            [g, ..] => [g; 3],
            [] => [0; 3],
        })
    }
}

fn u64_to_f64(value: u64) -> f64 {
    let hi = u32::try_from(value >> 32).expect("upper 32 bits of u64 fit in u32");
    let lo = u32::try_from(value & u64::from(u32::MAX)).expect("lower 32 bits of u64 fit in u32");
    f64::from(hi).mul_add(4_294_967_296.0, f64::from(lo))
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

/// Compares two PNG files at aligned `(x, y)` coordinates (flagging pixels with any RGB channel
/// delta `> 4` and counting non-overlapping pixels as maximally changed) and returns changed pixel
/// counts and ratios.
///
/// # Errors
///
/// Returns an error if either PNG cannot be opened or decoded, or uses an unsupported indexed
/// layout.
pub(crate) fn compare_pngs(before: &Path, after: &Path) -> Result<CompareReport> {
    let img_a = decode_png(before)?;
    let img_b = decode_png(after)?;
    let w_a = usize::try_from(img_a.width).unwrap_or(0);
    let h_a = usize::try_from(img_a.height).unwrap_or(0);
    let w_b = usize::try_from(img_b.width).unwrap_or(0);
    let h_b = usize::try_from(img_b.height).unwrap_or(0);

    let overlap_w = w_a.min(w_b);
    let overlap_h = h_a.min(h_b);
    let overlap_pixels = overlap_w.saturating_mul(overlap_h);
    let total_pixels = w_a
        .saturating_mul(h_a)
        .saturating_add(w_b.saturating_mul(h_b))
        .saturating_sub(overlap_pixels);
    let non_overlap_pixels = total_pixels.saturating_sub(overlap_pixels);

    let mut changed_pixels = non_overlap_pixels;
    let mut channel_diff_sum = u64::try_from(non_overlap_pixels)
        .unwrap_or(u64::MAX)
        .saturating_mul(MAX_PIXEL_CHANNEL_DIFF);

    for y in 0..overlap_h {
        for ([r, g, b], [other_r, other_g, other_b]) in img_a
            .row_rgb_pixels(y)
            .take(overlap_w)
            .zip(img_b.row_rgb_pixels(y).take(overlap_w))
        {
            let dr = r.abs_diff(other_r);
            let dg = g.abs_diff(other_g);
            let db = b.abs_diff(other_b);
            channel_diff_sum =
                channel_diff_sum.saturating_add(u64::from(dr) + u64::from(dg) + u64::from(db));
            if dr > CHANNEL_DIFF_TOLERANCE
                || dg > CHANNEL_DIFF_TOLERANCE
                || db > CHANNEL_DIFF_TOLERANCE
            {
                changed_pixels += 1;
            }
        }
    }

    let total_u64 = u64::try_from(total_pixels).unwrap_or(u64::MAX).max(1);
    let changed_u64 = u64::try_from(changed_pixels).unwrap_or(u64::MAX);
    let changed_pixel_ratio = u64_to_f64(changed_u64) / u64_to_f64(total_u64);
    let mean_abs_diff =
        u64_to_f64(channel_diff_sum) / u64_to_f64(total_u64.saturating_mul(MAX_PIXEL_CHANNEL_DIFF));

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
