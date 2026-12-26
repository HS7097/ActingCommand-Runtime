// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #522 C (the coordinator's rulings of 12-20 on the layout boxes row;
//! `contracts/display-adapter.md` section 14, "The boxes of a page"): `layout boxes`, an offline
//! Lab operation (MCP `ac_layout_boxes`) beside the layout probe. Given a saved frame, or only its
//! size, a package, one of its pages or every page, and the display rule the layout probe takes, it
//! says of every box of the chosen pages where a run places it on that display, and whether it fits.
//! It describes: it writes no declaration, decides nothing and recognises nothing.
//!
//! - **What it reads.** The package as the offline `recognize` reads it
//!   ([`crate::ReadonlyRecognitionInput`]: the externally verified bundle with its recognition pack,
//!   its page set and its operation document) and, when one is given, the saved frame, of which it
//!   takes only its size and, for the picture, its pixels. No capture, no device input, no run, no
//!   Runtime, no recognition; nothing is written but the picture `out` names.
//! - **The map.** The map a run's frame of that size takes under the rule given, or without one,
//!   the kernel's frame gate for a Lab frame builds (`lab_display_map_under`: the identity, a pure
//!   scale, a display within a pixel of the base's shape, or under a rule a translation); a size it
//!   refuses is refused `lab_scene_size_unsupported` with its word, as the offline readers refuse it.
//! - **The boxes of a page** ([`declared_boxes`]). Each recognition target the page names (its
//!   `required`, its `any_of` groups, its `optional`, its `forbidden`), the targets its candidate
//!   layouts search and read (a layout's `anchor`, its slots' targets) and the targets those name
//!   (a check's members, a value test's operands), each once: a template's search region and its
//!   rectangular colour check, a colour probe, a colour digest, an OCR target's region (a text area,
//!   or a region its text is located in), an NN target's region, and the `click` of a colour, OCR,
//!   NN or click-only target. Each candidate layout of the page: its slots' rectangles and clicks,
//!   its readable band and its shared read's region. Each operation of the operation document whose
//!   `from` is the page: its click's own boxes and points (a box, a point, a long press, a drag's two
//!   ends, a vertical-brake drag's press and corner, a path drag's box); and each select step or
//!   list reading over a layout of the page: its scan's tracking area. A region relative to a match
//!   or between two templates, `full_frame`, a click that follows a found box and a template's own
//!   `click` are placed by no map, and are not listed.
//! - **Where a box lands** ([`Declared::place`]). By the display adapter's own placement, the one a
//!   run takes: `DisplayMap::place_region` answers where the box lands before the frame cuts it and
//!   by which placement; `DisplayMap::map_region` (a region recognition reads, as its class) and
//!   `DisplayMap::map_input_box` (an input box) say whether a run reads or presses it, cut or not;
//!   `DisplayMap::map_point` whether a point drawn in no box lands in the frame. The anchor a run
//!   gives a box is the one its package declares, and only on a translation (the kernel's
//!   `translated_anchor`). Workflow #522 C, the layout's anchor (0.12.184; the coordinator's
//!   rulings of 12-20 on the layout boxes row): a candidate layout's boxes and the tracking area of
//!   a scan over a layout take the anchor that layout declares (`display_anchor`, Workflow #522
//!   S4e), each as a run takes it: the slots' rectangles and the readable band as the recognition
//!   pack's scene placement places them (positional), the shared read with the anchor as a
//!   positional box too, placed strictly (without it a search hint, as before), a slot's click as
//!   an input box (the kernel's `own_box_fits`) and the tracking area as
//!   the scan places it (positional, the kernel's `scan_geometry_rect`); a layout without the
//!   member is placed as before, byte for byte. `inside`: placed whole in the scale frame;
//!   `clipped`: placed, the frame cutting it; `outside`: a run reads or presses nothing of it there
//!   (nothing of it in the frame, or a positional box with an anchor not wholly in it). The device
//!   rectangle is the box's device box as a run's evidence names it (outward) for a region, its
//!   device box as the host bounds a press in it (inward) for an input box, and the device pixel of
//!   a point. Each status judges just that box. In a run, a misplaced anchored slot rectangle,
//!   band or shared read prevents projection of its whole layout. A misplaced anchored slot click
//!   prevents the tap; a misplaced anchored tracking area prevents the scan (sections 8 and 10).
//! - **Its anchor.** On a translation `declared` with its word, `layout` with the word of the
//!   candidate layout whose anchor it takes (a box of that layout, or the tracking area of a scan
//!   over it, neither of which declares one of its own), or `derived` with the rule the map placed
//!   it by: `centre_zone` (a positional box or an input box moved whole with the zones of its
//!   centre, the anchor of those zones its word), `own_zone` (a point by its own zones, their
//!   anchor), `corner_zones` (a search hint by its corners' zones) or `every_zone` (a search hint
//!   under a rule by `factor`, grown by the room). Under every other map no anchor moves anything:
//!   `inactive`, with the word its package declares for it or for its layout, if any.
//! - **The picture** ([`draw`]). With `out`, the frame (or, given only its size, a black frame of
//!   that size) with every placed box's device rectangle drawn on a copy by the recording review's
//!   own drawing (`recording::preview::render`): a box with a declared anchor (its own, or its
//!   layout's) in one colour, every other in another, a box that does not fit in a third, last;
//!   written to a temporary file beside `out` and renamed over it, and nowhere else.

