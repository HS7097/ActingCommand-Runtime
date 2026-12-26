// SPDX-License-Identifier: AGPL-3.0-only

//! Two judgements of the colors of an area that do not rest on its mean
//! (`contracts/actinglab-capabilities.md`, "Colors of an area"): how much of an area is near a color,
//! and how two areas of one frame differ.
//!
//! - **Share** ([`NearColors::share`]): how many of the area's pixels are near one of a few colors,
//!   near being what `keep_colors` keeps ([`crate::preprocess::PreprocessStep::KeepColors`]): within
//!   the tolerance on each of R, G and B.
//! - **Comparison** ([`compare`]): the per-channel median of each area and their difference, in luma
//!   and per channel. A median does not move while less than half of an area is covered; a difference
//!   does not move while both areas are shifted by one constant and neither is cut off at 0 or 255.
//! - **A pixel off.** What a declaration still holds when the thing it was measured on lies a pixel
//!   beside its area: by the area's size alone ([`one_pixel_share_milli`],
//!   [`median_holds_a_pixel`]), and on a frame by measuring the area a pixel each of the eight ways
//!   ([`moved_a_pixel`]).
//! - **Main colors** ([`main_colors`]): the colors an area is made of, to choose the above by.
//!
//! Everything is integer arithmetic over the set of the area's pixels, so the same pixels always give
//! the same answer, in whatever order they lie. An area is read as every region of a scene is: one that
//! does not lie in the frame is refused, never clipped. Nothing here locates anything, and nothing
//! here reads a package: a declaration of a share (`share` of a color probe,
//! `contracts/resource-declarations.md`, "A share of an area's pixels") is held to one rule,
//! [`ShareRule`], by the declaration gate and by the recognition pack alike.

use crate::preprocess::{Preprocess, PreprocessError, PreprocessStep, keeps_color};
use crate::{Bounds, RecognitionError, Rect, Scene, validate_rect};
use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;
use std::ops::RangeInclusive;

/// The largest tolerance: a wider one takes in other colors than the one meant. A thing whose color
/// drifts by more is not told by its share.
pub const MAX_NEAR_TOLERANCE: u8 = 32;
/// How many colors [`main_colors`] gives at most.
pub const MAIN_COLORS: usize = 3;
/// The share a declaration may ask at least, in thousandths: 0 would pass on every frame, and 1000
/// is lost by one pixel of any area.
pub const MIN_SHARE_MILLI: RangeInclusive<u32> = 1..=999;
/// The eight ways an area is moved by a pixel, `(across, down)`.
pub const ONE_PIXEL_WAYS: [(i32, i32); 8] = [
    (-1, -1),
    (0, -1),
    (1, -1),
    (-1, 0),
    (1, 0),
    (-1, 1),
    (0, 1),
    (1, 1),
];

/// Why the colors of an area were not judged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ColorAreaError {
    /// The colors are none, too many ([`crate::preprocess::MAX_COLORS`]) or not all different, as
    /// `keep_colors` refuses them.
    Colors(PreprocessError),
    /// The tolerance is above [`MAX_NEAR_TOLERANCE`].
    ToleranceOutOfRange { tolerance: u8 },
    /// The area does not lie in the frame, or has no pixel.
    Area { area: Rect, error: RecognitionError },
    /// The two areas compared share a pixel.
    AreasOverlap { region: Rect, against: Rect },
}

impl fmt::Display for ColorAreaError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Colors(error) => write!(formatter, "the colors are refused: {error}"),
            Self::ToleranceOutOfRange { tolerance } => write!(
                formatter,
                "a tolerance is 0 to {MAX_NEAR_TOLERANCE}, not {tolerance}"
            ),
            Self::Area { error, .. } => formatter.write_str(error.message()),
            Self::AreasOverlap { region, against } => write!(
                formatter,
                "the areas compared overlap: {}x{} at ({}, {}) and {}x{} at ({}, {})",
                region.width,
                region.height,
                region.x,
                region.y,
                against.width,
                against.height,
                against.x,
                against.y
            ),
        }
    }
}

impl Error for ColorAreaError {}

pub type ColorAreaResult<T> = Result<T, ColorAreaError>;

/// 1 to [`crate::preprocess::MAX_COLORS`] different colors and how far a pixel may be from one of them
/// on each channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NearColors {
    colors: Vec<[u8; 3]>,
    tolerance: u8,
}

/// How many pixels an area has and how many of them are near.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AreaShare {
    /// At least 1.
    pub pixels: u64,
    pub near_pixels: u64,
}

