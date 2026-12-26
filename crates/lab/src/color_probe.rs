// SPDX-License-Identifier: AGPL-3.0-only

//! `color probe` (MCP `ac_color_probe`; `contracts/actinglab-capabilities.md`, "Colors of an area"):
//! what the colors of one rectangle are on saved frames, measured by the algorithms of
//! `actingcommand_recognition::color_area`, so that an author sets a threshold from numbers.
//!
//! - **What it reads.** Saved frames alone, one after another: no package, no capture, no input, no
//!   Runtime; nothing is written. The answer holds numbers: neither a pixel's place nor a file's
//!   content or name.
//! - **Where the rectangle lies.** With a base it is in the base's pixels, and a frame of another size
//!   is brought to the base first by the kernel's frame gate and its one resample ([`scene_in_base`],
//!   as every offline reading brings a frame to its package's); a frame that gate does not take is
//!   refused. Without a base it is in the frames' own pixels, which are then all of one size.
//! - **A pixel off.** Every share and every difference is also measured with the rectangles moved a
//!   pixel each of the eight ways, as far as they stay in the frame. A thin rectangle holds little of
//!   its share there and is answered as it measures.
//! - **Two groups.** Given the frames that should pass and those that should not, each frame counts by
//!   the worst of its place and of a pixel off: the lowest share where it should pass, the highest
//!   where it should not. The threshold suggested lies halfway between the groups; groups that overlap
//!   get none.

use crate::display_base::scene_in_base;
use crate::layout_probe::{ProbeRect, ProbeSize};
use crate::unknown_screen_probe::saved_scene;
use actingcommand_contract::{LabError, LabResult};
use actingcommand_recognition::color_area::{
    AreaComparison, ColorAreaError, MAX_NEAR_TOLERANCE, NearColors, check_area, compare,
    main_colors, median, median_holds_a_pixel, moved_a_pixel, one_pixel_share_milli, overlap,
    share_holds_a_pixel,
};
use actingcommand_recognition::preprocess::{MAX_COLORS, PreprocessErrorReason};
use actingcommand_recognition::{Rect, Scene};
use serde::Serialize;
use serde_json::json;
use std::path::{Path, PathBuf};

/// The tolerance main colors are gathered by, and shares counted by, when none is given.
pub const COLOR_PROBE_DEFAULT_TOLERANCE: u8 = 16;
/// The tolerances every frame's share is given at beside the one asked.
const TOLERANCES: [u8; 4] = [8, 16, 24, 32];
/// How many pixels the rectangle is drawn in by on every side for the shares in `inset`.
const INSETS_PX: [u8; 2] = [1, 2];

const SCENE_FLAG: &str = "--scene";
const POS_FLAG: &str = "--pos";
const NEG_FLAG: &str = "--neg";
const RECT_FLAG: &str = "--rect";
const AGAINST_FLAG: &str = "--against";
const COLOR_FLAG: &str = "--color";
const TOLERANCE_FLAG: &str = "--tolerance";
const BASE_WIDTH_FLAG: &str = "--base-width-px";

const SHARE_APART: &str = "min_milli lies halfway between the groups: at the worst of its place and of a pixel off, every frame of pos has at least that share and every frame of neg less";
const LUMA_APART: &str = "min_delta lies halfway between the groups: at the worst of its place and of a pixel off, rect is lighter than against by at least that much on every frame of pos and by less on every frame of neg";
const RGB_APART: &str = "delta is the middle of the differences of pos, and tolerance lies halfway: at the worst of its place and of a pixel off, every frame of pos differs from delta by at most that much on each channel and every frame of neg by more on some channel";
const OVERLAP: &str = "the groups overlap: some frame of neg measures as a frame of pos does or better, so no threshold tells them apart and none is suggested";
const TOO_WIDE: &str = "the differences of pos lie further apart than the largest tolerance a color may have holds, so none is suggested";