use crate::display_base::{OfflineDisplayRule, scene_png, scene_refused, scene_refused_under};
use crate::layout_probe::{ProbeFactor, ProbeRect, ProbeSize, chosen_pages};
use crate::readonly::{load_evaluator, load_page_detector, recognition_scene};
use crate::recording::model::RecordRect;
use crate::recording::preview::{Colour, Overlay, render};
use crate::{Lab, LabPorts, ReadonlyRecognitionInput, package_base};
use actingcommand_contract::{
    DISPLAY_ANCHOR_MEMBER, DisplayAnchor, DisplayMapKind, LabError, LabResult,
};
use actingcommand_display_adapter::{
    Anchor, DisplayMap, PlacedBy, Point, Rect, RegionClass, RegionPlacement, Zone,
};
use actingcommand_execution_kernel::{ExecutionKernelLocation, lab_display_map_under};
use actingcommand_page_detector::PageDefinition;
use actingcommand_recognition::Scene;
use actingcommand_recognition_pack::{
    CandidateLayout, PackRect, PackRegion, RecognitionPack, RecognitionTarget, ValueTestRight,
};
use serde::Serialize;
use serde_json::Value;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Workflow #522 C: the least and the most pixels a side of a frame given by its size alone may
/// have (`--frame-width-px`, `--frame-height-px`): its picture is drawn on a black frame of that
/// size, three bytes a pixel.
pub const LAYOUT_BOXES_FRAME_SIDE_RANGE_PX: (u32, u32) = (1, 8192);

/// The colour of a box whose package declares the anchor a run places it with (for the box, or for
/// its candidate layout).
const DECLARED_COLOUR: Colour = [0, 255, 0];
/// The colour of every other box that fits, cut or not.
const DERIVED_COLOUR: Colour = [0, 160, 255];
/// The colour of a box a run reads or presses nothing of on this display.
const OUTSIDE_COLOUR: Colour = [255, 0, 0];
/// The grey of every pixel of the picture drawn on a frame given by its size alone.
const BLANK: u8 = 0;
/// The operation document's member of a select step.
const SELECT_MEMBER: &str = "select";
/// The click kinds whose own box is the click's `x`, `y`, `width` and `height`.
const BOX_CLICKS: [&str; 2] = ["rect", "specific_rect"];
/// The click kind of a point drawn in no box.
const POINT_CLICK: &str = "point";
/// The click kinds of a long press: a box with `width` and `height`, else a point.
const LONG_PRESS_CLICKS: [&str; 2] = ["long_press", "long_tap"];
/// The click kind of a drag, its ends `from` and `to` (`from_rect`, `to_rect` once compiled).
const DRAG_CLICK: &str = "drag";
/// The click kind of a drag with a vertical brake, its press `from` and its corner `corner`
/// (`from_rect`, `corner_rect` once compiled).
const BRAKE_CLICK: &str = "single_touch_drag_with_vertical_brake_v1";
/// The click kind of a path drag, its box `box` (`box_rect` once compiled), which takes no anchor.
const PATH_CLICK: &str = "single_touch_path_drag_v1";

/// What `layout boxes` reads: the input the offline `recognize` reads (its scene a saved frame,
/// given as `scene` or `scene_path`, or none and then `frame_size`; no capture and no earlier
/// frames), one page of the package or every page, the display rule and the picture's file.
pub struct LayoutBoxesRequest {
    pub input: ReadonlyRecognitionInput,
    /// The frame's size (width, height) when no frame is given; `None` with a frame.
    pub frame_size: Option<(u32, u32)>,
    /// One page of the package by its id; `None`: every page.
    pub page: Option<String>,
    /// The display rule a run of the frame's instance takes, as the layout probe takes it; `None`:
    /// none, the map a run without a rule takes.
    pub rule: Option<OfflineDisplayRule>,
    /// The file the picture is written to; `None`: nothing is written.
    pub out: Option<PathBuf>,
}

/// The map the boxes were placed by: its kind, its factors across and down, the scale frame's size,
/// the anchor area in the scale space and its rooms, the anchor area's length less the base's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct BoxesMap {
    pub kind: DisplayMapKind,
    pub factor: ProbeFactor,
    pub factor_down: ProbeFactor,
    pub scale_frame: ProbeSize,
    pub anchor_area: ProbeRect,
    pub room: i64,
    pub room_down: i64,
}

/// What declares a box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OwnerKind {
    /// A recognition target of the recognition pack.
    Target,
    /// An operation of the operation document.
    Operation,
    /// A candidate layout of the recognition pack.
    Layout,
}

/// What declares a box, and its id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BoxOwner {
    pub kind: OwnerKind,
    pub id: String,
}

/// Which box of its owner a box is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BoxKind {
    /// A template's search region.
    SearchRegion,
    /// A template's colour check given as a rectangle.
    ColorCheck,
    /// A colour probe's region.
    ColorProbe,
    /// A colour digest's region.
    ColorDigest,
    /// A colour share's region.
    ColorShare,
    /// A plain OCR text area.
    TextArea,
    /// The region an OCR target locates its text in.
    TextSearch,
    /// An NN target's region.
    NnRegion,
    /// A target's `click`, an operation's box click.
    Click,
    /// An operation's point click, drawn in no box.
    Point,
    /// An operation's long press, its box or (without one) its point.
    LongPress,
    /// A drag's press box.
    DragFrom,
    /// A drag's end box.
    DragTo,
    /// A vertical-brake drag's press box.
    BrakeFrom,
    /// A vertical-brake drag's corner box.
    BrakeCorner,
    /// A path drag's box.
    PathBox,
    /// A fixed slot's rectangle.
    Slot,
    /// A fixed slot's click.
    SlotClick,
    /// A candidate layout's readable band.
    Band,
    /// A candidate layout's shared read's region.
    SharedRead,
    /// A scan's tracking area.
    Track,
}