impl AreaShare {
    /// `floor(1000 * near_pixels / pixels)`, 0 to 1000.
    pub fn share_milli(&self) -> u32 {
        milli_of(self.near_pixels, self.pixels)
    }
}

impl NearColors {
    /// The colors are held to the rule of `keep_colors` itself.
    pub fn new(colors: Vec<[u8; 3]>, tolerance: u8) -> ColorAreaResult<Self> {
        if tolerance > MAX_NEAR_TOLERANCE {
            return Err(ColorAreaError::ToleranceOutOfRange { tolerance });
        }
        Preprocess::new(vec![PreprocessStep::KeepColors {
            colors: colors.clone(),
            tolerance,
        }])
        .map_err(ColorAreaError::Colors)?;
        Ok(Self { colors, tolerance })
    }

    /// How much of `region` of `scene` is near.
    pub fn share(&self, scene: &Scene, region: Rect) -> ColorAreaResult<AreaShare> {
        let mut share = AreaShare {
            pixels: 0,
            near_pixels: 0,
        };
        for pixel in pixels_of(scene, bounds_of(scene, region)?) {
            share.pixels += 1;
            share.near_pixels += u64::from(keeps_color(pixel, &self.colors, self.tolerance));
        }
        Ok(share)
    }
}

/// Why a declared share is refused ([`ShareRule::new`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShareRuleError {
    /// Its colors or its tolerance are refused ([`NearColors::new`]).
    Near(ColorAreaError),
    /// The least share asked is not one of [`MIN_SHARE_MILLI`].
    MinMilliOutOfRange { min_milli: u32 },
    /// The least share asked is lost by one pixel: an area of this size holds at most `limit_milli`
    /// of a thing that lies a pixel off ([`share_holds_a_pixel`]). The area is too small for the
    /// share, or the share too high for the area.
    LostByAPixel { min_milli: u32, limit_milli: u32 },
}

impl fmt::Display for ShareRuleError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Near(error) => write!(formatter, "{error}"),
            Self::MinMilliOutOfRange { min_milli } => write!(
                formatter,
                "a least share is {} to {} thousandths, not {min_milli}",
                MIN_SHARE_MILLI.start(),
                MIN_SHARE_MILLI.end()
            ),
            Self::LostByAPixel {
                min_milli,
                limit_milli,
            } => write!(
                formatter,
                "a least share of {min_milli} thousandths is lost by one pixel: an area of this size holds {limit_milli}"
            ),
        }
    }
}

impl Error for ShareRuleError {}

/// The share a declaration asks of an area: at least `min_milli` thousandths of its pixels near one
/// of the colors. The one rule of such a declaration, wherever it is read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareRule {
    near: NearColors,
    min_milli: u32,
}

/// What [`ShareRule::measure`] found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MeasuredShare {
    pub share: AreaShare,
    /// The area's per-channel median ([`median`]).
    pub median: [u8; 3],
    /// Whether the share is at least the one asked.
    pub passed: bool,
}

impl ShareRule {
    /// The rule of an area of `width` x `height`: colors and a tolerance [`NearColors`] takes, a
    /// least share of [`MIN_SHARE_MILLI`], and one the area still holds a pixel off.
    pub fn new(
        colors: Vec<[u8; 3]>,
        tolerance: u8,
        min_milli: u32,
        (width, height): (u32, u32),
    ) -> Result<Self, ShareRuleError> {
        let near = NearColors::new(colors, tolerance).map_err(ShareRuleError::Near)?;
        if !MIN_SHARE_MILLI.contains(&min_milli) {
            return Err(ShareRuleError::MinMilliOutOfRange { min_milli });
        }
        if !share_holds_a_pixel(width, height, min_milli) {
            return Err(ShareRuleError::LostByAPixel {
                min_milli,
                limit_milli: one_pixel_share_milli(width, height),
            });
        }
        Ok(Self { near, min_milli })
    }

    /// `region` of `scene` by this rule.
    pub fn measure(&self, scene: &Scene, region: Rect) -> ColorAreaResult<MeasuredShare> {
        let share = self.near.share(scene, region)?;
        Ok(MeasuredShare {
            share,
            median: median(scene, region)?,
            passed: share.share_milli() >= self.min_milli,
        })
    }
}

/// The per-channel median of `region` of `scene`: of each channel's values in order, the one at which
/// half of them is reached (the lower one of two).
pub fn median(scene: &Scene, region: Rect) -> ColorAreaResult<[u8; 3]> {
    let bounds = bounds_of(scene, region)?;
    Ok(median_of(pixels_of(scene, bounds).map(|pixel| (pixel, 1))))
}