/// What `color probe` is given: the saved frames, PNGs, of which `pos` should pass a judgement to be
/// written and `neg` should not (both or neither); the rectangle, and another one it is compared with;
/// the colors a pixel may be near, by which tolerance; and the base (width, height) the rectangles are
/// in, absent when they are in the frames' own pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColorProbeRequest {
    pub scene: Vec<PathBuf>,
    pub pos: Vec<PathBuf>,
    pub neg: Vec<PathBuf>,
    pub rect: Rect,
    pub against: Option<Rect>,
    pub colors: Vec<[u8; 3]>,
    pub tolerance: u8,
    pub base: Option<(u32, u32)>,
}

/// The least and the greatest of some values; of colors and per-channel differences, on each channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ColorSpan<T> {
    pub min: T,
    pub max: T,
}

impl<T: Copy + Ord> ColorSpan<T> {
    /// The span of `values`; none of no value.
    fn of(values: impl IntoIterator<Item = T>) -> Option<Self> {
        let mut values = values.into_iter();
        let first = values.next()?;
        Some(values.fold(
            Self {
                min: first,
                max: first,
            },
            |span, value| Self {
                min: span.min.min(value),
                max: span.max.max(value),
            },
        ))
    }
}

impl<T: Copy + Ord> ColorSpan<[T; 3]> {
    /// The span of `values` on each channel; none of no value.
    fn of_channels(values: impl IntoIterator<Item = [T; 3]>) -> Option<Self> {
        let mut values = values.into_iter();
        let first = values.next()?;
        Some(values.fold(
            Self {
                min: first,
                max: first,
            },
            |span, value| Self {
                min: std::array::from_fn(|channel| span.min[channel].min(value[channel])),
                max: std::array::from_fn(|channel| span.max[channel].max(value[channel])),
            },
        ))
    }
}

/// What the size of the rectangles alone holds when the thing measured lies a pixel off across and
/// down: the most a share can still be, and, with two rectangles, whether more than half of each is
/// left, so that their medians stay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ColorOnePixel {
    pub share_limit_milli: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub medians_hold: Option<bool>,
}

/// One of the colors the rectangle is made of (`color_area::main_colors`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ColorMain {
    pub color: [u8; 3],
    pub pixels: u64,
    pub share_milli: u32,
}

/// The share with the rectangle in its place and moved a pixel each way: how many of the eight ways
/// stay in the frame, and the span over them and its place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ColorShareMoved {
    pub ways: usize,
    pub share_milli: ColorSpan<u32>,
}

/// The share at another tolerance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ColorShareAt {
    pub tolerance: u8,
    pub share_milli: u32,
}

/// The share of the rectangle drawn in on every side; none when no pixel is left of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ColorShareInset {
    pub inset_px: u8,
    pub share_milli: Option<u32>,
}

/// How much of the rectangle is near one of the colors.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ColorShare {
    pub pixels: u64,
    pub near_pixels: u64,
    pub share_milli: u32,
    pub moved: ColorShareMoved,
    pub by_tolerance: Vec<ColorShareAt>,
    pub inset: Vec<ColorShareInset>,
}

/// The differences with both rectangles in their place and moved together a pixel each way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ColorCompareMoved {
    pub ways: usize,
    pub luma_delta: ColorSpan<i16>,
    pub rgb_delta: ColorSpan<[i16; 3]>,
}

/// The rectangle less the one it is compared with, by their medians.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ColorCompare {
    pub against_median: [u8; 3],
    pub luma_delta: i16,
    pub rgb_delta: [i16; 3],
    pub moved: ColorCompareMoved,
}

/// What was measured on one frame: the size it was saved in and the colors of the rectangle, its share
/// with colors given and its comparison with a second rectangle given.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ColorFrame {
    pub frame: ProbeSize,
    pub median: [u8; 3],
    pub mean: [u8; 3],
    pub main_colors: Vec<ColorMain>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub share: Option<ColorShare>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compare: Option<ColorCompare>,
}