/// How a box's anchor was taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AnchorBy {
    /// The package declares it, and the map moves the box with it.
    Declared,
    /// The box or its scan takes the candidate layout's declared anchor.
    Layout,
    /// The package declares none: the map places the box by a rule of its own.
    Derived,
    /// The map is no translation: every zone places a coordinate alike, so no anchor moves
    /// anything.
    Inactive,
}

/// The rule the map placed a box by that has no declared anchor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DerivedRule {
    /// Moved whole with the zones of its centre.
    CentreZone,
    /// A point by its own zones.
    OwnZone,
    /// Each corner by its own zone, the envelope.
    CornerZones,
    /// The envelope of every zone's landing: grown by the room.
    EveryZone,
}

/// A box's anchor: how it was taken, its word (declared, for the box or for its layout; derived
/// from one pair of zones; or, inactive, the word its package declares) and, derived, the rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct BoxAnchor {
    pub by: AnchorBy,
    pub word: Option<DisplayAnchor>,
    pub rule: Option<DerivedRule>,
}

/// Whether a box fits the scale frame as a run places it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BoxStatus {
    /// Placed whole inside the scale frame.
    Inside,
    /// Placed, the frame cutting it: a run reads or presses the part inside.
    Clipped,
    /// A run reads or presses nothing of it on this display.
    Outside,
}

/// One box of a page: its page, its owner, which box it is (`kind`, `member`, the owner's member
/// it is, as a JSON pointer below the owner), its rectangle in the base, its anchor, where it lands
/// in the scale frame before the frame cuts it and its device rectangle (both `None` only for a box
/// the map places nowhere, one of no width or height), and whether it fits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LayoutBox {
    pub page: String,
    pub owner: BoxOwner,
    pub kind: BoxKind,
    pub member: String,
    pub base: ProbeRect,
    pub anchor: BoxAnchor,
    pub scale_frame: Option<ProbeRect>,
    pub device: Option<ProbeRect>,
    pub status: BoxStatus,
}

/// How many boxes of the answer have each status.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct BoxCounts {
    pub inside: u32,
    pub clipped: u32,
    pub outside: u32,
}

impl BoxCounts {
    fn of(boxes: &[LayoutBox]) -> Self {
        let mut counts = Self::default();
        for one in boxes {
            let count = match one.status {
                BoxStatus::Inside => &mut counts.inside,
                BoxStatus::Clipped => &mut counts.clipped,
                BoxStatus::Outside => &mut counts.outside,
            };
            *count += 1;
        }
        counts
    }
}

/// The answer of `layout boxes`: sizes, the rule and the map, and every box's ids, rectangles,
/// anchor and status; no pixel, no text read from the frame and no recognition result.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LayoutBoxesResponse {
    /// The frame's size, the saved frame's or the one given.
    pub frame: ProbeSize,
    pub base: ProbeSize,
    /// The rule given; absent without one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule: Option<OfflineDisplayRule>,
    pub map: BoxesMap,
    /// The boxes of the chosen pages, page by page in the package's order.
    pub boxes: Vec<LayoutBox>,
    pub counts: BoxCounts,
    /// The picture's file, as given; absent without one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub out: Option<String>,
}

impl<P: LabPorts> Lab<P> {
    /// Workflow #522 C: the boxes of a package's pages on a display (see the module header).
    pub fn layout_boxes(&mut self, request: LayoutBoxesRequest) -> LabResult<LayoutBoxesResponse> {
        let LayoutBoxesRequest {
            mut input,
            frame_size,
            page,
            rule,
            out,
        } = request;
        let framed = input.scene.is_some() || input.scene_path.is_some();
        if framed == frame_size.is_some() {
            return Err(LabError::usage(
                "the layout boxes read one saved frame (--scene <png>) or one frame's size \
                 (--frame-width-px and --frame-height-px), not both and not neither",
            ));
        }
        if !input.sample_scenes.is_empty() {
            return Err(LabError::usage(
                "the layout boxes read one saved frame; they take no earlier frames",
            ));
        }
        let (evaluator, _) = load_evaluator(self, &mut input)?;
        let detector = load_page_detector(
            &input,
            "the layout boxes read a package's pages: its package holds no page set",
        )?;
        let base = package_base(&evaluator).ok_or_else(|| {
            LabError::package_invalid(
                "the package declares no coordinate_space, the base the layout boxes are placed \
                 from",
            )
        })?;
        let pages = chosen_pages(&detector, page.as_deref())?;
        let scene = if framed {
            Some(recognition_scene(self, &mut input)?)
        } else {
            None
        };
        let given = match (&scene, frame_size) {
            (Some(scene), _) => (scene.width(), scene.height()),
            (None, Some(size)) => size,
            (None, None) => {
                return Err(LabError::device(
                    "the layout boxes have neither a frame nor a frame's size",
                ));
            }
        };
        let map = frame_map(base, given, rule.as_ref())?;
        let declared = declared_boxes(
            evaluator.pack(),
            input.resources.loaded_bundle().operation(),
            &pages,
        )?;
        let boxes = declared
            .into_iter()
            .map(|one| one.place(&map))
            .collect::<Vec<_>>();
        if let Some(out) = &out {
            draw(scene.as_ref(), given, &boxes, out)?;
        }
        Ok(LayoutBoxesResponse {
            frame: ProbeSize {
                width: given.0,
                height: given.1,
            },
            base: ProbeSize {
                width: base.0,
                height: base.1,
            },
            rule,
            map: describe(&map),
            counts: BoxCounts::of(&boxes),
            boxes,
            out: out.map(|out| out.display().to_string()),
        })
    }
}

