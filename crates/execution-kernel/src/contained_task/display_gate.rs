// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #392 / #401 DA-2a (model 392 v1.2 §0.2 C1 and C10, §3.2, §5.1, §12.1 row DA-2a;
//! `contracts/display-adapter.md` section 8): the display adapter's frame gate. Every frame the
//! kernel recognises goes through `Resolution::validate_frame`, at each of its six entries (the
//! entry page, a navigation locate, a sample, a page frame, a reading's agreement frame and the
//! Lab's dry-run select). The gate builds the frame's display map M from the frame's size and its
//! producer's geometry, the package's base and the game's declaration (the run's, read in its
//! preparation), with the adapter crate:
//!
//! - **the identity** (a frame of the base's size): the frame is its own scale frame and its
//!   buffer is used as it is, so a 1280x720 package on a 1280x720 frame recognises byte for byte
//!   as before;
//! - **a pure scale** (a larger frame of the base's ratio): the frame is resampled once to the
//!   base's size with the REC-5 primitive, and recognition, its regions and its lengths stay in
//!   base pixels;
//! - **a translation** (Workflow #392 DA-2b-A; an uncropped frame, not turned, under a game's
//!   declaration that gives it room beyond the base): the frame is resampled once to its scale
//!   frame, `Wc` x `Hc`, by the same primitive, and its scene carries the map
//!   (`TranslatedScene`), so that every region recognition reads on it is placed by the map
//!   (`RecognitionEvaluator::on_scene`; search hints corner by corner, positional boxes whole with
//!   the zone of their centre) while its lengths stay base pixels. Fix round 1: only while its
//!   anchor area is at least the base along both axes (`anchors_hold_the_base`), where no
//!   region's placement is refused. Workflow #522 S1 (the coordinator's ruling of 12-14, item 3):
//!   a translation whose anchor area is smaller than the base along an axis passes too, its search
//!   hints never smaller than themselves and its positional boxes cut at the scale frame. Workflow
//!   #522 S3a: under a rule by `factor` a search hint is, along each axis, the envelope of its
//!   places by the start, the middle and the end (grown by |room| towards the room's side), cut to
//!   the scale frame, whatever its corners' zones;
//! - **anything else** (a frame cropped from its display, a frame turned upright) waits for a
//!   later slice: `display_map_unresolved` with `translation_unsupported` (a turned frame:
//!   `orientation_mismatch`) at `display_map_build`, and the run ends with no input;
//! - **a frame the map refuses**: `display_map_unresolved` with the map's own `display_problem`
//!   (a frame whose geometry does not show its display: `contained_task_frame_invalid`).
//!
//! Evidence leaves the adapter in device-frame pixels: a recognised target's region is the
//! device box that covers it (outward rounding). The kernel makes every input in base pixels;
//! Workflow #392 DA-3: the host's input of a run maps it to the device frame under the frame's
//! map (`DisplayMap::admit_input`, `device_input`).
//!
//! Workflow #392 DA-5ab (`contracts/display-adapter.md` section 11): the Lab's frames take the
//! same gate. A frame a Lab operation observes, read back from its picture, carries no producer
//! geometry, and the Lab reads no game declaration: [`lab_scene_on_base`] brings it to its
//! package's base with this gate's own map and resample, and [`lab_display_map`] gives the map a
//! Lab operation's input leaves under (`DisplayMap::send_input`, the run's exit). Workflow #392
//! DA-2b-C1: the Lab's requests the Runtime serves take the rule a run of their instance takes:
//! [`lab_scene_under`] and [`lab_display_map_under`] are the same two with that rule (without one,
//! the two themselves, which the Lab's offline scenes and its client keep), and
//! [`lab_found_box_on_base`] brings a box an element names on a translated frame's scale frame
//! back to the base as a run brings back the box a click follows.
//!
//! Workflow #392 DA-2b-A: the kernel's own regions are placed by the same map: a stability
//! region and a still-frames region are positional boxes. What that slice did not do under a
//! translation was refused before it started, with the input side's token
//! (`translation_unsupported`): an input the kernel would draw from what it recognised and a
//! scan's or a list reading's viewports, which move the list by input.
//!
//! Workflow #392 DA-2b-S (`contracts/display-adapter.md` sections 4 and 8): a scan's session (a
//! select step's scan, a list reading) runs on a translated frame, its tracking area and its
//! layout's readable band placed once, by the dispatched frame's map. Fix round 1 (the
//! coordinator's ruling of 2026-12-03): both are the rulers the session measures by, so each is a
//! positional box, moved whole with the zone of its centre ([`scan_geometry_rect`]). Fix round 2
//! (the coordinator's ruling of 2026-12-03): its drags are drawn only in the part of the base the
//! map moves within the scan's position tolerance of the tracking area ([`scan_draw_part`]), not
//! cut to the tracking area, so both ends of a drag move alike, and a drag the session can make
//! with a box that keeps nothing there is refused before the scan sends anything
//! ([`scan_draw_refused`]); its moves leave as every input does. Workflow #522 S4e (the
//! coordinator's rulings of 12-20 on anchored scans): a scan whose layout declares its anchor
//! places both with that anchor, wholly inside the scale frame, and draws its drags as declared,
//! each box wholly inside the scale frame where the anchor places it ([`scan_box_fits`]), so a
//! drag follows the tracking area's anchor and nothing is cut or refused for its zones; fix round
//! 1: a page flip's box too, and a select's tap on such a layout leaves in the same anchor.
//!
//! Workflow #392 DA-2b-B (`contracts/display-adapter.md` section 10): the kernel draws every input
//! of a translated frame in base pixels as on any other frame, and the host maps it. A box an
//! input follows that recognition found on the scale frame (a target's match or located text, a
//! candidate's click placed from its anchor's match) is first brought back to the base box the
//! frame's map places there ([`base_click_box`]), and a `target_center` tap to the base point at
//! the placed box's centre ([`base_centre_tap`]); one that lies between two zones' stretches is
//! `display_map_unresolved` (`between_zones`) at `display_input_map`, before anything is drawn.