/// The least and the greatest over the frames of `scene`; the members beginning with `moved_` over
/// their places a pixel off too.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ColorRange {
    pub median: ColorSpan<[u8; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub share_milli: Option<ColorSpan<u32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub moved_share_milli: Option<ColorSpan<u32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub luma_delta: Option<ColorSpan<i16>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub moved_luma_delta: Option<ColorSpan<i16>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rgb_delta: Option<ColorSpan<[i16; 3]>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub moved_rgb_delta: Option<ColorSpan<[i16; 3]>>,
}

/// One measure over the two groups: the span of each group's frames, each frame at its worst (of the
/// per-channel difference, which has no worse side, over all its places); whether
/// a threshold tells the groups apart, that threshold, and the same in a sentence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ColorGroups<T, S> {
    pub pos: ColorSpan<T>,
    pub neg: ColorSpan<T>,
    pub separable: bool,
    pub suggested: Option<S>,
    pub reading: &'static str,
}

/// The least share to ask, how far each group is from it, and whether the rectangle's size holds it a
/// pixel off (`color_area::share_holds_a_pixel`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct SuggestedShare {
    pub min_milli: u32,
    pub margin_pos: u32,
    pub margin_neg: u32,
    pub holds_a_pixel: bool,
}

/// The least difference in luma to ask, and how far each group is from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct SuggestedLuma {
    pub min_delta: i16,
    pub margin_pos: i16,
    pub margin_neg: i16,
}

/// The per-channel difference to ask and how far from it a frame may be on each channel, and how far
/// each group is from that tolerance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct SuggestedRgb {
    pub delta: [i16; 3],
    pub tolerance: u8,
    pub margin_pos: u16,
    pub margin_neg: u16,
}

/// The two groups by each measure asked: the share with colors given, the two differences with a
/// second rectangle given.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ColorGroupsAnswer {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub share_milli: Option<ColorGroups<u32, SuggestedShare>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub luma_delta: Option<ColorGroups<i16, SuggestedLuma>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rgb_delta: Option<ColorGroups<[i16; 3], SuggestedRgb>>,
}

/// The answer of `color probe`. The frames of each list are in the order given.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ColorProbeResponse {
    pub rect: ProbeRect,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub against: Option<ProbeRect>,
    /// The base the rectangles are in; absent when they are in the frames' own pixels.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base: Option<ProbeSize>,
    pub colors: Vec<[u8; 3]>,
    pub tolerance: u8,
    pub one_pixel: ColorOnePixel,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub scene: Vec<ColorFrame>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pos: Vec<ColorFrame>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub neg: Vec<ColorFrame>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range: Option<ColorRange>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub groups: Option<ColorGroupsAnswer>,
}