/// The map of a frame of `given` size (width, height) for the base `base` under `rule`: the kernel's
/// frame gate's for a Lab frame (`lab_display_map_under`), with the rule's declaration and its
/// insets, or without a rule the map a frame without one takes. A size the gate refuses is
/// `lab_scene_size_unsupported` with the gate's word.
fn frame_map(
    base: (u32, u32),
    given: (u32, u32),
    rule: Option<&OfflineDisplayRule>,
) -> LabResult<DisplayMap> {
    let layout = rule.map(OfflineDisplayRule::layout);
    let insets = rule.and_then(OfflineDisplayRule::safe_insets);
    lab_display_map_under(base, given, layout.as_ref(), insets).map_err(|refusal| match rule {
        Some(rule) => scene_refused_under(&refusal, given, base, rule),
        None => scene_refused(&refusal, given, base),
    })
}

/// What the answer says of `map`.
fn describe(map: &DisplayMap) -> BoxesMap {
    let (scale, down) = (map.scale(), map.height_scale());
    let (frame, area, base) = (map.scale_frame_extent(), map.anchor_area(), map.base());
    BoxesMap {
        kind: map.kind(),
        factor: ProbeFactor {
            num: scale.num(),
            den: scale.den(),
        },
        factor_down: ProbeFactor {
            num: down.num(),
            den: down.den(),
        },
        scale_frame: ProbeSize {
            width: frame.width(),
            height: frame.height(),
        },
        anchor_area: probe_rect(area),
        room: area.width - i64::from(base.width()),
        room_down: area.height - i64::from(base.height()),
    }
}

/// How a run places a box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shape {
    /// A region recognition reads, of its class.
    Region(RegionClass),
    /// An input box, which a press is drawn in.
    Input,
    /// A point a press is drawn at in no box, as the one-pixel box there.
    Point,
}

/// One box as its package declares it: its page, its owner, which box it is, its rectangle in the
/// base, how a run places it and the anchor its package declares for it (Workflow #522 C, the
/// layout's anchor: for a box of a candidate layout and a scan's tracking area, the one the layout
/// declares).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Declared {
    pub(crate) page: String,
    pub(crate) owner: BoxOwner,
    pub(crate) kind: BoxKind,
    pub(crate) member: String,
    pub(crate) base: Rect,
    pub(crate) shape: Shape,
    pub(crate) anchor: Option<DisplayAnchor>,
}

impl Declared {
    /// The box as `map` places it (see the module header): the adapter's placement
    /// (`place_region`) for where it lands and by what, and the run's own function for whether it
    /// fits: `map_region` for a region, `map_input_box` for an input box, `map_point` for a point
    /// drawn in no box. The anchor a run gives it is the declared one (its own, or its layout's),
    /// on a translation alone.
    pub(crate) fn place(self, map: &DisplayMap) -> LayoutBox {
        let translated = map.kind() == DisplayMapKind::Translate;
        let given = self.anchor.filter(|_| translated).map(Anchor::from);
        let (placement, status, rounding) = match (self.shape, given) {
            (Shape::Region(class), _) => {
                let placement = map.place_region(self.base, given, class).ok();
                let read = map.map_region(self.base, given, class).ok();
                (placement, status_of(placement, read), Rounding::Evidence)
            }
            // A point with an anchor is drawn as the one-pixel box at its point, placed strictly
            // (Workflow #522 S4d).
            (Shape::Input, _) | (Shape::Point, Some(_)) => {
                let placement = map
                    .place_region(self.base, given, RegionClass::Positional)
                    .ok();
                let pressed = map.map_input_box(self.base, given).ok().and(
                    map.map_region(self.base, given, RegionClass::Positional)
                        .ok(),
                );
                (placement, status_of(placement, pressed), Rounding::Input)
            }
            // A point without one moves with its own zones (`map_point`): it lands where the
            // one-pixel box there moved whole with the anchor of those zones lands.
            (Shape::Point, None) => {
                let point = Point::new(self.base.x, self.base.y);
                let own = Anchor::of_zones((
                    Zone::of(point.x, map.base().width()),
                    Zone::of(point.y, map.base().height()),
                ));
                let placement = map
                    .place_region(self.base, Some(own), RegionClass::Positional)
                    .ok();
                let status = if map.map_point(point, None).is_ok() {
                    BoxStatus::Inside
                } else {
                    BoxStatus::Outside
                };
                (placement, status, Rounding::Point)
            }
        };
        let device = placement.and_then(|placed| match rounding {
            Rounding::Evidence => Some(map.device_evidence_box(placed.landing)),
            Rounding::Input => map.device_input_box(placed.landing).ok(),
            Rounding::Point => {
                let pixel = map.device_point(Point::new(placed.landing.x, placed.landing.y));
                Some(Rect::new(pixel.x, pixel.y, 1, 1))
            }
        });
        LayoutBox {
            anchor: anchor_of(&self, translated, placement),
            page: self.page,
            owner: self.owner,
            kind: self.kind,
            member: self.member,
            base: probe_rect(self.base),
            scale_frame: placement.map(|placed| probe_rect(placed.landing)),
            device: device.map(probe_rect),
            status,
        }
    }
}