use super::{ClickRect, ContainedTaskError, ExecutionKernelCode, Resolution, scene_from_pixels};
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    CandidateRect, CaptureExtent, CaptureGeometryObservation, CaptureGeometryUnknownReason,
    CaptureInsets, DisplayAnchor, DisplayMapKind, DisplayScaleBy, RecognizedTarget,
    StandardPackDisplayLayout,
};
use actingcommand_device::{Frame, PixelFormat};
use actingcommand_display_adapter::{
    Anchor, DisplayCode, DisplayLocation, DisplayMap, DisplayMapError, DisplayMapUnresolved,
    DisplayObservation, DisplayProblem, DisplayRule, Rect, RegionClass,
};
use actingcommand_recognition::resample::resample_pixels;
use actingcommand_recognition::{Scene, SceneLayoutKey, SceneRegionClass};
use actingcommand_recognition_pack::{PlacedEvaluator, RecognitionEvaluator};
use std::sync::Arc;

/// One delivered frame through the gate: its map M and the scale frame recognition sees.
pub(super) struct ScaleFrame<'a> {
    frame: FramePixels<'a>,
    map: DisplayMap,
    /// The frame resampled to the scale frame under a pure scale (Workflow #392 DA-2b-A: and a
    /// translation); `None` under the identity, where the frame's own buffer is the scale frame.
    resampled: Option<Vec<u8>>,
}

/// The pixels a stability sample is cut from: a delivered frame's, or a scale frame's.
#[derive(Clone, Copy)]
pub(super) struct FramePixels<'a> {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) pixel_format: PixelFormat,
    pub(super) pixels: &'a [u8],
}

impl<'a> From<&'a Frame> for FramePixels<'a> {
    fn from(frame: &'a Frame) -> Self {
        Self {
            width: frame.width,
            height: frame.height,
            pixel_format: frame.pixel_format,
            pixels: frame.pixels.as_slice(),
        }
    }
}

impl<'a> From<&'a ScaleFrame<'_>> for FramePixels<'a> {
    fn from(scale: &'a ScaleFrame<'_>) -> Self {
        scale.pixels()
    }
}

impl Resolution {
    /// The gate (see the module header): the scale frame of `frame` under the game's declaration
    /// `layout` (`None` without one), or the frame's refusal.
    pub(super) fn validate_frame<'a>(
        &self,
        frame: &'a Frame,
        layout: Option<&StandardPackDisplayLayout>,
    ) -> Result<ScaleFrame<'a>, ContainedTaskError> {
        self.validate_frame_with(frame, layout, None)
    }

    /// Workflow #392 DA-2b-C1 fix round 1 (`contracts/display-adapter.md` section 11): the gate of
    /// [`Self::validate_frame`] for a frame a runtime captured, with `read_back_insets`, the safe
    /// area's insets the runtime gives a frame whose producer recorded no geometry
    /// (`ContainedTaskRuntime::read_back_safe_insets`; `None`, the gate itself).
    pub(super) fn validate_frame_with<'a>(
        &self,
        frame: &'a Frame,
        layout: Option<&StandardPackDisplayLayout>,
        read_back_insets: Option<CaptureInsets>,
    ) -> Result<ScaleFrame<'a>, ContainedTaskError> {
        self.validate_pixels(
            FramePixels::from(frame),
            &frame.geometry,
            layout,
            read_back_insets,
        )
    }

    /// The gate over a frame's pixels and the geometry its producer recorded with it
    /// (Workflow #392 DA-5ab: the one implementation the Lab's frames take too): the frame's map
    /// ([`Self::frame_map`]) and, under a pure scale, the frame resampled once to the scale frame.
    fn validate_pixels<'a>(
        &self,
        frame: FramePixels<'a>,
        geometry: &CaptureGeometryObservation,
        layout: Option<&StandardPackDisplayLayout>,
        read_back_insets: Option<CaptureInsets>,
    ) -> Result<ScaleFrame<'a>, ContainedTaskError> {
        let map = self.frame_map(
            frame.width,
            frame.height,
            geometry,
            layout,
            read_back_insets,
        )?;
        let resampled = match map.kind() {
            DisplayMapKind::Identity => None,
            DisplayMapKind::Scale | DisplayMapKind::Translate => {
                let target = map.scale_frame_extent();
                let channels = match frame.pixel_format {
                    PixelFormat::Rgb8 => 3,
                    PixelFormat::Rgba8 => 4,
                };
                Some(
                    resample_pixels(
                        frame.pixels,
                        (frame.width, frame.height),
                        channels,
                        (target.width(), target.height()),
                    )
                    .map_err(|_| frame_invalid())?,
                )
            }
        };
        Ok(ScaleFrame {
            frame,
            map,
            resampled,
        })
    }

    /// The map M of a delivered frame of `width` x `height` with its producer's `geometry`, under
    /// the game's declaration `layout`: the identity, a pure scale or (Workflow #392 DA-2b-A) a
    /// translation of an uncropped frame (see the module header); a cropped or a turned frame, and
    /// a frame the map refuses, is the frame's refusal. Workflow #392 DA-2b-C1 fix round 1: a frame
    /// whose producer recorded no geometry shows itself with `read_back_insets` as its insets in
    /// use (`None`: none, as before).
    fn frame_map(
        &self,
        width: u32,
        height: u32,
        geometry: &CaptureGeometryObservation,
        layout: Option<&StandardPackDisplayLayout>,
        read_back_insets: Option<CaptureInsets>,
    ) -> Result<DisplayMap, ContainedTaskError> {
        let base = CaptureExtent::new(self.width, self.height).ok_or_else(|| {
            ContainedTaskError::new(ExecutionKernelCode::ContainedTaskResolutionInvalid.code())
        })?;
        let delivered = CaptureExtent::new(width, height).ok_or_else(frame_invalid)?;
        let mut observation = DisplayObservation::of_frame(delivered, geometry);
        if !matches!(geometry, CaptureGeometryObservation::Observed(_)) {
            observation.insets = read_back_insets;
        }
        let map = DisplayMap::build(base, observation, layout.map(DisplayRule::from))
            .map_err(|error| refusal(error, delivered, base))?;
        let waits = |problem| {
            refused(DisplayMapUnresolved {
                problem,
                stage: DisplayLocation::MapBuild,
                frame: delivered,
                base,
            })
        };
        if map.turn().is_some() {
            return Err(waits(DisplayProblem::OrientationMismatch));
        }
        // Workflow #392 DA-2b-A: a translation of an uncropped frame passes; a cropped frame
        // still waits, whatever its map. Fix round 1 refused a translation whose anchor area is
        // smaller than the base along either axis too, whose room is negative there. Workflow #522
        // S1 (the coordinator's ruling of 12-14, item 3): it passes, as the input side admits it
        // (`DisplayMap::admit_input`): a search hint is never smaller than itself there and a
        // positional box keeps its size, cut at the scale frame.
        if map.crop().is_some() {
            return Err(waits(DisplayProblem::TranslationUnsupported));
        }
        Ok(map)
    }
}