/// Measures the frames `request` names (see the module header). What it asks is refused before a frame
/// is read (`validation_failed` naming the argument) but for what only a frame tells: a rectangle that
/// does not lie in frames given without a base, and such frames of two sizes. A frame the gate does not
/// bring to the base is `lab_scene_size_unsupported`; one refused frame refuses the whole answer.
pub fn probe_colors(request: &ColorProbeRequest) -> LabResult<ColorProbeResponse> {
    let near = asked(request)?;
    let mut size = None;
    let mut group = |paths: &[PathBuf]| -> LabResult<Vec<Measured>> {
        paths
            .iter()
            .map(|path| {
                let saved = saved_scene(path)?;
                let given = (saved.width(), saved.height());
                let scene = on_base(saved, request.base, path)?;
                if request.base.is_none() && *size.get_or_insert(given) != given {
                    return Err(refused(
                        BASE_WIDTH_FLAG,
                        "required",
                        "the frames are not all of one size: the rectangle means the same on them \
                         only in the pixels of a base, given by its width and its height"
                            .to_owned(),
                    ));
                }
                measure(&scene, given, request, &near).map_err(|error| {
                    let refusal = area_refused(&error, request);
                    LabError {
                        message: format!("{}: {}", path.display(), refusal.message),
                        ..refusal
                    }
                })
            })
            .collect()
    };
    let scene = group(&request.scene)?;
    let pos = group(&request.pos)?;
    let neg = group(&request.neg)?;
    let size_of = |rect: Rect| (rect.width.unsigned_abs(), rect.height.unsigned_abs());
    let (width, height) = size_of(request.rect);
    Ok(ColorProbeResponse {
        rect: answered(request.rect),
        against: request.against.map(answered),
        base: request
            .base
            .map(|(width, height)| ProbeSize { width, height }),
        colors: request.colors.clone(),
        tolerance: request.tolerance,
        one_pixel: ColorOnePixel {
            share_limit_milli: one_pixel_share_milli(width, height),
            medians_hold: request.against.map(|against| {
                let (across, down) = size_of(against);
                median_holds_a_pixel(width, height) && median_holds_a_pixel(across, down)
            }),
        },
        range: range(&scene),
        groups: (!pos.is_empty()).then(|| ColorGroupsAnswer {
            share_milli: share_groups(&pos, &neg, (width, height)),
            luma_delta: luma_groups(&pos, &neg),
            rgb_delta: rgb_groups(&pos, &neg),
        }),
        scene: frames(scene),
        pos: frames(pos),
        neg: frames(neg),
    })
}

/// The colors asked, at the tolerance asked first and then at each of [`TOLERANCES`]; empty without
/// colors.
fn asked(request: &ColorProbeRequest) -> LabResult<Vec<NearColors>> {
    let required =
        |argument: &str, message: &str| Err(refused(argument, "required", message.to_owned()));
    if request.scene.is_empty() && request.pos.is_empty() && request.neg.is_empty() {
        return required(
            SCENE_FLAG,
            "color probe measures saved frames: give one or more by --scene, or two groups of them \
             by --pos and --neg",
        );
    }
    match (request.pos.is_empty(), request.neg.is_empty()) {
        (true, false) => {
            return required(
                POS_FLAG,
                "--neg names frames that should not pass: give those that should by --pos",
            );
        }
        (false, true) => {
            return required(
                NEG_FLAG,
                "--pos names frames that should pass: give those that should not by --neg",
            );
        }
        (false, false) if request.colors.is_empty() && request.against.is_none() => {
            return required(
                COLOR_FLAG,
                "two groups are told apart by the share of a color or by a second rectangle: give \
                 --color or --against",
            );
        }
        _ => {}
    }
    let refuse = |error: ColorAreaError| area_refused(&error, request);
    // Without a base only a frame tells how far a rectangle may reach.
    let (width, height) = request.base.unwrap_or((u32::MAX, u32::MAX));
    check_area(request.rect, width, height).map_err(refuse)?;
    if let Some(against) = request.against {
        check_area(against, width, height).map_err(refuse)?;
        if overlap(request.rect, against) {
            return Err(refuse(ColorAreaError::AreasOverlap {
                region: request.rect,
                against,
            }));
        }
    }
    if request.tolerance > MAX_NEAR_TOLERANCE {
        return Err(refuse(ColorAreaError::ToleranceOutOfRange {
            tolerance: request.tolerance,
        }));
    }
    if request.colors.is_empty() {
        return Ok(Vec::new());
    }
    std::iter::once(request.tolerance)
        .chain(TOLERANCES)
        .map(|tolerance| NearColors::new(request.colors.clone(), tolerance).map_err(refuse))
        .collect()
}

/// `validation_failed` naming `argument` with its `problem`.
fn refused(argument: &str, problem: &str, message: String) -> LabError {
    LabError::usage(message)
        .with_details(json!({"argument": argument, "argument_problem": problem}))
}