/// How a placed box's device rectangle is taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rounding {
    /// Outward, as a recognition record's evidence names a region.
    Evidence,
    /// Inward, as the host bounds a press drawn in an input box.
    Input,
    /// The device pixel of a point.
    Point,
}

/// The status of a box placed at `placement` of which a run reads or presses `taken` (the frame's
/// cut of it; `None`: nothing).
fn status_of(placement: Option<RegionPlacement>, taken: Option<Rect>) -> BoxStatus {
    match (placement, taken) {
        (Some(placed), Some(taken)) if placed.landing == taken => BoxStatus::Inside,
        (_, Some(_)) => BoxStatus::Clipped,
        (_, None) => BoxStatus::Outside,
    }
}

/// The anchor the map placed this box by. Only a translation uses a declared anchor.
fn anchor_of(
    declared: &Declared,
    translated: bool,
    placement: Option<RegionPlacement>,
) -> BoxAnchor {
    if !translated {
        return BoxAnchor {
            by: AnchorBy::Inactive,
            word: declared.anchor,
            rule: None,
        };
    }
    if declared.anchor.is_some() {
        // A tracking area belongs to its operation, but inherits its layout's anchor.
        return BoxAnchor {
            by: if declared.owner.kind == OwnerKind::Layout || declared.kind == BoxKind::Track {
                AnchorBy::Layout
            } else {
                AnchorBy::Declared
            },
            word: declared.anchor,
            rule: None,
        };
    }
    let (word, rule) = match placement.map(|placed| placed.by) {
        Some(PlacedBy::Centre(anchor)) => (Some(anchor.into()), Some(DerivedRule::CentreZone)),
        // Only a point drawn in no box is placed here with an anchor its package does not declare,
        // the anchor of its own zones.
        Some(PlacedBy::Anchor(anchor)) => (Some(anchor.into()), Some(DerivedRule::OwnZone)),
        Some(PlacedBy::Corners) => (None, Some(DerivedRule::CornerZones)),
        Some(PlacedBy::EveryZone) => (None, Some(DerivedRule::EveryZone)),
        None => (None, None),
    };
    BoxAnchor {
        by: AnchorBy::Derived,
        word,
        rule,
    }
}

/// The boxes of the pages `pages` (see the module header), page by page: the targets, the candidate
/// layouts, then the operation document's operations, in their orders.
pub(crate) fn declared_boxes(
    pack: &RecognitionPack,
    document: &Value,
    pages: &[&PageDefinition],
) -> LabResult<Vec<Declared>> {
    let mut boxes = Vec::new();
    let game = document.get("game").and_then(Value::as_str);
    for page in pages {
        let page_id = page.id.as_str();
        let layouts = pack
            .candidate_layouts
            .iter()
            .filter(|layout| layout.page_id == page.id)
            .collect::<Vec<_>>();
        for id in page_targets(pack, page, &layouts) {
            let target = pack
                .targets
                .iter()
                .find(|target| target_id(target) == id)
                .ok_or_else(|| {
                    LabError::package_invalid(format!(
                        "the page {page_id} reads the target {id}, which the recognition pack does \
                         not declare"
                    ))
                })?;
            target_boxes(page_id, target, &mut boxes);
        }
        for layout in &layouts {
            candidate_layout_boxes(page_id, layout, &mut boxes);
        }
        operation_boxes(document, page_id, game, &layouts, &mut boxes)?;
    }
    Ok(boxes)
}

/// The targets of `page`, each once: those its rules name, those its candidate layouts `layouts`
/// search or read, then those a check or a value test among them reads.
fn page_targets<'p>(
    pack: &'p RecognitionPack,
    page: &'p PageDefinition,
    layouts: &[&'p CandidateLayout],
) -> Vec<&'p str> {
    let named = page
        .required
        .iter()
        .chain(page.any_of.iter().flatten())
        .chain(&page.optional)
        .chain(&page.forbidden)
        .map(String::as_str)
        .chain(
            layouts
                .iter()
                .copied()
                .filter_map(|layout| layout.anchor.as_deref()),
        )
        .chain(layouts.iter().copied().flat_map(|layout| {
            layout
                .slots
                .iter()
                .flat_map(|slot| slot.targets.values().map(String::as_str))
        }));
    let mut ids = Vec::new();
    for id in named {
        add_once(&mut ids, id);
    }
    let mut next = 0;
    while let Some(id) = ids.get(next).copied() {
        next += 1;
        for read in read_targets(pack, id) {
            add_once(&mut ids, read);
        }
    }
    ids
}

fn add_once<'p>(ids: &mut Vec<&'p str>, id: &'p str) {
    if !ids.contains(&id) {
        ids.push(id);
    }
}

/// The targets the target `id` reads: a check's members, a value test's operands; none for any
/// other target.
fn read_targets<'p>(pack: &'p RecognitionPack, id: &str) -> Vec<&'p str> {
    match pack.targets.iter().find(|target| target_id(target) == id) {
        Some(RecognitionTarget::Composite(check)) => {
            check.members.iter().map(String::as_str).collect()
        }
        Some(RecognitionTarget::ValueTest(test)) => {
            let mut read = vec![test.left.target_id.as_str()];
            if let Some(ValueTestRight::Operand(right)) = &test.right {
                read.push(right.target_id.as_str());
            }
            read
        }
        _ => Vec::new(),
    }
}