/// Workflow #392 DA-2b-A (`contracts/display-adapter.md` sections 4 and 8): a translated frame's
/// map as its scene carries it. Recognition asks it where each base region lies in the scale
/// frame (`DisplayMap::map_region`: a search hint corner by corner, a positional box whole with
/// the zone of its centre), so that the map stays the one implementation of the nine-grid.
#[derive(Debug)]
struct TranslatedScene(DisplayMap);

impl actingcommand_recognition::SceneLayout for TranslatedScene {
    fn key(&self) -> SceneLayoutKey {
        let base = self.0.base();
        let anchors = self.0.anchor_area();
        let frame = self.0.frame_area();
        // Workflow #522 S4b (`contracts/display-adapter.md` section 8, "A declared anchor"): and
        // the rule's kind, since a search hint without an anchor is placed otherwise under a rule
        // by `factor` (S3a) than under one by `height` or `width` that gives the same map, so two
        // such scenes never share a placed copy.
        let rule = match self.0.rule().map(|rule| rule.scale_by) {
            None => 0,
            Some(DisplayScaleBy::Height) => 1,
            Some(DisplayScaleBy::Width) => 2,
            Some(DisplayScaleBy::Factor) => 3,
        };
        [
            i64::from(base.width()),
            i64::from(base.height()),
            anchors.x,
            anchors.y,
            anchors.width,
            anchors.height,
            frame.x,
            frame.y,
            frame.width,
            frame.height,
            rule,
        ]
    }

    fn place(
        &self,
        region: actingcommand_recognition::Rect,
        class: SceneRegionClass,
        anchor: Option<DisplayAnchor>,
    ) -> Result<actingcommand_recognition::Rect, Outcome> {
        let class = match class {
            SceneRegionClass::SearchHint => RegionClass::SearchHint,
            SceneRegionClass::Positional => RegionClass::Positional,
        };
        // Workflow #522 S4b: a region whose package declares its anchor is placed with it (the
        // adapter's S4a placements: a search hint moved whole and never grown, a positional box
        // wholly inside the scale frame or `outside_frame`); every other region as before.
        let placed = self
            .0
            .map_region(
                Rect::new(
                    i64::from(region.x),
                    i64::from(region.y),
                    i64::from(region.width),
                    i64::from(region.height),
                ),
                anchor.map(adapter_anchor),
                class,
            )
            .map_err(|refused| refused.outcome())?;
        let narrow = |value: i64| {
            i32::try_from(value).map_err(|_| {
                DisplayMapUnresolved {
                    problem: DisplayProblem::OutsideFrame,
                    stage: DisplayLocation::RegionMap,
                    frame: self.0.frame(),
                    base: self.0.base(),
                }
                .outcome()
            })
        };
        Ok(actingcommand_recognition::Rect {
            x: narrow(placed.x)?,
            y: narrow(placed.y)?,
            width: narrow(placed.width)?,
            height: narrow(placed.height)?,
        })
    }
}

/// Workflow #522 S4b: the display adapter's anchor of the word a package declares
/// (`display_anchor`), the same pair of zones.
fn adapter_anchor(anchor: DisplayAnchor) -> Anchor {
    match anchor {
        DisplayAnchor::TopLeft => Anchor::TopLeft,
        DisplayAnchor::Top => Anchor::Top,
        DisplayAnchor::TopRight => Anchor::TopRight,
        DisplayAnchor::Left => Anchor::Left,
        DisplayAnchor::Center => Anchor::Center,
        DisplayAnchor::Right => Anchor::Right,
        DisplayAnchor::BottomLeft => Anchor::BottomLeft,
        DisplayAnchor::Bottom => Anchor::Bottom,
        DisplayAnchor::BottomRight => Anchor::BottomRight,
    }
}

/// Workflow #392 DA-2b-A: a base region of the kernel's own (a stability region, a still-frames
/// region) in the scale frame of a frame under `map`: a positional box, moved whole with the zone
/// of its centre under a translation; itself under every other map the gate admits, whose scale
/// frame is the base. A region the map refuses is `display_map_unresolved` with its
/// `display_problem` at stage `display_region_map`.
pub(super) fn positional_region(
    map: &DisplayMap,
    region: Rect,
) -> Result<Rect, ContainedTaskError> {
    if map.kind() != DisplayMapKind::Translate {
        return Ok(region);
    }
    map.map_region(region, None, RegionClass::Positional)
        .map_err(refused)
}

/// Workflow #392 DA-2b-A: a still-frames region of the kernel's own, in base pixels, on `scene`:
/// itself on a scene of base pixels; on a translated frame's scene a positional box placed by the
/// scene's layout (the frame's map) whole with the zone of its centre. A region the map refuses is
/// `display_map_unresolved` with its `display_problem` at stage `display_region_map`. Workflow #522
/// S4e: a select's slot compared as a still-frames region moves whole with `anchor`, the one its
/// layout declares, and must lie wholly inside the scale frame; `None` as before.
pub(super) fn positional_scene_region(
    scene: &Scene,
    region: actingcommand_recognition::Rect,
    anchor: Option<DisplayAnchor>,
) -> Result<actingcommand_recognition::Rect, ContainedTaskError> {
    match scene.layout() {
        None => Ok(region),
        Some(layout) => layout
            .place(region, SceneRegionClass::Positional, anchor)
            .map_err(|refused| {
                ContainedTaskError::new(DisplayCode::MapUnresolved.code()).with_values(refused)
            }),
    }
}