/// The refusal of what `request` asks by the algorithms' own error, naming the argument.
fn area_refused(error: &ColorAreaError, request: &ColorProbeRequest) -> LabError {
    let ranged = |argument: &str, least: usize, most: usize| {
        LabError::usage(error.to_string()).with_details(json!({
            "argument": argument,
            "argument_problem": "out_of_range",
            "range_min": least,
            "range_max": most,
        }))
    };
    match error {
        ColorAreaError::Colors(refusal) => match refusal.reason() {
            PreprocessErrorReason::ColorRepeated { .. } => {
                refused(COLOR_FLAG, "repeated", error.to_string())
            }
            _ => ranged(COLOR_FLAG, 1, MAX_COLORS),
        },
        ColorAreaError::ToleranceOutOfRange { .. } => {
            ranged(TOLERANCE_FLAG, 0, usize::from(MAX_NEAR_TOLERANCE))
        }
        ColorAreaError::Area { area, .. } => {
            let argument = if *area == request.rect {
                RECT_FLAG
            } else {
                AGAINST_FLAG
            };
            refused(argument, "out_of_range", error.to_string())
        }
        ColorAreaError::AreasOverlap { .. } => {
            refused(AGAINST_FLAG, "conflicting", error.to_string())
        }
    }
}

/// The frame read from `path` on the base given, as every offline reading brings a scene to its
/// package's; as it is without one.
fn on_base(scene: Scene, base: Option<(u32, u32)>, path: &Path) -> LabResult<Scene> {
    match scene_in_base(base, scene) {
        Ok((scene, _)) => Ok(scene),
        Err(refusal) => Err(LabError {
            message: format!(
                "{}: {} (the base given stands for a package's coordinate_space)",
                path.display(),
                refusal.message
            ),
            ..refusal
        }),
    }
}

/// One frame measured: its answer, and its comparison in its place and a pixel each way.
struct Measured {
    answer: ColorFrame,
    compared: Vec<AreaComparison>,
}

fn frames(measured: Vec<Measured>) -> Vec<ColorFrame> {
    measured.into_iter().map(|frame| frame.answer).collect()
}

/// What `request` asks of `scene`, a frame saved at the size `given`; `near` as [`asked`] gives it.
fn measure(
    scene: &Scene,
    given: (u32, u32),
    request: &ColorProbeRequest,
    near: &[NearColors],
) -> Result<Measured, ColorAreaError> {
    let rect = request.rect;
    let median = median(scene, rect)?;
    let mean = scene
        .compare_color(rect, median)
        .map_err(|error| ColorAreaError::Area { area: rect, error })?
        .mean;
    let main_colors = main_colors(scene, rect, request.tolerance)?
        .into_iter()
        .map(|main| ColorMain {
            color: main.color,
            pixels: main.pixels,
            share_milli: main.share_milli,
        })
        .collect();
    let share = match near.split_first() {
        Some((asked, others)) => Some(share(scene, rect, asked, others)?),
        None => None,
    };
    let compared = match request.against {
        Some(against) => {
            let mut compared = vec![compare(scene, rect, against)?];
            for [rect, against] in moved_a_pixel(scene, [rect, against]) {
                compared.push(compare(scene, rect, against)?);
            }
            compared
        }
        None => Vec::new(),
    };
    Ok(Measured {
        answer: ColorFrame {
            frame: ProbeSize {
                width: given.0,
                height: given.1,
            },
            median,
            mean,
            main_colors,
            share,
            compare: comparison(&compared),
        },
        compared,
    })
}