fn target_id(target: &RecognitionTarget) -> &str {
    match target {
        RecognitionTarget::Template(target) => &target.id,
        RecognitionTarget::Color(target) => &target.id,
        RecognitionTarget::ClickOnly(target) => &target.id,
        RecognitionTarget::Ocr(target) => &target.id,
        RecognitionTarget::Nn(target) => &target.id,
        RecognitionTarget::ColorDigest(target) => &target.id,
        RecognitionTarget::ColorShare(target) => &target.id,
        RecognitionTarget::Composite(target) => &target.id,
        RecognitionTarget::ValueTest(target) => &target.id,
    }
}

/// The boxes of `target` on the page `page`, each with the class and the anchor a run's placed copy
/// gives it (`scene_placement`), and its `click` with the anchor the input side gives it (its own
/// `click_display_anchor`, else the target's).
fn target_boxes(page: &str, target: &RecognitionTarget, boxes: &mut Vec<Declared>) {
    let owner = BoxOwner {
        kind: OwnerKind::Target,
        id: target_id(target).to_owned(),
    };
    let mut add = |kind: BoxKind,
                   member: &str,
                   rect: PackRect,
                   shape: Shape,
                   anchor: Option<DisplayAnchor>| {
        boxes.push(Declared {
            page: page.to_owned(),
            owner: owner.clone(),
            kind,
            member: member.to_owned(),
            base: pack_rect(rect),
            shape,
            anchor,
        });
    };
    let positional = Shape::Region(RegionClass::Positional);
    match target {
        RecognitionTarget::Template(template) => {
            if let PackRegion::Rect(rect) = &template.region {
                add(
                    BoxKind::SearchRegion,
                    "region",
                    *rect,
                    Shape::Region(RegionClass::SearchHint),
                    template.display_anchor,
                );
            }
            if let Some(check) = &template.color_check
                && let PackRegion::Rect(rect) = &check.region
            {
                add(
                    BoxKind::ColorCheck,
                    "color_check/region",
                    *rect,
                    positional,
                    check.display_anchor.or(template.display_anchor),
                );
            }
        }
        RecognitionTarget::Color(color) => {
            add(
                BoxKind::ColorProbe,
                "region",
                color.region,
                positional,
                color.display_anchor,
            );
            if let Some(click) = color.click {
                add(
                    BoxKind::Click,
                    "click",
                    click,
                    Shape::Input,
                    color.click_display_anchor.or(color.display_anchor),
                );
            }
        }
        RecognitionTarget::ColorDigest(digest) => add(
            BoxKind::ColorDigest,
            "region",
            digest.region,
            positional,
            digest.display_anchor,
        ),
        RecognitionTarget::ColorShare(share) => add(
            BoxKind::ColorShare,
            "region",
            share.region,
            positional,
            share.display_anchor,
        ),
        RecognitionTarget::Ocr(ocr) => {
            if let PackRegion::Rect(rect) = &ocr.region {
                let (kind, class) = if ocr.locate.is_some() {
                    (BoxKind::TextSearch, RegionClass::SearchHint)
                } else {
                    (BoxKind::TextArea, RegionClass::Positional)
                };
                add(
                    kind,
                    "region",
                    *rect,
                    Shape::Region(class),
                    ocr.display_anchor,
                );
            }
            if let Some(click) = ocr.click {
                add(
                    BoxKind::Click,
                    "click",
                    click,
                    Shape::Input,
                    ocr.click_display_anchor.or(ocr.display_anchor),
                );
            }
        }
        RecognitionTarget::Nn(nn) => {
            if let PackRegion::Rect(rect) = &nn.region {
                add(
                    BoxKind::NnRegion,
                    "region",
                    *rect,
                    positional,
                    nn.display_anchor,
                );
            }
            if let Some(click) = nn.click {
                add(
                    BoxKind::Click,
                    "click",
                    click,
                    Shape::Input,
                    nn.click_display_anchor.or(nn.display_anchor),
                );
            }
        }
        RecognitionTarget::ClickOnly(only) => {
            add(BoxKind::Click, "click", only.click, Shape::Input, None);
        }
        RecognitionTarget::Composite(_) | RecognitionTarget::ValueTest(_) => {}
    }
}

/// The layout's boxes on `page`, placed with its declared anchor as in `place_candidate_layout`
/// (regions) and `own_box_fits` (a fixed slot's click). A repeated anchor's click is relative to
/// a match, so has no box of its own to list.
fn candidate_layout_boxes(page: &str, layout: &CandidateLayout, boxes: &mut Vec<Declared>) {
    let anchor = layout.display_anchor;
    let mut add = |kind: BoxKind, member: String, rect: PackRect, shape: Shape| {
        boxes.push(Declared {
            page: page.to_owned(),
            owner: BoxOwner {
                kind: OwnerKind::Layout,
                id: layout.id.clone(),
            },
            kind,
            member,
            base: pack_rect(rect),
            shape,
            anchor,
        });
    };
    let positional = Shape::Region(RegionClass::Positional);
    for (index, slot) in layout.slots.iter().enumerate() {
        add(
            BoxKind::Slot,
            format!("slots/{index}/rect"),
            slot.rect,
            positional,
        );
        add(
            BoxKind::SlotClick,
            format!("slots/{index}/click"),
            slot.click,
            Shape::Input,
        );
    }
    if let Some(band) = layout.readable_band {
        add(BoxKind::Band, "readable_band".to_owned(), band, positional);
    }
    if let Some(shared) = &layout.shared_ocr
        && let PackRegion::Rect(rect) = &shared.region
    {
        // Workflow #522 S4e: placed with its layout's anchor, a shared read is placed strictly, a
        // positional box never cut; without one it is a search hint, as before.
        let class = match anchor {
            Some(_) => RegionClass::Positional,
            None => RegionClass::SearchHint,
        };
        add(
            BoxKind::SharedRead,
            "shared_ocr/region".to_owned(),
            *rect,
            Shape::Region(class),
        );
    }
}