/// Workflow #392 DA-2b-A: `evaluator` as it reads `scene` (`RecognitionEvaluator::on_scene`), whose
/// declared regions a recognition's evidence names: the evaluator itself for a scene of base
/// pixels, its copy placed by the scene's layout for a translated frame's scene.
pub(super) fn placed_evaluator<'e>(
    evaluator: &'e RecognitionEvaluator,
    scene: &Scene,
) -> Result<PlacedEvaluator<'e>, ContainedTaskError> {
    evaluator.on_scene(scene).map_err(|error| {
        ContainedTaskError::with_detail(
            SharedCode::ContainedTaskRecognitionFailed.code(),
            error.to_string(),
        )
    })
}

/// Workflow #392 DA-2b-S (`contracts/display-adapter.md` sections 4 and 8): a box of a scan's
/// geometry (its tracking area, its layout's readable band), `rect` in base pixels, in the scale
/// frame of a frame under `map`. Fix round 1 (the coordinator's ruling of 2026-12-03): the session
/// measures its viewports by both, so each is a positional box: under a translation it moves whole
/// with the zone of its centre and keeps its size (`DisplayMap::map_region`, as recognition places
/// a readable band); under every other map the gate admits, whose scale frame is the base, it is
/// itself. A box the map refuses is `display_map_unresolved` with its `display_problem` at stage
/// `display_region_map`. Workflow #522 S4e (the coordinator's rulings of 12-20 on anchored scans,
/// items 1 and 4): `anchor` is the one the scan's layout declares (`display_anchor`); with it the
/// box moves whole with that anchor instead and must lie wholly inside the scale frame, else
/// `display_map_unresolved` (`outside_frame`) at stage `display_region_map`, never cut. Without
/// one, as before.
pub(super) fn scan_geometry_rect(
    map: &DisplayMap,
    rect: CandidateRect,
    anchor: Option<DisplayAnchor>,
) -> Result<CandidateRect, ContainedTaskError> {
    if map.kind() != DisplayMapKind::Translate {
        return Ok(rect);
    }
    let placed = map
        .map_region(
            Rect::new(
                i64::from(rect.x),
                i64::from(rect.y),
                i64::from(rect.width),
                i64::from(rect.height),
            ),
            anchor.map(adapter_anchor),
            RegionClass::Positional,
        )
        .map_err(refused)?;
    let narrow = |value: i64| {
        i32::try_from(value).map_err(|_| {
            refused(DisplayMapUnresolved {
                problem: DisplayProblem::OutsideFrame,
                stage: DisplayLocation::RegionMap,
                frame: map.frame(),
                base: map.base(),
            })
        })
    };
    Ok(CandidateRect {
        x: narrow(placed.x)?,
        y: narrow(placed.y)?,
        width: narrow(placed.width)?,
        height: narrow(placed.height)?,
    })
}

/// Workflow #392 DA-2b-S fix round 2 (`contracts/display-adapter.md` section 8, "Scans"): the part
/// of the base a scan's drags are drawn in on a translated frame ([`scan_draw_part`]), in base
/// pixels: `start .. end` across and down, `(0, 0)` along an axis that has none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ScanDrawPart {
    pub(super) across: (i64, i64),
    pub(super) down: (i64, i64),
}

/// Workflow #392 DA-2b-S fix round 2 (the coordinator's ruling of 2026-12-03, which replaces fix
/// round 1's part of the tracking area; `contracts/display-adapter.md` section 8, "Scans"): the
/// part of the base a scan's drags are drawn in on a frame under `map`, a translation, for the
/// scan whose tracking area is `track` (in base pixels) and whose position tolerance is
/// `tolerance` (`track.position_tolerance_px`). The tracking area moves whole with the zone of its
/// centre ([`scan_geometry_rect`]) and the host moves a point of a drag with the zone of the centre
/// of the box it was drawn in. So along each axis the part is the run of the whole axis's pixels,
/// `0` to the base's length, whose one-pixel box the map moves by no more than `tolerance` more or
/// less than it moves the tracking area; it is not cut to the tracking area, whose drags a package
/// declares apart from it. On an axis with no room, or with a room no larger than the tolerance,
/// that is the whole axis; on one with more, the pixels of the zone of the area's centre and of
/// any zone the map moves within the tolerance of it. A box cut to the part has its centre there,
/// so the two ends of a drag drawn in it move alike within the tolerance and land on the list as
/// the map moves it. The map's own placement decides (`DisplayMap::map_region`), the one
/// implementation of the nine-grid. A box the map refuses is `display_map_unresolved` with its
/// `display_problem` at stage `display_region_map`.
pub(super) fn scan_draw_part(
    map: &DisplayMap,
    track: CandidateRect,
    tolerance: i64,
) -> Result<ScanDrawPart, ContainedTaskError> {
    let (x, y) = (i64::from(track.x), i64::from(track.y));
    let (width, height) = (i64::from(track.width), i64::from(track.height));
    let placed = |region: Rect| {
        map.map_region(region, None, RegionClass::Positional)
            .map_err(refused)
    };
    let whole = placed(Rect::new(x, y, width, height))?;
    let base = map.base();
    let across = moved_alike(i64::from(base.width()), (whole.x - x, tolerance), |at| {
        Ok(placed(Rect::new(at, y, 1, 1))?.x - at)
    })?;
    let down = moved_alike(i64::from(base.height()), (whole.y - y, tolerance), |at| {
        Ok(placed(Rect::new(x, at, 1, 1))?.y - at)
    })?;
    Ok(ScanDrawPart { across, down })
}

/// Along one axis of `length` base pixels, the first run of the coordinates `0 .. length` that
/// `moved` moves by no more than `tolerance` more or less than `shift`, as `first .. end`; `(0, 0)`
/// when none is. The zones lie in order and their shifts never fall (Workflow #522 S1: under a
/// negative room never rise), so those coordinates are one run.
fn moved_alike(
    length: i64,
    (shift, tolerance): (i64, i64),
    moved: impl Fn(i64) -> Result<i64, ContainedTaskError>,
) -> Result<(i64, i64), ContainedTaskError> {
    let mut run: Option<(i64, i64)> = None;
    for at in 0..length {
        if (moved(at)? - shift).abs() > tolerance {
            continue;
        }
        run = match run {
            None => Some((at, at + 1)),
            Some((first, end)) if end == at => Some((first, at + 1)),
            kept => kept,
        };
    }
    Ok(run.unwrap_or((0, 0)))
}