/// The share of `rect` near the colors `asked`, and near the same colors at the tolerances of `others`.
fn share(
    scene: &Scene,
    rect: Rect,
    asked: &NearColors,
    others: &[NearColors],
) -> Result<ColorShare, ColorAreaError> {
    let placed = asked.share(scene, rect)?;
    let share_milli = placed.share_milli();
    let mut span = ColorSpan {
        min: share_milli,
        max: share_milli,
    };
    let moved = moved_a_pixel(scene, [rect]);
    for [moved] in &moved {
        let share_milli = asked.share(scene, *moved)?.share_milli();
        span.min = span.min.min(share_milli);
        span.max = span.max.max(share_milli);
    }
    let mut by_tolerance = Vec::with_capacity(TOLERANCES.len());
    for (tolerance, near) in TOLERANCES.into_iter().zip(others) {
        by_tolerance.push(ColorShareAt {
            tolerance,
            share_milli: near.share(scene, rect)?.share_milli(),
        });
    }
    let mut inset = Vec::with_capacity(INSETS_PX.len());
    for inset_px in INSETS_PX {
        let by = i32::from(inset_px);
        let inner = Rect {
            x: rect.x + by,
            y: rect.y + by,
            width: rect.width - 2 * by,
            height: rect.height - 2 * by,
        };
        let left = inner.width > 0 && inner.height > 0;
        inset.push(ColorShareInset {
            inset_px,
            share_milli: if left {
                Some(asked.share(scene, inner)?.share_milli())
            } else {
                None
            },
        });
    }
    Ok(ColorShare {
        pixels: placed.pixels,
        near_pixels: placed.near_pixels,
        share_milli,
        moved: ColorShareMoved {
            ways: moved.len(),
            share_milli: span,
        },
        by_tolerance,
        inset,
    })
}

/// The comparison `compared` holds: in its place first, then a pixel each way; none of none.
fn comparison(compared: &[AreaComparison]) -> Option<ColorCompare> {
    let (placed, moved) = compared.split_first()?;
    Some(ColorCompare {
        against_median: placed.against,
        luma_delta: placed.luma_delta(),
        rgb_delta: placed.rgb_delta(),
        moved: ColorCompareMoved {
            ways: moved.len(),
            luma_delta: ColorSpan::of(compared.iter().map(AreaComparison::luma_delta))?,
            rgb_delta: ColorSpan::of_channels(compared.iter().map(AreaComparison::rgb_delta))?,
        },
    })
}

/// The span over the frames of `scene`; none without one.
fn range(scene: &[Measured]) -> Option<ColorRange> {
    let shares = || scene.iter().filter_map(|frame| frame.answer.share.as_ref());
    let placed = || scene.iter().filter_map(|frame| frame.compared.first());
    let compared = || scene.iter().flat_map(|frame| &frame.compared);
    Some(ColorRange {
        median: ColorSpan::of_channels(scene.iter().map(|frame| frame.answer.median))?,
        share_milli: ColorSpan::of(shares().map(|share| share.share_milli)),
        moved_share_milli: ColorSpan::of(shares().flat_map(|share| {
            let span = share.moved.share_milli;
            [span.min, span.max]
        })),
        luma_delta: ColorSpan::of(placed().map(AreaComparison::luma_delta)),
        moved_luma_delta: ColorSpan::of(compared().map(AreaComparison::luma_delta)),
        rgb_delta: ColorSpan::of_channels(placed().map(AreaComparison::rgb_delta)),
        moved_rgb_delta: ColorSpan::of_channels(compared().map(AreaComparison::rgb_delta)),
    })
}

/// The groups by their shares, of a rectangle of `size`; none without colors.
fn share_groups(
    pos: &[Measured],
    neg: &[Measured],
    size: (u32, u32),
) -> Option<ColorGroups<u32, SuggestedShare>> {
    let moved = |group: &[Measured]| {
        group
            .iter()
            .filter_map(|frame| frame.answer.share.as_ref())
            .map(|share| share.moved.share_milli)
            .collect::<Vec<_>>()
    };
    let pos = ColorSpan::of(moved(pos).into_iter().map(|span| span.min))?;
    let neg = ColorSpan::of(moved(neg).into_iter().map(|span| span.max))?;
    let suggested = (neg.max < pos.min).then(|| {
        // Above neg.max, and at most pos.min.
        let min_milli = (neg.max + pos.min).div_ceil(2);
        SuggestedShare {
            min_milli,
            margin_pos: pos.min - min_milli,
            margin_neg: min_milli - neg.max,
            holds_a_pixel: share_holds_a_pixel(size.0, size.1, min_milli),
        }
    });
    Some(ColorGroups {
        pos,
        neg,
        separable: suggested.is_some(),
        suggested,
        reading: if suggested.is_some() {
            SHARE_APART
        } else {
            OVERLAP
        },
    })
}