/// The boxes the operations of the operation document `document` declare on the page `page`: the
/// tracking area of each scan over a candidate layout of the page (`layouts`), and the own boxes
/// and points of each click whose operation's `from` names the page (its id, or, written without
/// a game, the id the game `game` gives it). Workflow #522 C, the layout's anchor (0.12.184): a
/// tracking area takes the anchor its scan's layout declares (`display_anchor`), with which a scan
/// places it (`scan_geometry_rect`, Workflow #522 S4e); it declares none of its own.
fn operation_boxes(
    document: &Value,
    page: &str,
    game: Option<&str>,
    layouts: &[&CandidateLayout],
    boxes: &mut Vec<Declared>,
) -> LabResult<()> {
    let Some(steps) = document.get("operations").and_then(Value::as_array) else {
        return Ok(());
    };
    for (index, step) in steps.iter().enumerate() {
        let id = step
            .get("id")
            .and_then(Value::as_str)
            .map_or_else(|| format!("operations/{index}"), str::to_owned);
        for member in [SELECT_MEMBER, ExecutionKernelLocation::ReadList.as_str()] {
            let Some(reading) = step.get(member) else {
                continue;
            };
            let Some(layout) = reading
                .get("layout_id")
                .and_then(Value::as_str)
                .and_then(|layout_id| layouts.iter().find(|layout| layout.id == layout_id))
            else {
                continue;
            };
            let Some(area) = reading.pointer("/scan/track/area") else {
                continue;
            };
            let member = format!("{member}/scan/track/area");
            let rect = json_rect(area).ok_or_else(|| malformed(&id, &member))?;
            boxes.push(Declared {
                page: page.to_owned(),
                owner: BoxOwner {
                    kind: OwnerKind::Operation,
                    id: id.clone(),
                },
                kind: BoxKind::Track,
                member,
                base: rect,
                shape: Shape::Region(RegionClass::Positional),
                // Workflow #522 S4e: the anchor its scan's layout declares.
                anchor: layout.display_anchor,
            });
        }
        let from_page = step
            .get("from")
            .and_then(Value::as_str)
            .is_some_and(|from| names_page(from, page, game));
        if let Some(click) = step
            .get("click")
            .filter(|click| from_page && click.is_object())
        {
            click_boxes(page, &id, click, boxes)?;
        }
    }
    Ok(())
}

/// Whether an operation's `from` names the page `page`: its id, or, without a `/`, the id the game
/// `game` gives a page written without one.
fn names_page(from: &str, page: &str, game: Option<&str>) -> bool {
    from == page
        || (!from.contains('/')
            && game.is_some_and(|game| {
                page.strip_prefix(game)
                    .and_then(|rest| rest.strip_prefix('/'))
                    == Some(from)
            }))
}

/// The own boxes and points of the operation `id`'s click `click` on the page `page`, each with the
/// one anchor the click declares (`display_anchor`); a path drag's box takes none, and a click that
/// follows a found box has no box of its own.
fn click_boxes(page: &str, id: &str, click: &Value, boxes: &mut Vec<Declared>) -> LabResult<()> {
    let kind = click
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let anchor = match click.get(DISPLAY_ANCHOR_MEMBER) {
        None | Some(Value::Null) => None,
        Some(word) => Some(
            word.as_str()
                .and_then(DisplayAnchor::from_word)
                .ok_or_else(|| malformed(id, &format!("click/{DISPLAY_ANCHOR_MEMBER}")))?,
        ),
    };
    let mut add = |box_kind: BoxKind,
                   member: String,
                   base: Rect,
                   shape: Shape,
                   anchor: Option<DisplayAnchor>| {
        boxes.push(Declared {
            page: page.to_owned(),
            owner: BoxOwner {
                kind: OwnerKind::Operation,
                id: id.to_owned(),
            },
            kind: box_kind,
            member,
            base,
            shape,
            anchor,
        });
    };
    let own_box = || json_rect(click).ok_or_else(|| malformed(id, "click"));
    if BOX_CLICKS.contains(&kind) {
        add(
            BoxKind::Click,
            "click".to_owned(),
            own_box()?,
            Shape::Input,
            anchor,
        );
    } else if kind == POINT_CLICK {
        let point = json_point(click).ok_or_else(|| malformed(id, "click"))?;
        add(
            BoxKind::Point,
            "click".to_owned(),
            point,
            Shape::Point,
            anchor,
        );
    } else if LONG_PRESS_CLICKS.contains(&kind) {
        let (base, shape) = if click.get("width").is_some() || click.get("height").is_some() {
            (own_box()?, Shape::Input)
        } else {
            (
                json_point(click).ok_or_else(|| malformed(id, "click"))?,
                Shape::Point,
            )
        };
        add(BoxKind::LongPress, "click".to_owned(), base, shape, anchor);
    } else {
        let ends: &[(BoxKind, [&str; 2])] = match kind {
            DRAG_CLICK => &[
                (BoxKind::DragFrom, ["from", "from_rect"]),
                (BoxKind::DragTo, ["to", "to_rect"]),
            ],
            BRAKE_CLICK => &[
                (BoxKind::BrakeFrom, ["from", "from_rect"]),
                (BoxKind::BrakeCorner, ["corner", "corner_rect"]),
            ],
            PATH_CLICK => &[(BoxKind::PathBox, ["box", "box_rect"])],
            _ => &[],
        };
        let anchor = anchor.filter(|_| kind != PATH_CLICK);
        for (box_kind, names) in ends {
            let Some((name, value)) = names
                .iter()
                .find_map(|name| click.get(*name).map(|value| (*name, value)))
            else {
                return Err(malformed(id, &format!("click/{}", names[0])));
            };
            let member = format!("click/{name}");
            let base = json_rect(value).ok_or_else(|| malformed(id, &member))?;
            add(*box_kind, member, base, Shape::Input, anchor);
        }
    }
    Ok(())
}