/// Workflow #392 DA-2b-S fix round 2 (the coordinator's ruling of 2026-12-03, which replaces fix
/// round 1's `between_zones`; `contracts/display-adapter.md` section 8, "Scans"): a scan on a frame
/// under `map` with a drag it can make one of whose boxes keeps nothing in the part of the base its
/// drags are drawn in ([`scan_draw_part`]), a box lying wholly in zones the map moves otherwise
/// than the tracking area: `display_map_unresolved` (`translation_unsupported`: such a scan is not
/// done under such a translation yet) at stage `display_input_map`, before the scan sends anything.
/// `detail` names the drag and its box.
pub(super) fn scan_draw_refused(map: &DisplayMap, detail: String) -> ContainedTaskError {
    ContainedTaskError::with_detail(DisplayCode::MapUnresolved.code(), detail).with_values(
        DisplayMapUnresolved {
            problem: DisplayProblem::TranslationUnsupported,
            stage: DisplayLocation::InputMap,
            frame: map.frame(),
            base: map.base(),
        }
        .outcome(),
    )
}

/// Workflow #522 S4e (`contracts/display-adapter.md` section 8, "Scans"; the coordinator's rulings
/// of 12-20 on anchored scans, items 2 and 4): a box of a drag a scan can make (`rect`, base
/// pixels) on a frame under `map`, whose layout declares `anchor` (`display_anchor`), the one every
/// drag of the scan follows. Under a translation the drag is drawn as declared, never cut, and the
/// host places each of its boxes strictly with the anchor (`DisplayMap::map_input_box`), so the box
/// must lie wholly inside the scale frame there, else `display_map_unresolved` (`outside_frame`)
/// at stage `display_input_map`, before the scan sends anything; `detail` names the drag and its
/// box. Without an anchor, and under every other map, nothing is checked. Fix round 1 (items 11
/// and 13): and so for the box of a page flip the scan declares, whose tap follows the anchor too.
pub(super) fn scan_box_fits(
    map: &DisplayMap,
    rect: ClickRect,
    anchor: Option<DisplayAnchor>,
    detail: impl FnOnce() -> String,
) -> Result<(), ContainedTaskError> {
    let Some(anchor) = translated_anchor(map, anchor) else {
        return Ok(());
    };
    map.map_input_box(
        Rect::new(
            i64::from(rect.x),
            i64::from(rect.y),
            i64::from(rect.width),
            i64::from(rect.height),
        ),
        Some(anchor),
    )
    .map_err(|refusal| {
        ContainedTaskError::with_detail(DisplayCode::MapUnresolved.code(), detail())
            .with_values(refusal.outcome())
    })?;
    Ok(())
}

/// Workflow #392 DA-2b-B (`contracts/display-adapter.md` section 10, "Found boxes"): a click box
/// recognition found on a frame under `map` (a target's match or located text, a candidate's click
/// placed from its anchor's match), in the base pixels an input is drawn in: under a translation
/// the one base box of its size the map moves onto it (`DisplayMap::base_input_box`), so the tap
/// drawn in it lands where the box was found; itself under every other map, whose scale frame is
/// the base. Fix round 1 (the coordinator's ruling): a box with no base box of its own size goes
/// back to the base box of its longest part, cut from one end, that has one, so the tap drawn in it
/// still lands inside the box as found; only a box wholly between two zones' stretches along an
/// axis is `display_map_unresolved` (`between_zones`) at stage `display_input_map`. A click that
/// follows a found box with an `offset` brings the found box plus the offset here (the offset is a
/// length, the same in the scale frame as in the base).
pub(super) fn base_click_box(
    map: &DisplayMap,
    found: ClickRect,
) -> Result<ClickRect, ContainedTaskError> {
    if map.kind() != DisplayMapKind::Translate {
        return Ok(found);
    }
    let base = map
        .base_input_box(Rect::new(
            i64::from(found.x),
            i64::from(found.y),
            i64::from(found.width),
            i64::from(found.height),
        ))
        .map_err(refused)?;
    let narrow = |value: i64| i32::try_from(value).map_err(|_| outside_frame(map));
    Ok(ClickRect {
        x: narrow(base.x)?,
        y: narrow(base.y)?,
        width: narrow(base.width)?,
        height: narrow(base.height)?,
    })
}

/// Workflow #392 DA-2b-B: the tap of a `target_center` click on `rect`, a base box, on a frame
/// under `map`: its centre `(x + width / 2, y + height / 2)`, as before, under every map but a
/// translation. Under a translation the box moves with the zone of its centre and a point drawn in
/// no box with its own, which may differ by half a pixel at a third line; the tap is the base point
/// the map places at the centre of the placed box (`DisplayMap::base_point`), so it lands at the
/// centre of the box as found. Fix round 1 (the coordinator's ruling): when no base point lands at
/// that centre, the base point of the placed box nearest it along each axis
/// (`DisplayMap::base_point_in`, the earlier at a tie), so it still lands inside the box;
/// `between_zones` only when no point of the placed box has one.
pub(super) fn base_centre_tap(
    map: &DisplayMap,
    rect: ClickRect,
) -> Result<(i32, i32), ContainedTaskError> {
    if map.kind() != DisplayMapKind::Translate {
        return Ok((rect.x + rect.width / 2, rect.y + rect.height / 2));
    }
    let placed = map
        .map_region(
            Rect::new(
                i64::from(rect.x),
                i64::from(rect.y),
                i64::from(rect.width),
                i64::from(rect.height),
            ),
            None,
            RegionClass::Positional,
        )
        .map_err(refused)?;
    let tap = map.base_point_in(placed).map_err(refused)?;
    let narrow = |value: i64| i32::try_from(value).map_err(|_| outside_frame(map));
    Ok((narrow(tap.x)?, narrow(tap.y)?))
}