/// The groups by the difference in luma; none without a second rectangle.
fn luma_groups(pos: &[Measured], neg: &[Measured]) -> Option<ColorGroups<i16, SuggestedLuma>> {
    let moved = |group: &[Measured]| {
        group
            .iter()
            .filter_map(|frame| frame.answer.compare)
            .map(|compare| compare.moved.luma_delta)
            .collect::<Vec<_>>()
    };
    let pos = ColorSpan::of(moved(pos).into_iter().map(|span| span.min))?;
    let neg = ColorSpan::of(moved(neg).into_iter().map(|span| span.max))?;
    let suggested = (neg.max < pos.min).then(|| {
        // Above neg.max, and at most pos.min, below 0 too.
        let min_delta = (neg.max + pos.min + 1).div_euclid(2);
        SuggestedLuma {
            min_delta,
            margin_pos: pos.min - min_delta,
            margin_neg: min_delta - neg.max,
        }
    });
    Some(ColorGroups {
        pos,
        neg,
        separable: suggested.is_some(),
        suggested,
        reading: if suggested.is_some() {
            LUMA_APART
        } else {
            OVERLAP
        },
    })
}

/// The groups by the difference on each channel; none without a second rectangle. The difference to ask
/// is the middle of those of `pos`; a frame is as far from it as its furthest channel is, at its worst
/// place: the furthest for `pos`, the nearest for `neg`.
fn rgb_groups(pos: &[Measured], neg: &[Measured]) -> Option<ColorGroups<[i16; 3], SuggestedRgb>> {
    let deltas = |group: &[Measured]| {
        group
            .iter()
            .flat_map(|frame| &frame.compared)
            .map(AreaComparison::rgb_delta)
            .collect::<Vec<_>>()
    };
    let (pos_deltas, neg_deltas) = (deltas(pos), deltas(neg));
    let pos = ColorSpan::of_channels(pos_deltas.iter().copied())?;
    let neg = ColorSpan::of_channels(neg_deltas.iter().copied())?;
    let delta: [i16; 3] =
        std::array::from_fn(|channel| (pos.min[channel] + pos.max[channel]).div_euclid(2));
    let away = |from: &[i16; 3]| {
        from.iter()
            .zip(delta)
            .map(|(value, wanted)| value.abs_diff(wanted))
            .fold(0, u16::max)
    };
    let furthest = pos_deltas.iter().map(away).max()?;
    let nearest = neg_deltas.iter().map(away).min()?;
    let halfway = u16::midpoint(furthest, nearest).min(u16::from(MAX_NEAR_TOLERANCE));
    let (suggested, reading) = if furthest >= nearest {
        (None, OVERLAP)
    } else if furthest > halfway {
        (None, TOO_WIDE)
    } else {
        // At least `furthest`, and below `nearest`; at most 32.
        let suggested = SuggestedRgb {
            delta,
            tolerance: halfway as u8,
            margin_pos: halfway - furthest,
            margin_neg: nearest - halfway,
        };
        (Some(suggested), RGB_APART)
    };
    Some(ColorGroups {
        pos,
        neg,
        separable: suggested.is_some(),
        suggested,
        reading,
    })
}

fn answered(rect: Rect) -> ProbeRect {
    ProbeRect {
        x: i64::from(rect.x),
        y: i64::from(rect.y),
        width: i64::from(rect.width),
        height: i64::from(rect.height),
    }
}