/// `(2126 R + 7152 G + 722 B) / 10000`, rounded down: a color shifted by one constant on every channel
/// has a luma shifted by that constant.
pub fn luma([red, green, blue]: [u8; 3]) -> u8 {
    let weighted = 2126 * u32::from(red) + 7152 * u32::from(green) + 722 * u32::from(blue);
    // At most 255.
    (weighted / 10_000) as u8
}

/// Two areas of one frame, each by its median.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AreaComparison {
    pub region: [u8; 3],
    pub against: [u8; 3],
}

impl AreaComparison {
    /// The luma of `region` less that of `against`: above 0 where `region` is the lighter one.
    pub fn luma_delta(&self) -> i16 {
        i16::from(luma(self.region)) - i16::from(luma(self.against))
    }

    /// `region` less `against` on each of R, G and B.
    pub fn rgb_delta(&self) -> [i16; 3] {
        std::array::from_fn(|channel| {
            i16::from(self.region[channel]) - i16::from(self.against[channel])
        })
    }
}

/// `region` of `scene` compared with `against`, another area of it that shares no pixel with it.
pub fn compare(scene: &Scene, region: Rect, against: Rect) -> ColorAreaResult<AreaComparison> {
    if overlap(region, against) {
        return Err(ColorAreaError::AreasOverlap { region, against });
    }
    Ok(AreaComparison {
        region: median(scene, region)?,
        against: median(scene, against)?,
    })
}

/// Whether two areas share a pixel.
pub fn overlap(one: Rect, other: Rect) -> bool {
    let along = |start: i32, length: i32, other_start: i32, other_length: i32| {
        i64::from(start) < i64::from(other_start) + i64::from(other_length)
            && i64::from(other_start) < i64::from(start) + i64::from(length)
    };
    along(one.x, one.width, other.x, other.width) && along(one.y, one.height, other.y, other.height)
}

/// The share, in thousandths, an area of `width` x `height` still has of a thing that fills it when
/// that thing lies a pixel off across and down: `floor(1000 (w - 1)(h - 1) / (w h))`. A share asked
/// above it is lost by one pixel; thin areas hold little (3x12: 611).
pub fn one_pixel_share_milli(width: u32, height: u32) -> u32 {
    let area = u128::from(width) * u128::from(height);
    if area == 0 {
        return 0;
    }
    let left = u128::from(width - 1) * u128::from(height - 1);
    // At most 1000.
    (1000 * left / area) as u32
}

/// Whether a share of at least `min_milli` thousandths asked of an area of `width` x `height` still
/// holds when the thing lies a pixel off ([`one_pixel_share_milli`]).
pub fn share_holds_a_pixel(width: u32, height: u32, min_milli: u32) -> bool {
    min_milli <= one_pixel_share_milli(width, height)
}

/// Whether the median of an area of `width` x `height` is still the thing's when that lies a pixel off
/// across and down: more than half of the area is left, `2 (w - 1)(h - 1) > w h`.
pub fn median_holds_a_pixel(width: u32, height: u32) -> bool {
    let left = u128::from(width.saturating_sub(1)) * u128::from(height.saturating_sub(1));
    2 * left > u128::from(width) * u128::from(height)
}

/// `areas` moved together by a pixel each of the eight ways ([`ONE_PIXEL_WAYS`], in that order),
/// without a way that takes one of them out of `scene`'s frame: fewer than eight at its edge.
pub fn moved_a_pixel<const N: usize>(scene: &Scene, areas: [Rect; N]) -> Vec<[Rect; N]> {
    ONE_PIXEL_WAYS
        .into_iter()
        .filter_map(|(across, down)| {
            let mut moved = areas;
            for area in &mut moved {
                area.x = area.x.checked_add(across)?;
                area.y = area.y.checked_add(down)?;
                bounds_of(scene, *area).ok()?;
            }
            Some(moved)
        })
        .collect()
}

/// One of the colors an area is made of ([`main_colors`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MainColor {
    /// The per-channel median of its pixels.
    pub color: [u8; 3],
    pub pixels: u64,
    /// `floor(1000 * pixels / the area's pixels)`.
    pub share_milli: u32,
}