/// Workflow #522 S4c (`contracts/display-adapter.md` section 10, "Found boxes"): [`base_click_box`]
/// for a box found of a recognition target that declares its anchor (`display_anchor`), or for the
/// target's own declared box placed with it. Under a translation the box goes back to the base box
/// of its size the anchor's zones move onto it (`DisplayMap::base_input_box_anchored`): one zone per
/// axis, so never `between_zones` and never cut. That base box must lie wholly inside the scale
/// frame where the anchor places it again (`DisplayMap::map_input_box` with the anchor, the host's
/// strict placement), else `display_map_unresolved` (`outside_frame`) at stage
/// `display_input_map`, before anything is drawn or recorded. Without an anchor, and under every
/// map but a translation, [`base_click_box`] byte for byte.
pub(super) fn base_click_box_anchored(
    map: &DisplayMap,
    found: ClickRect,
    anchor: Option<DisplayAnchor>,
) -> Result<ClickRect, ContainedTaskError> {
    let Some(anchor) = translated_anchor(map, anchor) else {
        return base_click_box(map, found);
    };
    let base = map
        .base_input_box_anchored(
            Rect::new(
                i64::from(found.x),
                i64::from(found.y),
                i64::from(found.width),
                i64::from(found.height),
            ),
            Some(anchor),
        )
        .map_err(refused)?;
    map.map_input_box(base, Some(anchor)).map_err(refused)?;
    let narrow = |value: i64| i32::try_from(value).map_err(|_| outside_frame(map));
    Ok(ClickRect {
        x: narrow(base.x)?,
        y: narrow(base.y)?,
        width: narrow(base.width)?,
        height: narrow(base.height)?,
    })
}

/// Workflow #522 S4d (`contracts/display-adapter.md` section 10, "An operation's own anchor"): a box
/// of a click's own (`rect`, a long press's box, a drag's end, a vertical-brake drag's press or
/// corner, a point as the one-pixel box there), a base box, on a frame under `map`, its click
/// declaring `anchor` (`display_anchor`). Under a translation it must lie wholly inside the scale
/// frame where the anchor places it (`DisplayMap::map_input_box` with the anchor, the host's strict
/// placement), else `display_map_unresolved` (`outside_frame`) at stage `display_input_map`, before
/// anything is drawn or recorded. Without an anchor, and under every other map, nothing is checked.
pub(super) fn own_box_fits(
    map: &DisplayMap,
    rect: ClickRect,
    anchor: Option<DisplayAnchor>,
) -> Result<(), ContainedTaskError> {
    let Some(anchor) = translated_anchor(map, anchor) else {
        return Ok(());
    };
    map.map_input_box(
        Rect::new(
            i64::from(rect.x),
            i64::from(rect.y),
            i64::from(rect.width),
            i64::from(rect.height),
        ),
        Some(anchor),
    )
    .map_err(refused)?;
    Ok(())
}

/// Workflow #522 S4c: the display adapter's anchor of `anchor` when `map` is a translation, the one
/// map an anchor moves anything on; `None` under every other map and without one, so that there the
/// input and its record are as before, byte for byte.
pub(super) fn translated_anchor(map: &DisplayMap, anchor: Option<DisplayAnchor>) -> Option<Anchor> {
    anchor
        .filter(|_| map.kind() == DisplayMapKind::Translate)
        .map(Anchor::from)
}

/// `display_map_unresolved` (`outside_frame`) at stage `display_input_map` for a coordinate of
/// `map`'s frame that no input coordinate holds.
fn outside_frame(map: &DisplayMap) -> ContainedTaskError {
    refused(DisplayMapUnresolved {
        problem: DisplayProblem::OutsideFrame,
        stage: DisplayLocation::InputMap,
        frame: map.frame(),
        base: map.base(),
    })
}

/// Workflow #392 DA-5ab: a Lab frame on its package's base (see [`lab_scene_on_base`]): the
/// frame's map M, a pure scale, and the scene of its scale frame.
#[derive(Debug, Clone)]
pub struct LabBaseScene {
    pub map: DisplayMap,
    pub scene: Scene,
}

/// Workflow #392 DA-5ab (`contracts/display-adapter.md` section 11): a frame a Lab operation took,
/// as the Lab reads it back from its picture, brought to its package's base `base` (width,
/// height) by the frame gate itself, the map and the one resample a run's frame takes
/// ([`Resolution::validate_frame`]'s). Such a frame carries no producer geometry and the Lab reads
/// no game declaration, as its declared operations map: only the identity and a pure scale map.
/// `None` for a frame of the base's size, the plain identity, which recognition sees as it is;
/// otherwise the frame's map and its scale frame's scene. A frame the map refuses is refused as a
/// run's frame is: `display_map_unresolved` with its `display_problem` at `display_map_build` and
/// the frame's and the base's sizes (a smaller frame `scale_below_base`, another ratio
/// `layout_undeclared`, a frame of the other orientation `orientation_mismatch`).
pub fn lab_scene_on_base(
    base: (u32, u32),
    scene: &Scene,
) -> Result<Option<LabBaseScene>, ContainedTaskError> {
    if (scene.width(), scene.height()) == base {
        return Ok(None);
    }
    let scale = Resolution {
        width: base.0,
        height: base.1,
    }
    .validate_pixels(
        FramePixels {
            width: scene.width(),
            height: scene.height(),
            pixel_format: PixelFormat::Rgb8,
            pixels: scene.rgb8_pixels(),
        },
        &read_back_geometry(),
        None,
        None,
    )?;
    let reduced = scale.scene()?;
    Ok(Some(LabBaseScene {
        map: scale.map,
        scene: reduced,
    }))
}

/// Workflow #392 DA-5ab: the map M of a Lab frame of `frame` size (width, height) for its
/// package's base `base`, as [`lab_scene_on_base`] builds it, or the same refusal: the map a Lab
/// operation's input on that frame leaves under.
pub fn lab_display_map(
    base: (u32, u32),
    frame: (u32, u32),
) -> Result<DisplayMap, ContainedTaskError> {
    Resolution {
        width: base.0,
        height: base.1,
    }
    .frame_map(frame.0, frame.1, &read_back_geometry(), None, None)
}

