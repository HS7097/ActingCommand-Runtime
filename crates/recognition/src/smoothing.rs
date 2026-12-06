// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #392 RM-1 (the coordinator's rulings of 12-06; `contracts/display-adapter.md` section 8,
//! "A second comparison on a resampled frame"): the fixed Gaussian a template's second comparison
//! on a resampled scene smooths both sides with.
//!
//! σ is one pixel of the scene (a base pixel), and the kernel is cut at radius 3: seven 16.16
//! fixed-point weights, `exp(-k^2 / 2)` for `k = -3..=3` normalised to one and rounded to the
//! nearest integer, which sum to exactly 65536: 291, 3539, 15862, 26152, 15862, 3539, 291. A
//! smoothed pixel at `(x, y)` is `(sum_j w_j * sum_i w_i * v(x + i, y + j) + 2^31) div 2^32` over
//! `i, j` in `-3..=3`: each row is weighted first, in integers, and the one rounding (half up) is
//! the last, so the same input gives the same bytes on every host. A coordinate outside the image
//! reads its nearest pixel of the image (replicated edges). σ is this release's constant, not a
//! configuration; no other σ is read.

use super::{RecognitionError, RecognitionResult};
use image::GrayImage;

/// The kernel's σ, in thousandths of a pixel of the scene: one pixel.
pub const SIGMA_MILLI: u32 = 1000;

/// The kernel's radius in pixels: the weights reach three pixels on each side.
pub const RADIUS: u32 = 3;

/// The kernel's weights from `-RADIUS` to `RADIUS`, 16.16 fixed point; they sum to 65536.
pub const WEIGHTS: [u64; 7] = [291, 3539, 15862, 26152, 15862, 3539, 291];

/// `image` smoothed by the kernel, its own edges replicated.
pub fn smooth_gray(image: &GrayImage) -> RecognitionResult<GrayImage> {
    smooth_region(image, (0, 0, image.width(), image.height()))
}

/// 8-bit gray `pixels` of an image of `size` (width, height), row-major without padding, smoothed
/// by the kernel as [`smooth_gray`] smooths them, for images held as raw bytes.
pub fn smooth_gray_pixels(pixels: &[u8], size: (u32, u32)) -> RecognitionResult<Vec<u8>> {
    let image = GrayImage::from_raw(size.0, size.1, pixels.to_vec()).ok_or_else(|| {
        RecognitionError::fatal(format!(
            "smoothing {}x{} gray pixels got {} bytes",
            size.0,
            size.1,
            pixels.len()
        ))
    })?;
    Ok(smooth_gray(&image)?.into_raw())
}

/// The part `bounds` (left, top, width, height) of `image` smoothed by the kernel: every pixel of
/// the part reads its neighbours in `image` itself, past the part's own edges, and the edges of
/// `image` are replicated. It equals the same part of [`smooth_gray`] of the whole image.
pub fn smooth_region(
    image: &GrayImage,
    bounds: (u32, u32, u32, u32),
) -> RecognitionResult<GrayImage> {
    let (left, top, width, height) = bounds;
    let (image_width, image_height) = image.dimensions();
    let inside = left
        .checked_add(width)
        .is_some_and(|right| right <= image_width)
        && top
            .checked_add(height)
            .is_some_and(|bottom| bottom <= image_height);
    if image_width == 0 || image_height == 0 || width == 0 || height == 0 || !inside {
        return Err(RecognitionError::fatal(format!(
            "smoothing the part {width}x{height} at ({left}, {top}) of a {image_width}x{image_height} image"
        )));
    }
    let pixels = image.as_raw();
    let stride = image_width as usize;
    let last_column = i64::from(image_width) - 1;
    let last_row = i64::from(image_height) - 1;
    let radius = i64::from(RADIUS);
    let columns = width as usize;
    // The rows the part's pixels reach, `top - RADIUS` to `top + height - 1 + RADIUS` (each read
    // at its nearest row of the image), weighted along the columns: reached row `r`, column `c` of
    // the part at `r * columns + c`.
    let reached = height as usize + 2 * RADIUS as usize;
    let mut rows = vec![0_u64; reached * columns];
    for (reach, weighted) in rows.chunks_exact_mut(columns).enumerate() {
        let y = (i64::from(top) - radius + reach as i64).clamp(0, last_row) as usize;
        let line = &pixels[y * stride..(y + 1) * stride];
        for (column, slot) in weighted.iter_mut().enumerate() {
            let x = i64::from(left) + column as i64 - radius;
            *slot = WEIGHTS
                .iter()
                .enumerate()
                .map(|(k, weight)| {
                    let source = (x + k as i64).clamp(0, last_column) as usize;
                    weight * u64::from(line[source])
                })
                .sum();
        }
    }
    let mut out = Vec::with_capacity(columns * height as usize);
    for row in 0..height as usize {
        for column in 0..columns {
            let sum: u64 = WEIGHTS
                .iter()
                .enumerate()
                .map(|(k, weight)| weight * rows[(row + k) * columns + column])
                .sum();
            // The weights of each axis sum to 2^16, so `sum` is at most 255 * 2^32.
            out.push(((sum + (1 << 31)) >> 32) as u8);
        }
    }
    GrayImage::from_raw(width, height, out)
        .ok_or_else(|| RecognitionError::fatal("smoothed image buffer has the wrong length"))
}

#[cfg(test)]
#[path = "smoothing_tests.rs"]
mod tests;