/// The colors most of `region` of `scene` is made of, at most [`MAIN_COLORS`], the largest first (of
/// two as large the one lower in R, then G, then B).
///
/// Colors are taken one after another from the pixels left over by those before, so that no pixel is
/// counted twice. Each time the colors left are sorted into cubes of `tolerance + 1` levels a side,
/// counted from 0 on each channel, and the cube with the most pixels is taken (of two as full the lower
/// in R, then G, then B); every pixel left that is near the median of that cube, by `tolerance` on each
/// channel, belongs to this color, the whole cube among them; the median of those pixels is the color.
/// With a tolerance of 0 these are the exact colors that occur most often.
pub fn main_colors(scene: &Scene, region: Rect, tolerance: u8) -> ColorAreaResult<Vec<MainColor>> {
    if tolerance > MAX_NEAR_TOLERANCE {
        return Err(ColorAreaError::ToleranceOutOfRange { tolerance });
    }
    let mut pixels = pixels_of(scene, bounds_of(scene, region)?).collect::<Vec<_>>();
    pixels.sort_unstable();
    let total = pixels.len() as u64;
    let mut left = pixels
        .chunk_by(|one, next| one == next)
        .map(|same| (same[0], same.len() as u64))
        .collect::<Vec<_>>();
    let side = tolerance + 1;
    let cube_of = |color: [u8; 3]| color.map(|value| value / side);
    let mut found = Vec::with_capacity(MAIN_COLORS);
    while found.len() < MAIN_COLORS {
        let mut cubes = BTreeMap::<[u8; 3], u64>::new();
        for (color, count) in &left {
            *cubes.entry(cube_of(*color)).or_default() += count;
        }
        let mut fullest: Option<([u8; 3], u64)> = None;
        for (cube, count) in cubes {
            if fullest.is_none_or(|(_, most)| count > most) {
                fullest = Some((cube, count));
            }
        }
        let Some((cube, _)) = fullest else {
            break;
        };
        let middle = median_of(
            left.iter()
                .copied()
                .filter(|(color, _)| cube_of(*color) == cube),
        );
        // The median of a cube lies in it, so every color of the cube is near it.
        let (near, others): (Vec<_>, Vec<_>) = left
            .into_iter()
            .partition(|(color, _)| keeps_color(*color, &[middle], tolerance));
        let count: u64 = near.iter().map(|(_, count)| *count).sum();
        found.push(MainColor {
            color: median_of(near.into_iter()),
            pixels: count,
            share_milli: milli_of(count, total),
        });
        left = others;
    }
    found.sort_by_key(|main| (std::cmp::Reverse(main.pixels), main.color));
    Ok(found)
}

/// Refuses an area without a pixel or one that does not lie in a frame of `width` x `height`, as every
/// judgement here refuses it.
pub fn check_area(area: Rect, width: u32, height: u32) -> ColorAreaResult<()> {
    bounds_in(area, width, height).map(|_| ())
}

/// `region` as `scene` reads it; refused when it does not lie in the frame.
fn bounds_of(scene: &Scene, region: Rect) -> ColorAreaResult<Bounds> {
    bounds_in(region, scene.width(), scene.height())
}

fn bounds_in(area: Rect, width: u32, height: u32) -> ColorAreaResult<Bounds> {
    validate_rect(area, width, height).map_err(|error| ColorAreaError::Area { area, error })
}

fn pixels_of(scene: &Scene, bounds: Bounds) -> impl Iterator<Item = [u8; 3]> {
    (bounds.y..bounds.y + bounds.height).flat_map(move |y| {
        (bounds.x..bounds.x + bounds.width).map(move |x| scene.rgb.get_pixel(x, y).0)
    })
}

/// The per-channel median of `colors`, each with how often it occurs.
fn median_of(colors: impl Iterator<Item = ([u8; 3], u64)>) -> [u8; 3] {
    let mut counts = [[0_u64; 256]; 3];
    let mut total = 0_u64;
    for (color, count) in colors {
        total += count;
        for (channel, value) in counts.iter_mut().zip(color) {
            channel[usize::from(value)] += count;
        }
    }
    counts.map(|channel| {
        let mut reached = 0_u64;
        for value in 0..u8::MAX {
            reached += channel[usize::from(value)];
            if 2 * reached >= total {
                return value;
            }
        }
        // Half of the values is not reached below 255.
        u8::MAX
    })
}

/// `floor(1000 * part / whole)` of a part of a whole that is not 0.
fn milli_of(part: u64, whole: u64) -> u32 {
    // At most 1000.
    (1000 * part / whole) as u32
}

#[cfg(test)]
#[path = "color_area_tests.rs"]
mod tests;