/// Workflow #392 DA-2b-C1 (`contracts/display-adapter.md` section 11): [`lab_scene_on_base`]
/// under `layout`, the display layout rule a run of the instance whose frame it is maps under (the
/// game's declaration, else the instance's rule), for the Lab's requests the Runtime serves. Without
/// a rule it is [`lab_scene_on_base`] itself, byte for byte. With one the frame takes the frame
/// gate's own code for a run's frame, its map built with the rule and its one resample, a frame of
/// the base's size included: the frame's map and the scene of its scale frame, which under a
/// translation carries the map, so that recognition places every region it reads as a run's does.
/// The frame still carries no producer geometry. Fix round 1 (review item 2): a rule that measures
/// on the safe area reads `safe_insets`, the insets the Runtime gives the instance's frames from the
/// source a run's frames take theirs from (an emulator that declares no device model: 0); without
/// them (a handset that declares none, an instance that declares a model, whose forms a frame with
/// no rotation matches none) it is refused as the gate refuses it, `display_map_unresolved`
/// (`safe_area_unavailable`) at `display_map_build`; every other refusal is a run's.
pub fn lab_scene_under(
    base: (u32, u32),
    scene: &Scene,
    layout: Option<&StandardPackDisplayLayout>,
    safe_insets: Option<CaptureInsets>,
) -> Result<Option<LabBaseScene>, ContainedTaskError> {
    let Some(layout) = layout else {
        return lab_scene_on_base(base, scene);
    };
    let scale = Resolution {
        width: base.0,
        height: base.1,
    }
    .validate_pixels(
        FramePixels {
            width: scene.width(),
            height: scene.height(),
            pixel_format: PixelFormat::Rgb8,
            pixels: scene.rgb8_pixels(),
        },
        &read_back_geometry(),
        Some(layout),
        safe_insets,
    )?;
    let reduced = scale.scene()?;
    Ok(Some(LabBaseScene {
        map: scale.map,
        scene: reduced,
    }))
}

/// Workflow #392 DA-2b-C1: [`lab_display_map`] under `layout` with `safe_insets`, as
/// [`lab_scene_under`] builds the map, or the same refusal: the map a Lab operation's input on that
/// frame leaves under, from the same rule its frame was read under. Without a rule it is
/// [`lab_display_map`] itself.
pub fn lab_display_map_under(
    base: (u32, u32),
    frame: (u32, u32),
    layout: Option<&StandardPackDisplayLayout>,
    safe_insets: Option<CaptureInsets>,
) -> Result<DisplayMap, ContainedTaskError> {
    if layout.is_none() {
        return lab_display_map(base, frame);
    }
    Resolution {
        width: base.0,
        height: base.1,
    }
    .frame_map(frame.0, frame.1, &read_back_geometry(), layout, safe_insets)
}

/// Workflow #392 DA-2b-C1 (`contracts/display-adapter.md` sections 10 and 11): a box a Lab
/// operation's element names on the scale frame of a frame under `map` (an element of a projection
/// of a translated frame), brought back to the base as a run brings back the box a click follows:
/// the base box the map places there ([`base_click_box`]; a box no part of which has one is
/// `display_map_unresolved` (`between_zones`) at `display_input_map`) and the tap at the centre of
/// the box that base box is placed at ([`base_centre_tap`]). Under every other map the box itself
/// and its centre.
pub fn lab_found_box_on_base(
    map: &DisplayMap,
    found: Rect,
) -> Result<(Rect, (i32, i32)), ContainedTaskError> {
    lab_found_box_on_base_anchored(map, found, None)
}

/// Workflow #522 S4c (`contracts/display-adapter.md` sections 10 and 11): [`lab_found_box_on_base`]
/// for an element of a recognition target that declares its anchor (`display_anchor`): under a
/// translation the box goes back in the anchor's zones alone, as a run brings it back
/// ([`base_click_box_anchored`]: never `between_zones`, `outside_frame` at `display_input_map`
/// unless the base box lies wholly inside the scale frame where the anchor places it), and the tap
/// is the base box's centre, which the anchor's zones place at the centre of the box as found.
/// Without an anchor, and under every map but a translation, [`lab_found_box_on_base`] as before.
pub fn lab_found_box_on_base_anchored(
    map: &DisplayMap,
    found: Rect,
    anchor: Option<DisplayAnchor>,
) -> Result<(Rect, (i32, i32)), ContainedTaskError> {
    let narrow = |value: i64| i32::try_from(value).map_err(|_| outside_frame(map));
    let base = base_click_box_anchored(
        map,
        ClickRect {
            x: narrow(found.x)?,
            y: narrow(found.y)?,
            width: narrow(found.width)?,
            height: narrow(found.height)?,
        },
        anchor,
    )?;
    let tap = if translated_anchor(map, anchor).is_some() {
        (base.x + base.width / 2, base.y + base.height / 2)
    } else {
        base_centre_tap(map, base)?
    };
    Ok((
        Rect::new(
            i64::from(base.x),
            i64::from(base.y),
            i64::from(base.width),
            i64::from(base.height),
        ),
        tap,
    ))
}

/// What a frame read back from its picture says of its display: nothing, so it shows itself
/// (`DisplayObservation::of_frame`).
fn read_back_geometry() -> CaptureGeometryObservation {
    CaptureGeometryObservation::Unknown(CaptureGeometryUnknownReason::ProducerObservationAbsent)
}

