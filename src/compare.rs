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
const MAX_PIXEL_CHANNEL_DIFF: f64 = 765.0;
/// One RGBA screenshot at the maximum viewport size. `png::Limits` excludes caller buffers.
const MAX_DECODED_BYTES: usize = 16_384 * 16_384 * 4;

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
        .filter(|&size| size <= MAX_DECODED_BYTES)
        .with_context(|| format!("PNG frame too large to buffer {}", path.display()))?;
    let mut buf = Vec::new();
    buf.try_reserve_exact(size)?;
    buf.resize(size, 0);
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
    // Even two disjoint grayscale frames have at most 2^31 pixels. Their summed
    // integer channel differences are below 2^41 and exactly representable in f64.
    let mut channel_diff_sum =
        f64::from(u32::try_from(non_overlap_pixels)?) * MAX_PIXEL_CHANNEL_DIFF;

    for y in 0..overlap_h {
        for ([r, g, b], [other_r, other_g, other_b]) in img_a
            .row_rgb_pixels(y)
            .take(overlap_w)
            .zip(img_b.row_rgb_pixels(y).take(overlap_w))
        {
            let dr = r.abs_diff(other_r);
            let dg = g.abs_diff(other_g);
            let db = b.abs_diff(other_b);
            channel_diff_sum += f64::from(u16::from(dr) + u16::from(dg) + u16::from(db));
            if dr > CHANNEL_DIFF_TOLERANCE
                || dg > CHANNEL_DIFF_TOLERANCE
                || db > CHANNEL_DIFF_TOLERANCE
            {
                changed_pixels += 1;
            }
        }
    }

    let total = f64::from(u32::try_from(total_pixels)?);
    let changed_pixel_ratio = f64::from(u32::try_from(changed_pixels)?) / total;
    let mean_abs_diff = channel_diff_sum / (total * MAX_PIXEL_CHANNEL_DIFF);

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

#[cfg(test)]
mod tests {
    use super::compare_pngs;
    use png::{ColorType, Encoder};
    use tempfile::NamedTempFile;

    #[test]
    fn oversized_png_header_boundaries() {
        for (width, height) in [(16_384, 16_385), (1_024, 1_000_000)] {
            let file = NamedTempFile::new().expect("PNG fixture");
            let mut encoder = Encoder::new(&file, width, height);
            encoder.set_color(ColorType::Rgba);
            let mut writer = encoder.write_header().expect("PNG header");
            writer
                .write_chunk(png::chunk::IDAT, &[])
                .expect("empty frame");
            writer.finish().expect("finish PNG");
            let err = compare_pngs(file.path(), file.path()).expect_err("oversized frame");
            assert!(
                err.to_string().contains("too large"),
                "{width}x{height}: {err}"
            );
        }
    }

    fn image([width, height]: [u32; 2], pixel: &[u8]) -> NamedTempFile {
        let file = NamedTempFile::new().expect("create test PNG");
        let mut encoder = Encoder::new(&file, width, height);
        encoder.set_color(match pixel.len() {
            1 => ColorType::Grayscale,
            2 => ColorType::GrayscaleAlpha,
            3 => ColorType::Rgb,
            4 => ColorType::Rgba,
            _ => panic!("invalid test pixel: {pixel:?}"),
        });
        let mut writer = encoder.write_header().expect("PNG header");
        let count = usize::try_from(width * height).expect("small PNG");
        writer
            .write_image_data(&pixel.repeat(count))
            .expect("PNG pixels");
        writer.finish().expect("finish PNG");
        file
    }

    #[test]
    fn pixel_difference_boundaries() {
        for (case, a, b, pixel, total, changed, mean) in [
            (
                "transposed",
                [100, 50],
                [50, 100],
                &[100][..],
                7500,
                5000,
                2.0 / 3.0,
            ),
            ("extra column", [2, 2], [3, 2], &[100], 6, 2, 1.0 / 3.0),
            ("identical", [2, 2], [2, 2], &[100], 4, 0, 0.0),
            ("ignore gray alpha", [2, 2], [2, 2], &[100, 0], 4, 0, 0.0),
            (
                "at tolerance",
                [2, 2],
                [2, 2],
                &[104, 100, 100, 255],
                4,
                0,
                4.0 / 765.0,
            ),
            (
                "above tolerance",
                [2, 2],
                [2, 2],
                &[100, 95, 100],
                4,
                4,
                5.0 / 765.0,
            ),
        ] {
            let left = image(a, &[100]);
            let right = image(b, pixel);
            let report = compare_pngs(left.path(), right.path()).expect(case);
            assert_eq!(
                (report.total_pixels, report.changed_pixels),
                (total, changed),
                "{case}"
            );
            assert!(
                (report.mean_abs_diff - mean).abs() < 1e-12,
                "{case}: {report:?}"
            );
        }
    }

    #[test]
    fn property_pixel_difference_is_symmetric() {
        let images = [
            image([1, 3], &[255]),
            image([3, 1], &[0, 255]),
            image([2, 2], &[0, 32, 128]),
            image([2, 3], &[4, 30, 123, 0]),
        ];
        for (i, a) in images.iter().enumerate() {
            for b in &images[i + 1..] {
                let ab = compare_pngs(a.path(), b.path()).expect("forward comparison");
                let ba = compare_pngs(b.path(), a.path()).expect("reverse comparison");
                assert_eq!(
                    (
                        ab.total_pixels,
                        ab.changed_pixels,
                        ab.changed_pixel_ratio,
                        ab.mean_abs_diff
                    ),
                    (
                        ba.total_pixels,
                        ba.changed_pixels,
                        ba.changed_pixel_ratio,
                        ba.mean_abs_diff
                    ),
                    "swapped {:?} and {:?}",
                    ab.before_dimensions,
                    ab.after_dimensions
                );
            }
        }
    }
}