/// The rectangle `value` holds (`x`, `y`, `width`, `height`, whole numbers); `None` for any other
/// value.
fn json_rect(value: &Value) -> Option<Rect> {
    let whole = |name: &str| value.get(name).and_then(Value::as_i64);
    Some(Rect::new(
        whole("x")?,
        whole("y")?,
        whole("width")?,
        whole("height")?,
    ))
}

/// The one-pixel box at the point `value` holds (`x`, `y`, whole numbers); `None` for any other
/// value.
fn json_point(value: &Value) -> Option<Rect> {
    let whole = |name: &str| value.get(name).and_then(Value::as_i64);
    Some(Rect::new(whole("x")?, whole("y")?, 1, 1))
}

/// `package_invalid` for the member `member` of the operation `id`, which is not of its shape.
fn malformed(id: &str, member: &str) -> LabError {
    LabError::package_invalid(format!(
        "the operation {id}'s {member} is not of its shape in the package's operation document"
    ))
}

fn pack_rect(rect: PackRect) -> Rect {
    Rect::new(
        i64::from(rect.x),
        i64::from(rect.y),
        i64::from(rect.width),
        i64::from(rect.height),
    )
}

pub(crate) fn probe_rect(rect: Rect) -> ProbeRect {
    ProbeRect {
        x: rect.x,
        y: rect.y,
        width: rect.width,
        height: rect.height,
    }
}

/// Workflow #522 C: the picture of `boxes` (see the module header) on `scene`, or without one on a
/// black frame of `given` size, written to `out` through a temporary file beside it.
fn draw(
    scene: Option<&Scene>,
    given: (u32, u32),
    boxes: &[LayoutBox],
    out: &Path,
) -> LabResult<()> {
    let png = match scene {
        Some(scene) => scene_png(scene)?,
        None => {
            let bytes = usize::try_from(u64::from(given.0) * u64::from(given.1) * 3)
                .map_err(|_| LabError::device("the frame given is too large to draw on"))?;
            let blank =
                Scene::from_rgb8(given.0, given.1, &vec![BLANK; bytes]).map_err(|error| {
                    LabError::device(format!(
                        "a black {}x{} frame to draw on: {error}",
                        given.0, given.1
                    ))
                })?;
            scene_png(&blank)?
        }
    };
    let mut overlay = Overlay::default();
    // The boxes that fit first, then those that do not, over them.
    for last in [false, true] {
        for one in boxes
            .iter()
            .filter(|one| (one.status == BoxStatus::Outside) == last)
        {
            let Some(device) = one.device else {
                continue;
            };
            let colour = if last {
                OUTSIDE_COLOUR
            } else if matches!(one.anchor.by, AnchorBy::Declared | AnchorBy::Layout) {
                DECLARED_COLOUR
            } else {
                DERIVED_COLOUR
            };
            overlay.boxes.push((record_rect(device)?, colour));
        }
    }
    let picture = render(png, &overlay, None, "the layout boxes' frame").map_err(|error| {
        LabError::device(format!(
            "failed to draw the boxes on the frame: {}",
            error.message
        ))
    })?;
    write_replacing(out, &picture)
}

/// `rect` as the picture's drawing takes it.
fn record_rect(rect: ProbeRect) -> LabResult<RecordRect> {
    let narrow = |value: i64| {
        i32::try_from(value).map_err(|_| {
            LabError::device(format!(
                "the device rectangle ({}, {}, {}, {}) lies beyond the picture's coordinates",
                rect.x, rect.y, rect.width, rect.height
            ))
        })
    };
    Ok(RecordRect {
        x: narrow(rect.x)?,
        y: narrow(rect.y)?,
        width: narrow(rect.width)?,
        height: narrow(rect.height)?,
    })
}

/// A sequence that tells this process's temporary files apart.
static TEMPORARY_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// `bytes` written to a temporary file in `path`'s directory and renamed over `path`. A failure
/// is `device_error` naming the file; a temporary file a failed rename leaves is named too.
fn write_replacing(path: &Path, bytes: &[u8]) -> LabResult<()> {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| LabError::device(format!("{} names no file", path.display())))?;
    let directory = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    let temporary = directory.join(format!(
        "{name}.tmp-{}-{}",
        std::process::id(),
        TEMPORARY_SEQUENCE.fetch_add(1, Ordering::Relaxed)
    ));
    let failed = |what: &str, error: std::io::Error| {
        LabError::device(format!("failed to {what} {}: {error}", temporary.display()))
    };
    let mut file = File::create(&temporary).map_err(|error| failed("create", error))?;
    file.write_all(bytes)
        .map_err(|error| failed("write", error))?;
    file.sync_all().map_err(|error| failed("sync", error))?;
    drop(file);
    fs::rename(&temporary, path).map_err(|error| {
        LabError::device(format!(
            "failed to put {} in place from {} (left there): {error}",
            path.display(),
            temporary.display()
        ))
    })
}