impl ScaleFrame<'_> {
    /// The frame's map M.
    pub(super) fn map(&self) -> &DisplayMap {
        &self.map
    }

    /// The scene recognition runs on: the scale frame's. Workflow #392 DA-2b-A: under a
    /// translation it carries the frame's map, which places every base region recognition reads
    /// on it. Workflow #392 RM-1 (`contracts/display-adapter.md` section 8): a scale frame the
    /// gate resampled (a pure scale, F-3b and a translation) is marked with the delivered frame's
    /// size (`Scene::with_resampled_from`), its pixels unchanged; the identity's is not. Every
    /// entry of a run, the read-only observation and the Lab's frames take their scenes here.
    pub(super) fn scene(&self) -> Result<Scene, ContainedTaskError> {
        let scene = match &self.resampled {
            None => scene_from_pixels(
                self.frame.width,
                self.frame.height,
                self.frame.pixels,
                self.frame.pixel_format,
            )?,
            Some(pixels) => {
                let extent = self.map.scale_frame_extent();
                scene_from_pixels(
                    extent.width(),
                    extent.height(),
                    pixels,
                    self.frame.pixel_format,
                )?
                .with_resampled_from((self.frame.width, self.frame.height))
            }
        };
        Ok(if self.map.kind() == DisplayMapKind::Translate {
            scene.with_layout(Arc::new(TranslatedScene(self.map)))
        } else {
            scene
        })
    }

    /// The scale frame's pixels: the frame's own buffer under the identity.
    pub(super) fn pixels(&self) -> FramePixels<'_> {
        match &self.resampled {
            None => self.frame,
            Some(pixels) => {
                let extent = self.map.scale_frame_extent();
                FramePixels {
                    width: extent.width(),
                    height: extent.height(),
                    pixel_format: self.frame.pixel_format,
                    pixels: pixels.as_slice(),
                }
            }
        }
    }

    /// `targets`, recognised on the scale frame, with their regions in device-frame pixels: each
    /// the device box that covers it (outward). Under the plain identity they are unchanged.
    pub(super) fn device_targets(
        &self,
        targets: Vec<RecognizedTarget>,
    ) -> Result<Vec<RecognizedTarget>, ContainedTaskError> {
        if self.map.is_plain_identity() {
            return Ok(targets);
        }
        targets
            .into_iter()
            .map(|mut target| {
                if let Some(region) = target.region {
                    let device = self.map.device_evidence_box(Rect::new(
                        i64::from(region.x),
                        i64::from(region.y),
                        i64::from(region.width),
                        i64::from(region.height),
                    ));
                    target.region = Some(projection_rect(device).ok_or_else(|| {
                        ContainedTaskError::with_detail(
                            ExecutionKernelCode::ContainedTaskRecognitionTargetRegionInvalid.code(),
                            target.target_id.clone(),
                        )
                    })?);
                }
                Ok(target)
            })
            .collect()
    }
}

/// A device box as a projection rectangle, when it fits one.
fn projection_rect(rect: Rect) -> Option<actingcommand_contract::page_projection::Rect> {
    Some(actingcommand_contract::page_projection::Rect {
        x: u32::try_from(rect.x).ok()?,
        y: u32::try_from(rect.y).ok()?,
        width: u32::try_from(rect.width).ok()?,
        height: u32::try_from(rect.height).ok()?,
    })
}

fn frame_invalid() -> ContainedTaskError {
    ContainedTaskError::new(ExecutionKernelCode::ContainedTaskFrameInvalid.code())
}

/// `display_map_unresolved` with its `display_problem`, `stage` and the frame's and the base's
/// sizes.
fn refused(unresolved: DisplayMapUnresolved) -> ContainedTaskError {
    ContainedTaskError::new(DisplayCode::MapUnresolved.code()).with_values(unresolved.outcome())
}

/// The kernel's code of a map the adapter refused. The adapter's three refusals that the host
/// reports under its own codes reach the kernel only from a runtime that did not report them
/// first: a safe area without insets and an unknown rotation of a disagreeing frame are
/// `display_map_unresolved` (`safe_area_unavailable`, `orientation_mismatch`), and a frame that
/// does not show its display is `contained_task_frame_invalid`.
fn refusal(
    error: DisplayMapError,
    frame: CaptureExtent,
    base: CaptureExtent,
) -> ContainedTaskError {
    let problem = match error {
        DisplayMapError::Unresolved(unresolved) => return refused(unresolved),
        DisplayMapError::SafeAreaUnavailable => DisplayProblem::SafeAreaUnavailable,
        DisplayMapError::RotationUnknown => DisplayProblem::OrientationMismatch,
        DisplayMapError::FrameDisplayMismatch => return frame_invalid(),
    };
    refused(DisplayMapUnresolved {
        problem,
        stage: DisplayLocation::MapBuild,
        frame,
        base,
    })
}

/// The identity map of a `width` x `height` package on a frame of its size, for observations
/// a test builds by hand.
#[cfg(test)]
pub(super) fn identity_for_test(width: u32, height: u32) -> DisplayMap {
    let extent = CaptureExtent::new(width, height).expect("a test frame's extent");
    DisplayMap::build(
        extent,
        DisplayObservation {
            frame: extent,
            display: extent,
            rotation: None,
            crop: None,
            insets: None,
        },
        None,
    )
    .expect("the identity")
}

#[cfg(test)]
mod tests {
    //! Workflow #392 DA-2a, row DA2-B of model 392 v1.2 §13: the time a 1080x2340 frame takes to
    //! resample to its 720x1560 scale frame, measured and printed only: no gate, no bound.

    use super::*;
    use actingcommand_device::CaptureBackendName;
    use std::time::Instant;

    #[test]
    fn da2_b_resampling_a_1080x2340_frame_to_720x1560_is_measured() {
        let (width, height) = (1080_u32, 2340_u32);
        let pixels = (0..width * height)
            .flat_map(|index| {
                let value = (index % 251) as u8;
                [value, value.wrapping_mul(3), value.wrapping_add(7), 255]
            })
            .collect::<Vec<_>>();
        let frame = Frame::from_pixels(
            width,
            height,
            pixels,
            PixelFormat::Rgba8,
            CaptureBackendName::FixtureSimulation,
        )
        .expect("a 1080x2340 frame");
        let package = Resolution {
            width: 720,
            height: 1560,
        };
        let started = Instant::now();
        let scale = package
            .validate_frame(&frame, None)
            .expect("a pure scale of the package");
        let elapsed = started.elapsed();
        let pixels = scale.pixels();
        assert_eq!((pixels.width, pixels.height), (720, 1560));
        assert_eq!(pixels.pixels.len(), 720 * 1560 * 4);
        eprintln!("DA2-B: 1080x2340 RGBA to 720x1560 in {elapsed:?}");
    }
}
