// SPDX-License-Identifier: AGPL-3.0-only

//! The display adapter's mapping (Workflow #392 DA-1; model 392 v1.2 §4, §6.7, §7, §9; contract
//! `contracts/display-adapter.md`).
//!
//! Pure integer computation, with no I/O, no backend and no game, between three spaces:
//!
//! - base coordinates: the pixels of a package's `coordinate_space`;
//! - the scale frame: the delivered frame brought to the base's scale, where recognition runs
//!   and base regions land;
//! - the device frame: the delivered frame's own pixels, where evidence and input leave.
//!
//! [`DisplayMap::build`] reads one frame's size and geometry ([`DisplayObservation`]), the
//! package's base and the game's declared rule ([`DisplayRule`]) and returns the map M: an
//! identity, a pure scale or a translation. Regions map into the scale frame by the nine-grid,
//! each corner by its own anchor or the whole box by an explicit [`Anchor`]; values leave for
//! the device frame and come back by the rounding table. A cropped frame is mapped on its
//! logical display; a frame in the display's natural orientation is turned upright first. The
//! same inputs give the same map bit for bit on every host: nothing here is floating point.
//!
//! Workflow #392 DA-2a: the kernel's frame gate and the host's geometry records build the map of
//! a delivered frame from the frame's own geometry ([`DisplayObservation::of_frame`]) and the
//! game's declaration ([`DisplayRule`] from the contract's `StandardPackDisplayLayout`), and the
//! host records it ([`DisplayMap::record`]).
//!
//! Workflow #392 DA-3: the input side. An input the kernel made in base coordinates leaves for
//! the device through [`DisplayMap::device_input`]: every point to the nearest device pixel,
//! inside the device frame and inside the device box its input box maps to (inward), lengths
//! scaled, durations untouched; a cropped frame's input gains the crop's offset and a turned
//! frame's has the turn undone for a backend that takes frame coordinates. The host sends only
//! under the maps the capture side admits ([`DisplayMap::admit_input`]) and only when the map in
//! effect is the one the input was decided under ([`DisplayMap::current_for`]).
//!
//! Workflow #392 DA-3b: under a scale other than 1 a vertical-brake drag leaves as the drag with
//! a pause and a brake the device performs with the same events, its brake scaled
//! (`vertical_brake_as_paused_drag`, in [`DisplayMap::device_input`]); under a scale of 1 it
//! leaves as the kind it is.
//!
//! Workflow #479 F-3b (`contracts/display-adapter.md` section 13): without a declared rule a
//! display within a pixel of the base's shape (`CaptureExtent::has_shape_of`, 1334x750 or 1366x768
//! for 1280x720) is the base's display scaled, each axis by its own factor: the width's
//! ([`DisplayMap::scale`]) across and the height's ([`DisplayMap::height_scale`]) down. Every other
//! map has one factor, the same on both axes, as before.
//!
//! Workflow #392 DA-NEAREST (`contracts/display-adapter.md` section 10, "Points"): the input side
//! sends under every pure scale. A point inside its bound (the box it was drawn in, else the
//! frame) whose nearest device pixel falls outside the bound's device box goes to that box's
//! nearest pixel, along each axis on its own: at most one device pixel, since no factor is below 1.
//!
//! Workflow #392 DA-2b-A (`contracts/display-adapter.md` sections 4 and 8): the kernel's frame gate
//! admits a translation of an uncropped, upright frame and recognises on its scale frame, every
//! region placed by [`DisplayMap::map_region`]. Under a translation a positional box without an
//! anchor moves whole with the zone of its centre ([`Zone::of_centre`]) and keeps its size;
//! `straddles_zones` is no longer given.
//!
//! Workflow #392 DA-2b-B (`contracts/display-adapter.md` section 10): the input side sends under
//! the translations the frame gate admits ([`DisplayMap::admit_input`]); a point drawn in a box
//! moves with the zones the box moved with, and a box or a point found on the scale frame goes
//! back to the base box or point placed there ([`DisplayMap::base_input_box`],
//! [`DisplayMap::base_point`]). Fix round 1 (the coordinator's rulings of 2026-12-03): a found box
//! with no base box of its own size goes back to the base box of its longest part that has one,
//! and a `target_center` tap to the base point nearest the placed box's centre
//! ([`DisplayMap::base_point_in`]), `between_zones` only for what lies wholly in the room between
//! two zones' stretches; and an input box with no whole device pixel inward takes the device pixel
//! holding the centre of its exact device range ([`DisplayMap::device_input_box`]), `collapsed`
//! only for a box with no width or height.
//!
//! Workflow #522 S1 (`contracts/display-adapter.md` sections 2.3, 3, 4, 8 and 10): a rule may give
//! its factor instead of measuring it (`by` `factor`, [`DisplayRule::factor`], an instance's own
//! rule only), which the map takes as it is. A translation whose anchor area is smaller than the
//! base along an axis (a negative room there) is mapped like any other uncropped, upright one: the
//! capture side and the input side no longer refuse it. Along each axis a search hint is the
//! envelope of the region moved whole by the zone of each of its two corners, cut to the frame:
//! under a room of at least 0 exactly the region placed corner by corner, as before; under a
//! negative one never smaller than the region, covering both places it may land. A box found where
//! the zones' stretches overlap (a negative room) goes back to the first base box, by start,
//! middle, end, the map places there.
//!
//! Workflow #522 S3a (`contracts/display-adapter.md` sections 3 and 4): under a rule by `factor`
//! a search hint without an anchor is, along each axis, the envelope of the region moved whole by
//! the start's zone, the middle's and the end's, whatever its corners' zones, cut to the frame: the
//! region grown by |room| towards the room's side (the end under a positive room, the start under a
//! negative one), so a mark the game moves with another zone than its corners' is still searched
//! where it lands. Under a rule by `height` or `width`, a positional box, an explicit anchor, a
//! point and a found box going back to the base are placed as before.
//!
//! Workflow #522 S4a (`contracts/display-adapter.md` sections 3, 4 and 10): the placements for a
//! declared anchor, which no package can declare yet and no production caller gives. A search hint
//! with an anchor moves whole with it and keeps its size under every rule, never grown by S3a, and
//! is cut to the frame as before. A positional box with an anchor (an input box among them) is
//! placed strictly: wholly inside the scale frame, else `outside_frame`, never cut. An input's
//! boxes and its points drawn in no box may be given their anchors
//! ([`DisplayMap::send_input_anchored`], [`DisplayMap::device_input_anchored`]), and a found box or
//! a `target_center` tap goes back to the base in the given anchor's zones alone
//! ([`DisplayMap::base_input_box_anchored`], [`DisplayMap::base_point_in_anchored`]), so never
//! `between_zones`. Without an anchor every placement is as before, byte for byte.
//!
//! Workflow #522 C (`contracts/display-adapter.md` section 14, "The boxes of a page"; the
//! coordinator's rulings of 12-20 on the layout boxes row): the Lab's offline `layout boxes` asks
//! where a region lands before the frame cuts it and by which placement
//! ([`DisplayMap::place_region`]); [`DisplayMap::map_region`] and [`DisplayMap::map_input_box`]
//! cut that same placement to the frame, so every placement is as before, byte for byte.
//!
//! Since 0.12.200 (`contracts/display-adapter.md` section 5, "The far edges"): a box that lies
//! wholly in the scale frame has its device box wholly in the device frame, an evidence box and an
//! input box alike. The scale frame's sides are rounded to the nearest pixel, so where they were
//! rounded up a box at the far edge mapped up to `s / 2` past the device frame. A box that leaves
//! the scale frame is mapped as before.

use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    CaptureExtent, CaptureFrameCrop, CaptureFrameTransform, CaptureGeometryObservation,
    CaptureInsets, CaptureRotation, CaptureRotationObservation, DisplayAnchor, DisplayArea,
    DisplayInsetsSource, DisplayMapKind, DisplayScaleBy, InputAction, InputPathPoint,
    InputSamplingEvidence, StandardPackDisplayLayout, TaskGeometryDisplayMap,
};
use std::cmp::Ordering;

pub mod codes;

pub use codes::{DisplayCode, DisplayLocation, DisplayProblem};

#[cfg(test)]
mod gate_392_da1;
#[cfg(test)]
mod gate_392_da3;
#[cfg(test)]
mod gate_392_da3b;
#[cfg(test)]
mod gate_392_da5ab;
// Workflow #479 F-3b: a display within a pixel of the base's shape is the base's display scaled.
#[cfg(test)]
mod gate_479_f3b;
// Workflow #392 DA-NEAREST: a point that rounds outside its device box goes to the box's nearest
// pixel, under every pure scale.
#[cfg(test)]
mod gate_392_nearest;
// Workflow #392 DA-2b-A: under a translation a positional box moves whole with the zone of its
// centre.
#[cfg(test)]
mod gate_392_da2b_a;
// Workflow #392 DA-2b-B: the input side under a translation; a found box back to its base box.
#[cfg(test)]
mod gate_392_da2b_b;
// Workflow #522 S1: a rule that gives its factor, a negative room, a search hint's envelope.
#[cfg(test)]
mod gate_522_s1;
// Workflow #522 S3a: under a rule by `factor` a search hint is the envelope of its start's and its
// end's places along each axis.
#[cfg(test)]
mod gate_522_s3a;
// Workflow #522 S4a: the placements for a declared anchor: a hint moved whole and never grown, a
// positional box placed strictly, an input's anchors given, a found box back in the given zones.
#[cfg(test)]
mod gate_522_s4a;
// Since 0.12.200: a box legal in the scale frame stays in the device frame.
#[cfg(test)]
mod gate_far_edges;

/// A point in one of the adapter's spaces, in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Point {
    pub x: i64,
    pub y: i64,
}

impl Point {
    pub const fn new(x: i64, y: i64) -> Self {
        Self { x, y }
    }
}

/// A box in one of the adapter's spaces, in pixels: `x .. x + width` by `y .. y + height`, its
/// right and bottom edges open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rect {
    pub x: i64,
    pub y: i64,
    pub width: i64,
    pub height: i64,
}

impl Rect {
    pub const fn new(x: i64, y: i64, width: i64, height: i64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// The open right edge, `x + width`.
    pub const fn right(self) -> i64 {
        self.x + self.width
    }

    /// The open bottom edge, `y + height`.
    pub const fn bottom(self) -> i64 {
        self.y + self.height
    }
}

/// Which side of an extent is longer (model 392 §7.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Orientation {
    Landscape,
    Portrait,
    Square,
}

impl Orientation {
    pub fn of(extent: CaptureExtent) -> Self {
        match extent.width().cmp(&extent.height()) {
            Ordering::Greater => Self::Landscape,
            Ordering::Less => Self::Portrait,
            Ordering::Equal => Self::Square,
        }
    }

    /// Whether a frame of this orientation shows a package of `package`'s: the same
    /// orientation, or either of them square. The ratio itself is never checked.
    pub fn agrees_with(self, package: Self) -> bool {
        self == package || self == Self::Square || package == Self::Square
    }
}

/// Where a coordinate or an anchor lies along one axis: the first, the middle or the last
/// third (the factor 0, ½ or 1 of model 392 §4.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Zone {
    Start,
    Middle,
    End,
}

impl Zone {
    /// The zone of the base coordinate `value` on an axis of `base` pixels: `3 · value < base`
    /// is the start, `3 · value > 2 · base` the end, and everything else the middle, the two
    /// third lines included. A box's right or bottom edge is judged by the same rule at its open
    /// end.
    pub fn of(value: i64, base: u32) -> Self {
        let tripled = i128::from(value) * 3;
        let base = i128::from(base);
        if tripled < base {
            Self::Start
        } else if tripled > base * 2 {
            Self::End
        } else {
            Self::Middle
        }
    }

    /// Workflow #392 DA-2b-A: the zone of the centre of the span `start .. start + length` on an
    /// axis of `base` pixels, `start + length / 2`, judged exactly: a centre on a half pixel is
    /// not rounded but compared as it is, by the rule of [`Self::of`] (doubled), so that both
    /// third lines belong to the middle here too.
    pub fn of_centre(start: i64, length: i64, base: u32) -> Self {
        let doubled = (i128::from(start) * 2 + i128::from(length)) * 3;
        let base = i128::from(base) * 2;
        if doubled < base {
            Self::Start
        } else if doubled > base * 2 {
            Self::End
        } else {
            Self::Middle
        }
    }
}

/// One of the nine anchors (model 392 §4.3) a box may be mapped with: the whole box then moves
/// with that anchor and keeps its size. A mapping-side value only: the package member `anchor`
/// that names one is read where its slice (DA-2b, DA-3) declares it. Workflow #522 S4a: a positional
/// box with an anchor is placed strictly (wholly inside the scale frame, never cut), and an input's
/// boxes and points and a found box going back to the base may be given one; no package declares
/// one yet and no production caller gives one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Anchor {
    TopLeft,
    Top,
    TopRight,
    Left,
    Center,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

impl Anchor {
    /// The nine anchors, row by row.
    pub const ALL: [Self; 9] = [
        Self::TopLeft,
        Self::Top,
        Self::TopRight,
        Self::Left,
        Self::Center,
        Self::Right,
        Self::BottomLeft,
        Self::Bottom,
        Self::BottomRight,
    ];

    /// The anchor's horizontal and vertical zones.
    pub const fn zones(self) -> (Zone, Zone) {
        match self {
            Self::TopLeft => (Zone::Start, Zone::Start),
            Self::Top => (Zone::Middle, Zone::Start),
            Self::TopRight => (Zone::End, Zone::Start),
            Self::Left => (Zone::Start, Zone::Middle),
            Self::Center => (Zone::Middle, Zone::Middle),
            Self::Right => (Zone::End, Zone::Middle),
            Self::BottomLeft => (Zone::Start, Zone::End),
            Self::Bottom => (Zone::Middle, Zone::End),
            Self::BottomRight => (Zone::End, Zone::End),
        }
    }

    /// Workflow #522 C (the coordinator's rulings of 12-20 on the layout boxes row): the anchor of
    /// the pair of zones `zones`, across and down, the one whose [`Self::zones`] they are.
    pub const fn of_zones(zones: (Zone, Zone)) -> Self {
        match zones {
            (Zone::Start, Zone::Start) => Self::TopLeft,
            (Zone::Middle, Zone::Start) => Self::Top,
            (Zone::End, Zone::Start) => Self::TopRight,
            (Zone::Start, Zone::Middle) => Self::Left,
            (Zone::Middle, Zone::Middle) => Self::Center,
            (Zone::End, Zone::Middle) => Self::Right,
            (Zone::Start, Zone::End) => Self::BottomLeft,
            (Zone::Middle, Zone::End) => Self::Bottom,
            (Zone::End, Zone::End) => Self::BottomRight,
        }
    }
}

/// Workflow #522 C: the word of an anchor, the same pair of zones, as an answer names it.
impl From<Anchor> for DisplayAnchor {
    fn from(anchor: Anchor) -> Self {
        match anchor {
            Anchor::TopLeft => Self::TopLeft,
            Anchor::Top => Self::Top,
            Anchor::TopRight => Self::TopRight,
            Anchor::Left => Self::Left,
            Anchor::Center => Self::Center,
            Anchor::Right => Self::Right,
            Anchor::BottomLeft => Self::BottomLeft,
            Anchor::Bottom => Self::Bottom,
            Anchor::BottomRight => Self::BottomRight,
        }
    }
}

/// Workflow #522 S4c: the anchor of the word a package declares (`display_anchor`) or an input's
/// record carries, the same pair of zones.
impl From<DisplayAnchor> for Anchor {
    fn from(anchor: DisplayAnchor) -> Self {
        match anchor {
            DisplayAnchor::TopLeft => Self::TopLeft,
            DisplayAnchor::Top => Self::Top,
            DisplayAnchor::TopRight => Self::TopRight,
            DisplayAnchor::Left => Self::Left,
            DisplayAnchor::Center => Self::Center,
            DisplayAnchor::Right => Self::Right,
            DisplayAnchor::BottomLeft => Self::BottomLeft,
            DisplayAnchor::Bottom => Self::Bottom,
            DisplayAnchor::BottomRight => Self::BottomRight,
        }
    }
}

/// The mapping-side input the adapter takes from a game's display declaration
/// (`display-layout.json`, model 392 §4.1): the side and the area the scale factor is measured
/// on, and the area the nine anchors lie on, in SH-2's `DisplayScaleBy` and `DisplayArea`. The
/// declaration's types and its parsing are the contract crate's (DA-4, model 392 §0.2 C9); this
/// is no second copy of that shape: Workflow #392 DA-2a builds it from the contract's
/// `StandardPackDisplayLayout` (`DisplayRule::from`), the one declaration a run keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayRule {
    pub scale_by: DisplayScaleBy,
    /// The area a measured factor is measured on; not read under `by` `factor` (Workflow #522 S1).
    pub scale_area: DisplayArea,
    pub anchor_area: DisplayArea,
    /// Workflow #522 S1: the factor `by` `factor` gives, taken as it is and never measured; `None`
    /// under `height` and `width`, where it is not read.
    pub factor: Option<Scale>,
}

impl From<&StandardPackDisplayLayout> for DisplayRule {
    /// The declaration's `scale.by`, `scale.area` and `anchor_area` (Workflow #392 DA-2a); its
    /// correction radius is the correction window's (DA-2b), not the map's. Workflow #522 S1: and
    /// the factor in thousandths an instance's rule by `factor` gives, reduced.
    fn from(layout: &StandardPackDisplayLayout) -> Self {
        Self {
            scale_by: layout.scale.by,
            scale_area: layout.scale.area,
            anchor_area: layout.anchor_area,
            factor: layout.scale.factor_milli.map(Scale::from_milli),
        }
    }
}

/// What one delivered frame shows (model 392 §2.2, §3.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayObservation {
    /// The frame as the backend delivered it.
    pub frame: CaptureExtent,
    /// The logical display the frame was captured from.
    pub display: CaptureExtent,
    /// The display's rotation, `None` when the source does not provide it.
    pub rotation: Option<CaptureRotation>,
    /// The region of the logical display the frame is, when a stream cropped it
    /// (`CaptureFrameTransform::Crop`).
    pub crop: Option<CaptureFrameCrop>,
    /// The insets in use (the device's report or a declaration), in pixels of the logical
    /// display at its current rotation; `None` when none were read.
    pub insets: Option<CaptureInsets>,
}

impl DisplayObservation {
    /// Workflow #392 DA-2a: what a delivered frame of `frame` size shows by the geometry its own
    /// producer recorded with it (`geometry`): the logical display, its rotation when the source
    /// provides it, the crop when a stream recorded one and the insets when they were read. A
    /// frame whose producer recorded no geometry (a snapshot backend, a fixture) shows itself:
    /// its own size is its display, with no known rotation, no crop and no insets.
    pub fn of_frame(frame: CaptureExtent, geometry: &CaptureGeometryObservation) -> Self {
        match geometry {
            CaptureGeometryObservation::Observed(geometry) => Self {
                frame,
                display: geometry.logical_display_extent,
                rotation: match geometry.rotation {
                    CaptureRotationObservation::Observed { rotation, .. } => Some(rotation),
                    CaptureRotationObservation::NotProvidedBySource => None,
                },
                crop: match geometry.frame_transform {
                    Some(CaptureFrameTransform::Crop(crop)) => Some(crop),
                    _ => None,
                },
                insets: geometry.safe_insets,
            },
            CaptureGeometryObservation::Unknown(_)
            | CaptureGeometryObservation::NotApplicable(_) => Self {
                frame,
                display: frame,
                rotation: None,
                crop: None,
                insets: None,
            },
        }
    }
}

/// A quarter turn that brings a frame delivered in the display's natural orientation upright
/// (model 392 §7, row 2): the turn the device layer gives such frames (clockwise for a display
/// at 90°, counterclockwise at 270°).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum QuarterTurn {
    Clockwise,
    Counterclockwise,
}

impl QuarterTurn {
    /// The turn a display at `rotation` asks for; none at 0° and 180°.
    pub const fn for_rotation(rotation: CaptureRotation) -> Option<Self> {
        match rotation {
            CaptureRotation::R90 => Some(Self::Clockwise),
            CaptureRotation::R270 => Some(Self::Counterclockwise),
            CaptureRotation::R0 | CaptureRotation::R180 => None,
        }
    }

    /// A pixel of a frame of `delivered` size, after the turn.
    pub fn turn_point(self, point: Point, delivered: CaptureExtent) -> Point {
        let width = i64::from(delivered.width());
        let height = i64::from(delivered.height());
        match self {
            Self::Clockwise => Point::new(height - 1 - point.y, point.x),
            Self::Counterclockwise => Point::new(point.y, width - 1 - point.x),
        }
    }

    /// A pixel of the upright frame, back in the frame of `delivered` size: what a backend that
    /// takes frame coordinates receives (model 392 §6.7).
    pub fn undo_point(self, point: Point, delivered: CaptureExtent) -> Point {
        let width = i64::from(delivered.width());
        let height = i64::from(delivered.height());
        match self {
            Self::Clockwise => Point::new(point.y, height - 1 - point.x),
            Self::Counterclockwise => Point::new(width - 1 - point.y, point.x),
        }
    }
}

/// How a frame's orientation is handled (the four rows of model 392 §7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrientationDisposition {
    /// Row 1: the frame agrees with the package's orientation; it is mapped as delivered.
    AsDelivered,
    /// Row 2: the frame is in the display's natural orientation and the display agrees with
    /// the package: the frame is turned upright, then mapped.
    Turn(QuarterTurn),
    /// Row 3: the display disagrees with the package too (the application is not in its
    /// orientation): this frame cannot be mapped, `orientation_mismatch`.
    Mismatch,
    /// Row 4: the frame disagrees with the package and the display's rotation is unknown.
    RotationUnknown,
}

/// The rotation table (model 392 §7) for a package of `base` size. A frame that disagrees with
/// the package while its display agrees, at a rotation that asks for no quarter turn, is left
/// as delivered; [`DisplayMap::build`] then finds that it does not show its display.
pub fn orientation_disposition(
    base: CaptureExtent,
    frame: CaptureExtent,
    display: CaptureExtent,
    rotation: Option<CaptureRotation>,
) -> OrientationDisposition {
    let package = Orientation::of(base);
    if Orientation::of(frame).agrees_with(package) {
        return OrientationDisposition::AsDelivered;
    }
    let Some(rotation) = rotation else {
        return OrientationDisposition::RotationUnknown;
    };
    if !Orientation::of(display).agrees_with(package) {
        return OrientationDisposition::Mismatch;
    }
    match QuarterTurn::for_rotation(rotation) {
        Some(turn) => OrientationDisposition::Turn(turn),
        None => OrientationDisposition::AsDelivered,
    }
}

/// The scale factor `s = num / den` (model 392 §4.2): reduced, and never below 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Scale {
    num: u32,
    den: u32,
}

impl Scale {
    pub const ONE: Self = Self { num: 1, den: 1 };

    pub const fn num(self) -> u32 {
        self.num
    }

    pub const fn den(self) -> u32 {
        self.den
    }

    pub const fn is_one(self) -> bool {
        self.num == self.den
    }

    /// Workflow #522 S1: a factor given in thousandths, `milli / 1000` reduced (1735: 347/200). A
    /// factor below 1 is kept as it is; the map refuses it (`scale_below_base`).
    pub fn from_milli(milli: u32) -> Self {
        Self::reduced(milli, 1000)
    }

    /// Workflow #522 S1: the factor `num / den` reduced, as a record names it (`scale_num`,
    /// `scale_den`); `None` for a denominator of 0.
    pub fn from_fraction(num: u32, den: u32) -> Option<Self> {
        (den > 0).then(|| Self::reduced(num, den))
    }

    fn reduced(num: u32, den: u32) -> Self {
        let divisor = greatest_common_divisor(num, den).max(1);
        Self {
            num: num / divisor,
            den: den / divisor,
        }
    }

    /// `value · s` to the nearest pixel, halves up.
    fn up_nearest(self, value: i64) -> i64 {
        saturate(round_half_up(
            i128::from(value) * i128::from(self.num),
            i128::from(self.den),
        ))
    }

    /// `value · s` rounded down.
    fn up_floor(self, value: i64) -> i64 {
        saturate((i128::from(value) * i128::from(self.num)).div_euclid(i128::from(self.den)))
    }

    /// `value · s` rounded up.
    fn up_ceil(self, value: i64) -> i64 {
        let negated = -(i128::from(value) * i128::from(self.num));
        saturate(-(negated.div_euclid(i128::from(self.den))))
    }

    /// `value · s / 2` rounded down: the device pixel holding a scale-frame coordinate `value / 2`
    /// (Workflow #392 DA-2b-B fix round 1: `value` a doubled coordinate, a span's centre).
    fn up_half_floor(self, value: i64) -> i64 {
        saturate((i128::from(value) * i128::from(self.num)).div_euclid(2 * i128::from(self.den)))
    }

    /// `value / s` to the nearest pixel, halves up.
    fn down_nearest(self, value: i64) -> i64 {
        saturate(round_half_up(
            i128::from(value) * i128::from(self.den),
            i128::from(self.num),
        ))
    }
}

/// How a region is mapped (model 392 §5.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RegionClass {
    /// A search hint (a template's area, a text to locate): each corner by its own anchor, so it
    /// may stretch, which is harmless. Workflow #522 S1: along each axis the envelope of the
    /// region moved whole by each corner's zone, the same under a room of at least 0 and never
    /// smaller than the region under a negative one. Workflow #522 S3a: under a rule by `factor`
    /// the envelope of the region moved whole by the start's, the middle's and the end's zone, the
    /// region grown by |room| towards the room's side, cut to the frame. Workflow #522 S4a: with an
    /// anchor it moves whole with the anchor and keeps its size under every rule, never grown, cut
    /// to the frame as before.
    SearchHint,
    /// A positional box (a plain text area, a colour probe, a slot, a still-frame region, an
    /// input box; Workflow #392 DA-2b-S fix round 1: a scan's track and a readable band, which a
    /// scan measures by): stretching would change what it means. Workflow #392 DA-2b-A (the
    /// coordinator's ruling of 2026-12-03, replacing the refusal of the coordinator's ruling of
    /// 2026-10-13, item 1): under a translation a box that names no anchor moves whole with the zone
    /// of its centre and keeps its size. Workflow #522 S4a: a box with an anchor moves whole with the
    /// anchor and must lie wholly inside the scale frame, else `outside_frame`; it is never cut. A
    /// box without one is cut to the frame as before.
    Positional,
}

/// Workflow #522 C (the coordinator's rulings of 12-20 on the layout boxes row): which of the
/// adapter's placements [`DisplayMap::place_region`] took for a region, the one
/// [`DisplayMap::map_region`] takes for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PlacedBy {
    /// Moved whole with the anchor given.
    Anchor(Anchor),
    /// A positional box without an anchor under a translation: moved whole with the zones of its
    /// centre, the anchor of those zones (DA-2b-A).
    Centre(Anchor),
    /// Each corner by the zone of its own: along each axis the envelope of the region moved whole
    /// by its first corner's zone and by its far corner's (a search hint without an anchor under
    /// every rule but one by `factor`; every region without an anchor under a map that is no
    /// translation, where every zone places a coordinate alike).
    Corners,
    /// A search hint without an anchor under a rule by `factor`: along each axis the envelope of
    /// the region moved whole by the start's, the middle's and the end's zone (S3a).
    EveryZone,
}

/// Workflow #522 C: where [`DisplayMap::place_region`] places a region in the scale frame, before
/// the frame cuts it, and by which placement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RegionPlacement {
    /// The region placed, the frame area's offset taken off: it may reach past the scale frame's
    /// edges, or lie wholly outside them.
    pub landing: Rect,
    pub by: PlacedBy,
}

/// A refusal under `display_map_unresolved` (model 392 §9.1): what could not be mapped, at
/// which step, for which delivered frame and which package base.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayMapUnresolved {
    pub problem: DisplayProblem,
    pub stage: DisplayLocation,
    pub frame: CaptureExtent,
    pub base: CaptureExtent,
}

impl DisplayMapUnresolved {
    /// `display_map_unresolved` with its `display_problem`, its `stage` and the frame's and
    /// the base's sizes. The caller adds its own `operation` and the target or operation id.
    pub fn outcome(&self) -> Outcome {
        Outcome::new(DisplayCode::MapUnresolved)
            .display_problem(self.problem)
            .stage(self.stage)
            .frame_width(self.frame.width())
            .frame_height(self.frame.height())
            .base_width(self.base.width())
            .base_height(self.base.height())
    }
}

/// Why [`DisplayMap::build`] refuses a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayMapError {
    /// `display_map_unresolved` (model 392 §9.1).
    Unresolved(DisplayMapUnresolved),
    /// The rule measures on the safe area and no insets were read (model 392 §4.5); the host
    /// reports it under its own `contained_task_geometry_unavailable`.
    SafeAreaUnavailable,
    /// The frame disagrees with the package's orientation and the display's rotation is
    /// unknown (model 392 §7, row 4); the host reports `contained_task_geometry_unknown`.
    RotationUnknown,
    /// The upright frame does not show its logical display: another aspect ratio, or a crop
    /// that is not the frame (model 392 §2.1, row 4); the host reports
    /// `contained_task_geometry_frame_display_mismatch`.
    FrameDisplayMismatch,
}

/// Workflow #392 DA-3 (model 392 v1.2 §6.7): the coordinates a backend that receives an input
/// takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InputCoordinates {
    /// The logical display's, as `adb input` and the touch protocols take them: a cropped frame's
    /// input gains the crop's offset.
    Display,
    /// The delivered frame's, as a backend that presses on a frame it captured takes them: a
    /// turned frame's input has the quarter turn undone.
    DeliveredFrame,
}

/// Workflow #392 DA-3: why an input cannot leave for the device under a map.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputMapError {
    /// `display_map_unresolved` at stage `display_input_map`: an input box with no width or no
    /// height (`collapsed`; Workflow #392 DA-2b-B fix round 1: a box less than one device pixel
    /// wide inward takes the pixel holding its centre instead), a point or a box outside the scale frame
    /// (`outside_frame`), or a vertical brake a turned frame cannot keep for a backend that takes
    /// frame coordinates (`orientation_mismatch`).
    Unresolved(DisplayMapUnresolved),
    /// A mapped point outside the device frame, or outside the device box its input box maps to
    /// (model 392 v1.2 §6.2, §9.3: the kernel's `contained_task_input_out_of_bounds`). Workflow
    /// #392 DA-NEAREST: only a point outside its own bound in the scale frame (its box, else the
    /// scale frame) is refused so; a point inside it is never refused for its rounding, and is
    /// never moved further than its bound's nearest device pixel.
    OutOfBounds,
}

/// Workflow #392 DA-NEAREST (`contracts/display-adapter.md` section 10, "Points"): where a point an
/// input sends must lie, in the scale frame and on the device. A point drawn in a box: that box cut
/// to the scale frame, and its inward device box. Any other point (a tap or a long press drawn in
/// no box, a brake's end): the scale frame and the device frame, upright.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct InputBound {
    scale: Rect,
    device: Rect,
    /// Workflow #392 DA-2b-B: the zones the box moved with, across and down, when they are not
    /// each point's own: an explicit anchor's, or under a translation the zones of the box's
    /// centre. A point drawn in the box moves with them, so it lands where it was drawn in the
    /// box. `None` for the frame's bound and under every map whose anchor area is the base, where
    /// every zone places a coordinate at the same place. Workflow #522 S4a: the zones of the anchor
    /// the caller gives the box ([`DisplayMap::device_input_anchored`]), when it gives one, under
    /// every map; and the frame's bound of a point drawn in no box carries the zones of the anchor
    /// given to that point.
    zones: Option<(Zone, Zone)>,
}

/// Workflow #392 DA-NEAREST: a point of an input in the scale frame, and the device pixel it is
/// sent at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PlacedPoint {
    scale: Point,
    device: Point,
}

/// Workflow #392 DA-3 (model 392 v1.2 §6.6): the map in effect when an input is sent was built
/// for a frame of another size than the frame the input was decided on: the geometry changed in
/// between (`display_map_stale`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayMapStale {
    /// The size of the frame the input was decided on.
    pub decided: CaptureExtent,
    /// The size of the frame the map in effect was built for.
    pub current: CaptureExtent,
}

impl DisplayMapStale {
    /// `display_map_stale` at stage `display_input_map` (its one registered value).
    pub fn outcome(&self) -> Outcome {
        Outcome::new(DisplayCode::MapStale).stage(DisplayLocation::InputMap)
    }
}

/// Workflow #392 DA-5ab: why an input made in base coordinates does not leave for the device
/// under a map ([`DisplayMap::send_input`]); nothing is sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputSendError {
    /// The input side does not send under this map, or the input does not map
    /// (`display_map_unresolved` at stage `display_input_map`).
    Unresolved(DisplayMapUnresolved),
    /// The input was decided on a frame of another size than the map's (`display_map_stale`).
    Stale(DisplayMapStale),
    /// A mapped point outside the device frame or its device box (the kernel's
    /// `contained_task_input_out_of_bounds`).
    OutOfBounds,
}

const NO_INSETS: CaptureInsets = CaptureInsets {
    left: 0,
    top: 0,
    right: 0,
    bottom: 0,
};

/// The display map M of one frame (model 392 §3.2, §4). It holds while the frame's size, the
/// display, the rotation, the crop, the insets, the rule and the base hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayMap {
    kind: DisplayMapKind,
    base: CaptureExtent,
    frame: CaptureExtent,
    turn: Option<QuarterTurn>,
    /// `s`, the factor across (the x axis).
    scale: Scale,
    /// Workflow #479 F-3b: the factor down (the y axis). `scale` itself on every map but that of a
    /// display within a pixel of the base's shape with no rule, where it is the height's own.
    height_scale: Scale,
    scale_extent: CaptureExtent,
    anchor_area: Rect,
    frame_offset: Point,
    scale_frame: CaptureExtent,
    crop: Option<CaptureFrameCrop>,
    rule: Option<DisplayRule>,
}

impl DisplayMap {
    /// Builds the map of one frame for a package of `base` size under the run's `rule` (the
    /// game's, or for a game that declares none its instance's, Workflow #392 DA-2b-B; `None`
    /// when neither declares a display layout).
    ///
    /// - The rotation table comes first; a turned frame swaps its sides.
    /// - The layout is measured on the logical display when the frame is a crop of it, else on
    ///   the upright frame, which must show its display.
    /// - Without a rule only a pure scale of the base with no insets in use maps; with one, `s`
    ///   is the scale area's height or width over the base's, or (Workflow #522 S1, `by`
    ///   `factor`) the factor the rule gives, measured on nothing. Workflow #479 F-3b: without a
    ///   rule a layout of the base's shape, exactly or within a pixel (`CaptureExtent::has_shape_of`),
    ///   is a pure scale with a factor of its own per axis, the layout's width over the base's
    ///   across and its height over the base's down; exactly proportional, the two are one.
    /// - `s` below 1 is refused (either factor). The scale space is the layout's size divided by
    ///   each axis's factor, to the nearest; insets and the crop's offset are divided the same way.
    pub fn build(
        base: CaptureExtent,
        observation: DisplayObservation,
        rule: Option<DisplayRule>,
    ) -> Result<Self, DisplayMapError> {
        let refuse = |problem: DisplayProblem| {
            DisplayMapError::Unresolved(DisplayMapUnresolved {
                problem,
                stage: DisplayLocation::MapBuild,
                frame: observation.frame,
                base,
            })
        };
        let turn = match orientation_disposition(
            base,
            observation.frame,
            observation.display,
            observation.rotation,
        ) {
            OrientationDisposition::AsDelivered => None,
            OrientationDisposition::Turn(turn) => Some(turn),
            OrientationDisposition::Mismatch => {
                return Err(refuse(DisplayProblem::OrientationMismatch));
            }
            OrientationDisposition::RotationUnknown => {
                return Err(DisplayMapError::RotationUnknown);
            }
        };
        let upright = match turn {
            Some(_) => swapped(observation.frame),
            None => observation.frame,
        };
        let source = match observation.crop {
            Some(crop) if crop_shows(crop, upright, observation.display) => observation.display,
            None if same_aspect(upright, observation.display) => upright,
            _ => return Err(DisplayMapError::FrameDisplayMismatch),
        };
        let insets_in_use = observation.insets.is_some_and(|insets| insets != NO_INSETS);
        let (scale, height_scale, anchor_insets) = match rule {
            None => {
                if insets_in_use || !source.has_shape_of(base) {
                    return Err(refuse(DisplayProblem::LayoutUndeclared));
                }
                // Workflow #479 F-3b: each axis by its own factor; of exactly the base's shape the
                // two reduce to one fraction, the map as before.
                (
                    Scale::reduced(source.width(), base.width()),
                    Scale::reduced(source.height(), base.height()),
                    NO_INSETS,
                )
            }
            Some(rule) => {
                let collapsed = refuse(DisplayProblem::Collapsed);
                let scale = match rule.scale_by {
                    // Workflow #522 S1: the factor given, taken as it is: no scale area is read.
                    // A rule by `factor` that gives none (no reader builds one: the configuration
                    // refuses it, `section_check`) has nothing to scale by.
                    DisplayScaleBy::Factor => rule.factor.ok_or(collapsed)?,
                    DisplayScaleBy::Height | DisplayScaleBy::Width => {
                        let scale_insets =
                            area_insets(rule.scale_area, observation.insets, source, collapsed)?;
                        let (measured, base_side) = if rule.scale_by == DisplayScaleBy::Height {
                            (
                                source
                                    .height()
                                    .checked_sub(scale_insets.top)
                                    .and_then(|rest| rest.checked_sub(scale_insets.bottom)),
                                base.height(),
                            )
                        } else {
                            (
                                source
                                    .width()
                                    .checked_sub(scale_insets.left)
                                    .and_then(|rest| rest.checked_sub(scale_insets.right)),
                                base.width(),
                            )
                        };
                        let measured = measured.filter(|side| *side > 0).ok_or(collapsed)?;
                        Scale::reduced(measured, base_side)
                    }
                };
                let anchor_insets =
                    area_insets(rule.anchor_area, observation.insets, source, collapsed)?;
                (scale, scale, anchor_insets)
            }
        };
        if scale.num < scale.den || height_scale.num < height_scale.den {
            return Err(refuse(DisplayProblem::ScaleBelowBase));
        }
        let scale_width = scale.down_nearest(i64::from(source.width()));
        let scale_height = height_scale.down_nearest(i64::from(source.height()));
        let scale_extent = extent_of(scale_width, scale_height)
            .ok_or_else(|| refuse(DisplayProblem::Collapsed))?;
        let left = scale.down_nearest(i64::from(anchor_insets.left));
        let top = height_scale.down_nearest(i64::from(anchor_insets.top));
        let right = scale.down_nearest(i64::from(anchor_insets.right));
        let bottom = height_scale.down_nearest(i64::from(anchor_insets.bottom));
        let anchor_area = Rect::new(
            left,
            top,
            scale_width - left - right,
            scale_height - top - bottom,
        );
        if anchor_area.width < 1 || anchor_area.height < 1 {
            return Err(refuse(DisplayProblem::Collapsed));
        }
        let (frame_offset, frame_width, frame_height) = match observation.crop {
            Some(crop) => (
                Point::new(
                    scale.down_nearest(i64::from(crop.x)),
                    height_scale.down_nearest(i64::from(crop.y)),
                ),
                scale.down_nearest(i64::from(crop.width)),
                height_scale.down_nearest(i64::from(crop.height)),
            ),
            None => (Point::new(0, 0), scale_width, scale_height),
        };
        let scale_frame = extent_of(frame_width, frame_height)
            .ok_or_else(|| refuse(DisplayProblem::Collapsed))?;
        let base_area = Rect::new(0, 0, i64::from(base.width()), i64::from(base.height()));
        let kind = if scale_extent != base || anchor_area != base_area {
            DisplayMapKind::Translate
        } else if scale.is_one() && height_scale.is_one() {
            DisplayMapKind::Identity
        } else {
            DisplayMapKind::Scale
        };
        Ok(Self {
            kind,
            base,
            frame: observation.frame,
            turn,
            scale,
            height_scale,
            scale_extent,
            anchor_area,
            frame_offset,
            scale_frame,
            crop: observation.crop,
            rule,
        })
    }

    pub const fn kind(&self) -> DisplayMapKind {
        self.kind
    }

    /// The package's base size.
    pub const fn base(&self) -> CaptureExtent {
        self.base
    }

    /// The frame's size as the backend delivered it.
    pub const fn frame(&self) -> CaptureExtent {
        self.frame
    }

    /// The quarter turn that brought the frame upright, if any.
    pub const fn turn(&self) -> Option<QuarterTurn> {
        self.turn
    }

    /// `s`, the factor across: the layout's width over the base's without a rule.
    pub const fn scale(&self) -> Scale {
        self.scale
    }

    /// Workflow #479 F-3b: the factor down. [`Self::scale`] itself, but on a display within a
    /// pixel of the base's shape with no rule, where it is the layout's height over the base's.
    pub const fn height_scale(&self) -> Scale {
        self.height_scale
    }

    /// The scale space: the whole layout (the logical display of a crop) divided by `s`.
    pub const fn scale_extent(&self) -> CaptureExtent {
        self.scale_extent
    }

    /// The area the nine anchors lie on, in the scale space.
    pub const fn anchor_area(&self) -> Rect {
        self.anchor_area
    }

    /// The scale frame's size: the frame divided by `s`, the size recognition sees.
    pub const fn scale_frame_extent(&self) -> CaptureExtent {
        self.scale_frame
    }

    /// The part of the scale space the frame covers (a crop's offset, divided by `s`).
    pub fn frame_area(&self) -> Rect {
        Rect::new(
            self.frame_offset.x,
            self.frame_offset.y,
            i64::from(self.scale_frame.width()),
            i64::from(self.scale_frame.height()),
        )
    }

    /// The whole scale frame, the region of `full_frame`.
    pub fn full_frame(&self) -> Rect {
        Rect::new(
            0,
            0,
            i64::from(self.scale_frame.width()),
            i64::from(self.scale_frame.height()),
        )
    }

    pub const fn crop(&self) -> Option<CaptureFrameCrop> {
        self.crop
    }

    pub const fn rule(&self) -> Option<DisplayRule> {
        self.rule
    }

    /// Whether the map was built under a declared display layout rule: the game's
    /// `display-layout.json`, or (Workflow #392 DA-2b-B) for a game that declares none the rule
    /// its instance declares in the configuration (`instance.<id>.display_layout.*`).
    pub const fn declared(&self) -> bool {
        self.rule.is_some()
    }

    /// Whether the scale frame is the delivered frame itself (Workflow #392 DA-2a): the
    /// identity, with no crop and no turn. Only then are the frame's pixels, base coordinates
    /// and input coordinates one space.
    pub fn is_plain_identity(&self) -> bool {
        self.kind == DisplayMapKind::Identity && self.crop.is_none() && self.turn.is_none()
    }

    /// The map as a task geometry record's `display_map` (Workflow #392 DA-2a, register §1.25
    /// X7): its kind, `s`, the scale space, the base, and the rule it was measured by. Without a
    /// declaration that is the rule the map was built by: the width over the base's, on the
    /// screen, the anchors on the screen (Workflow #479 F-3b: so a display within a pixel of the
    /// base's shape names the width's factor; its height's is the frame's height over the base's,
    /// and no member is added). A rule that measures on the safe area names a
    /// declaration as its insets' source: Workflow #392 DA-4b-D (Alice's ruling 69) reads no
    /// device's cutout, so the only insets a frame's geometry carries are the declared ones (an
    /// emulator's 0 included). Workflow #522 S1: a rule by `factor` names `factor`, its factor as
    /// `s`, and no scale area, which nothing was measured on.
    pub fn record(&self) -> TaskGeometryDisplayMap {
        let rule = self.rule.unwrap_or(DisplayRule {
            scale_by: DisplayScaleBy::Width,
            scale_area: DisplayArea::Screen,
            anchor_area: DisplayArea::Screen,
            factor: None,
        });
        let scale_area = (rule.scale_by != DisplayScaleBy::Factor).then_some(rule.scale_area);
        let safe_area =
            scale_area == Some(DisplayArea::SafeArea) || rule.anchor_area == DisplayArea::SafeArea;
        TaskGeometryDisplayMap {
            kind: self.kind,
            scale_num: self.scale.num,
            scale_den: self.scale.den,
            scale_width: self.scale_extent.width(),
            scale_height: self.scale_extent.height(),
            base_width: self.base.width(),
            base_height: self.base.height(),
            scale_by: rule.scale_by,
            scale_area,
            anchor_area: rule.anchor_area,
            insets_source: safe_area.then_some(DisplayInsetsSource::Declared),
            declared: self.rule.is_some(),
        }
    }

    /// A base region in the scale frame (model 392 §4.4, §5.2): each corner by the anchor of
    /// its own zone, or the whole region with `anchor`, then cut to the frame. Workflow #392
    /// DA-2b-A: under a translation a positional region without an anchor moves whole with the
    /// zone of its centre ([`Zone::of_centre`]) and keeps its size.
    ///
    /// Refused as `collapsed` when no width or height is left and as `outside_frame` when nothing
    /// of it lies in the frame; `straddles_zones` is no longer given (DA-2b-A). Workflow #522 S1:
    /// a search hint without an anchor is, along each axis, the envelope of the region moved whole
    /// by its first corner's zone and by its far corner's: corner by corner under a room of at least
    /// 0, as before; under a negative room never smaller than the region, so only a region with no
    /// width or height is `collapsed`. Workflow #522 S3a: under a rule by `factor` such a search
    /// hint is, along each axis, the envelope of the region moved whole by the start's zone, the
    /// middle's and the end's (the start's and the end's suffice: the middle's move lies between
    /// them), whatever its corners' zones: the region grown by |room| towards the room's side, then
    /// cut to the frame. Positional regions and every rule by `height` or `width` are as before.
    ///
    /// Workflow #522 S4a: with an `anchor` the region moves whole with it and keeps its size, under
    /// every rule. A search hint so placed is not grown by S3a and is cut to the frame, refused
    /// `outside_frame` only when nothing of it lies there, as before. A positional region so placed
    /// is placed strictly: it must lie wholly inside the scale frame, else `outside_frame`, and is
    /// never cut. Without an anchor every region is placed as before, byte for byte.
    pub fn map_region(
        &self,
        region: Rect,
        anchor: Option<Anchor>,
        class: RegionClass,
    ) -> Result<Rect, DisplayMapUnresolved> {
        self.region_in_frame(
            region,
            anchor,
            class == RegionClass::Positional,
            DisplayLocation::RegionMap,
        )
    }

    /// Workflow #522 C (the coordinator's rulings of 12-20 on the layout boxes row): where
    /// [`Self::map_region`] places `region` with `anchor` as `class`, before the frame cuts it, and
    /// by which placement: the one placement it and [`Self::map_input_box`] cut to the frame (or, a
    /// positional box with an anchor, place strictly), not a second. Refused as `collapsed` (stage
    /// `display_region_map`) where they refuse it so, a region with no width or height; it is never
    /// refused for where it lands.
    pub fn place_region(
        &self,
        region: Rect,
        anchor: Option<Anchor>,
        class: RegionClass,
    ) -> Result<RegionPlacement, DisplayMapUnresolved> {
        self.landing(
            region,
            anchor,
            class == RegionClass::Positional,
            DisplayLocation::RegionMap,
        )
    }

    /// A base input box in device-frame pixels (model 392 §6.1): mapped as a positional region,
    /// then rounded inward so it never grows on the device. Every refusal is at the stage
    /// `display_input_map`. Workflow #522 S4a: with an `anchor` it is placed strictly, as every
    /// positional region with one is ([`Self::map_region`]): `outside_frame` unless it lies wholly
    /// inside the scale frame.
    pub fn map_input_box(
        &self,
        region: Rect,
        anchor: Option<Anchor>,
    ) -> Result<Rect, DisplayMapUnresolved> {
        self.input_bound(region, anchor).map(|bound| bound.device)
    }

    /// Workflow #392 DA-NEAREST: a base input box as a point's bound: in the scale frame (mapped as
    /// a positional region and cut to the frame) and on the device (rounded inward), refused as
    /// [`Self::map_input_box`] refuses it.
    fn input_bound(
        &self,
        region: Rect,
        anchor: Option<Anchor>,
    ) -> Result<InputBound, DisplayMapUnresolved> {
        let scale = self.region_in_frame(region, anchor, true, DisplayLocation::InputMap)?;
        // Workflow #392 DA-2b-B: the zones the whole box moved with, which its points take.
        let zones = match anchor {
            Some(anchor) => Some(anchor.zones()),
            None if self.kind == DisplayMapKind::Translate => Some((
                Zone::of_centre(region.x, region.width, self.base.width()),
                Zone::of_centre(region.y, region.height, self.base.height()),
            )),
            None => None,
        };
        Ok(InputBound {
            scale,
            device: self.device_input_box(scale)?,
            zones,
        })
    }

    /// A base point in the scale frame, by the anchor of its own zone or by `anchor`; refused
    /// as `outside_frame` (stage `display_input_map`) when it falls outside the frame.
    pub fn map_point(
        &self,
        point: Point,
        anchor: Option<Anchor>,
    ) -> Result<Point, DisplayMapUnresolved> {
        self.map_point_with(point, anchor.map(Anchor::zones))
    }

    /// [`Self::map_point`] with the zones `zones` in place of the point's own (Workflow #392
    /// DA-2b-B: the zones of the box the point was drawn in).
    fn map_point_with(
        &self,
        point: Point,
        zones: Option<(Zone, Zone)>,
    ) -> Result<Point, DisplayMapUnresolved> {
        let (zone_x, zone_y) = zones.unwrap_or_else(|| {
            (
                Zone::of(point.x, self.base.width()),
                Zone::of(point.y, self.base.height()),
            )
        });
        let x = self.place_x(point.x, zone_x) - self.frame_offset.x;
        let y = self.place_y(point.y, zone_y) - self.frame_offset.y;
        let inside = (0..i64::from(self.scale_frame.width())).contains(&x)
            && (0..i64::from(self.scale_frame.height())).contains(&y);
        if inside {
            Ok(Point::new(x, y))
        } else {
            Err(self.unresolved(DisplayProblem::OutsideFrame, DisplayLocation::InputMap))
        }
    }

    /// A scale-frame point in device-frame pixels, to the nearest (model 392 §4.6); each axis by
    /// its own factor (Workflow #479 F-3b).
    pub fn device_point(&self, point: Point) -> Point {
        Point::new(
            self.scale.up_nearest(point.x),
            self.height_scale.up_nearest(point.y),
        )
    }

    /// A length in base pixels (a brake, `cross_px`, `delta`, `min_segment_px`) in device-frame
    /// pixels, to the nearest; the caller then holds it to its own bounds. It takes the width's
    /// factor `s` ([`Self::scale`]) alone, whichever way the length runs. Workflow #479 F-3b: on a
    /// display within a pixel of the base's shape with no rule the height's factor
    /// ([`Self::height_scale`]) differs from `s`, and this function does not use it; a length down
    /// that [`Self::device_input`] converts (the vertical brake, the drag's brake) takes the
    /// height's factor there.
    pub fn device_length(&self, length: i64) -> i64 {
        self.scale.up_nearest(length)
    }

    /// A scale-frame input box in device-frame pixels, rounded inward: the left and top edges
    /// up, the right and bottom edges down. Workflow #392 DA-2b-B fix round 1 (the coordinator's
    /// ruling of 2026-12-03, replacing DA-NEAREST's "a box with no whole device pixel stays
    /// `collapsed`"): along each axis on its own, a box that keeps no whole device pixel inward
    /// takes the one device pixel holding the centre of its exact device range
    /// ([`device_input_span`]); every factor being at least 1, a box at least one pixel long has
    /// an exact range at least one device pixel long, so that pixel's centre lies in the range.
    /// Refused as `collapsed` (stage `display_input_map`) only for a box with no width or no
    /// height. Since 0.12.200 a box that lies wholly in the scale frame ends at the device frame's
    /// far edges at the latest ([`Self::far_edges`]), its centre's pixel being the frame's last one
    /// there.
    pub fn device_input_box(&self, rect: Rect) -> Result<Rect, DisplayMapUnresolved> {
        let (across, down) = self.far_edges(rect);
        match (
            device_input_span(self.scale, rect.x, rect.width, across),
            device_input_span(self.height_scale, rect.y, rect.height, down),
        ) {
            (Some((left, width)), Some((top, height))) => Ok(Rect::new(left, top, width, height)),
            _ => Err(self.unresolved(DisplayProblem::Collapsed, DisplayLocation::InputMap)),
        }
    }

    /// A scale-frame evidence or projection box in device-frame pixels, rounded outward: the
    /// left and top edges down, the right and bottom edges up, so it covers what it found. Since
    /// 0.12.200 a box that lies wholly in the scale frame ends at the device frame's far edges at
    /// the latest ([`Self::far_edges`]).
    pub fn device_evidence_box(&self, rect: Rect) -> Rect {
        let (across, down) = self.far_edges(rect);
        let left = self.scale.up_floor(rect.x);
        let top = self.height_scale.up_floor(rect.y);
        let right = self.scale.up_ceil(rect.right()).min(across);
        let bottom = self.height_scale.up_ceil(rect.bottom()).min(down);
        Rect::new(left, top, right - left, bottom - top)
    }

    /// Since 0.12.200 (`contracts/display-adapter.md` section 5, "The far edges"): the device
    /// pixels, across and down, that the device box of the scale-frame box `rect` ends at the
    /// latest: the device frame's own for a box that lies wholly in the scale frame. The scale
    /// frame's sides are the device frame's divided by `s` to the nearest pixel, up as well as down,
    /// so its far edge times `s` lies up to `s / 2` past the device frame; a box that is legal in the
    /// scale frame stays legal on the device. A box that leaves the scale frame has no such end: its
    /// device box says that it left.
    fn far_edges(&self, rect: Rect) -> (i64, i64) {
        let scale = self.full_frame();
        let inside = rect_contains(scale, Point::new(rect.x, rect.y))
            && rect.right() <= scale.right()
            && rect.bottom() <= scale.bottom();
        if inside {
            let device = self.upright_frame();
            (i64::from(device.width()), i64::from(device.height()))
        } else {
            (i64::MAX, i64::MAX)
        }
    }

    /// A device-frame point back in the scale frame, to the nearest (the reverse mapping), each
    /// axis by its own factor.
    pub fn scale_frame_point(&self, point: Point) -> Point {
        Point::new(
            self.scale.down_nearest(point.x),
            self.height_scale.down_nearest(point.y),
        )
    }

    /// A device-frame box back in the scale frame, each edge to the nearest.
    pub fn scale_frame_box(&self, rect: Rect) -> Rect {
        let left = self.scale.down_nearest(rect.x);
        let top = self.height_scale.down_nearest(rect.y);
        let right = self.scale.down_nearest(rect.right());
        let bottom = self.height_scale.down_nearest(rect.bottom());
        Rect::new(left, top, right - left, bottom - top)
    }

    /// A device-frame point in logical-display coordinates, what a backend that takes display
    /// coordinates receives (model 392 §4.7, §6.7): the crop's offset added back.
    pub fn display_point(&self, point: Point) -> Point {
        match self.crop {
            Some(crop) => Point::new(point.x + i64::from(crop.x), point.y + i64::from(crop.y)),
            None => point,
        }
    }

    /// A device-frame point of the upright frame in the frame as delivered, what a backend
    /// that takes frame coordinates receives (model 392 §6.7): the quarter turn undone.
    pub fn delivered_point(&self, point: Point) -> Point {
        match self.turn {
            Some(turn) => turn.undo_point(point, self.frame),
            None => point,
        }
    }

    /// Workflow #392 DA-3 (`contracts/display-adapter.md` section 10): whether this Runtime sends
    /// an input under this map. The input side sends under the maps the capture side admits
    /// (section 8), the identity and a pure scale; under any other map it refuses with the token
    /// the frame gate gives that map: a turned frame `orientation_mismatch`, a translation or a
    /// cropped frame `translation_unsupported` (until DA-2b admits them). Every refusal is at stage
    /// `display_input_map`, with the frame's and the base's sizes. Workflow #392 DA-3b: the answer
    /// is the same for every kind of input. A vertical-brake drag under an admitted scale other
    /// than 1 is no longer refused for its brake: it leaves as a drag with a pause and a brake
    /// ([`Self::device_input`]). Workflow #392 DA-NEAREST: every pure scale is admitted, each
    /// axis's factor whatever it is (1334x750: 667/640 and 25/24; 5/4), where DA-3 fix 1 admitted
    /// only the factors whose double is whole and refused every other `input_scale_unsupported`: a
    /// point that rounds outside its device box now goes to the box's nearest pixel
    /// ([`Self::device_input`]), so no point is refused for which point was drawn. Workflow #392
    /// DA-2b-B: a translation of an uncropped, upright frame whose anchor area holds the base
    /// ([`Self::anchors_hold_the_base`]), the translations the kernel's frame gate admits, is
    /// admitted too; a translation whose anchor area is smaller than the base along either axis
    /// was still `translation_unsupported`, as at the frame gate. Workflow #522 S1 (the
    /// coordinator's ruling of 12-14, item 3): every translation of an uncropped, upright frame is
    /// admitted, its room negative or not, as the frame gate admits it; a cropped frame is still
    /// `translation_unsupported` and a turned frame `orientation_mismatch`.
    pub fn admit_input(&self, _action: &InputAction) -> Result<(), DisplayMapUnresolved> {
        let problem = if self.turn.is_some() {
            Some(DisplayProblem::OrientationMismatch)
        } else if self.crop.is_some() {
            Some(DisplayProblem::TranslationUnsupported)
        } else {
            None
        };
        match problem {
            Some(problem) => Err(self.unresolved(problem, DisplayLocation::InputMap)),
            None => Ok(()),
        }
    }

    /// Workflow #392 DA-3 (model 392 v1.2 §6.6): whether this map, in effect when an input is
    /// sent, is the map of the frame the input was decided on, a frame of the size `decided`.
    /// Under the maps the input side sends (the identity and a pure scale) a frame's size decides
    /// its map, so a frame of another size means the geometry changed after that frame was taken:
    /// `display_map_stale`, and the input is not sent.
    pub fn current_for(&self, decided: CaptureExtent) -> Result<(), DisplayMapStale> {
        if decided == self.frame {
            Ok(())
        } else {
            Err(DisplayMapStale {
                decided,
                current: self.frame,
            })
        }
    }

    /// Workflow #392 DA-2b-A fix round 1, DA-2b-B (`contracts/display-adapter.md` section 8,
    /// "Translations"): whether the anchor area is at least the base along both axes. The
    /// identity and a pure scale have the base itself as their anchor area. On an uncropped frame
    /// whose anchor area holds the base every box of positive size inside the base is placed
    /// inside the scale frame, a positional box with its own size and a search hint with at least
    /// its own, so no placement is refused. Workflow #522 S1: no gate reads it any more; a
    /// translation whose room is negative along an axis is admitted too, its search hints never
    /// smaller than themselves and its positional boxes keeping their size, cut where they leave
    /// the scale frame.
    pub fn anchors_hold_the_base(&self) -> bool {
        self.anchor_area.width >= i64::from(self.base.width())
            && self.anchor_area.height >= i64::from(self.base.height())
    }

    /// Workflow #392 DA-2b-B (`contracts/display-adapter.md` section 10, "Found boxes"): a box
    /// found on the scale frame (a template's match, a located text, a candidate's click placed
    /// from its anchor's match) as the base box an input is drawn in: the one box of its size the
    /// map moves, whole with the zone of its centre ([`Self::map_input_box`]'s placement), onto
    /// it, so that an input drawn in it lands where the box was found. Under every map but a
    /// translation the scale frame is the base and the box is itself. Along each axis at most one
    /// zone puts the box there (each zone places the centres of its third at its own stretch of
    /// the scale space, and the stretches do not overlap when the anchor area holds the base); a
    /// box whose centre lies between two stretches, in the room the nine-grid gives no base box,
    /// has no such base box.
    ///
    /// Workflow #392 DA-2b-B fix round 1 (the coordinator's ruling): such a box is not refused
    /// while a part of it has one. Along each axis on its own, the box is cut from one end only,
    /// by as little as can be (from its end first, then from its start, at a tie the end's), to
    /// the longest part that one base span of its length, moved whole with the zone of its
    /// centre, lands on, and that base span is the input's ([`unplace_span`]): an input drawn in
    /// it lands inside the box as found. A box with a base box of its own size is answered as
    /// before, byte for byte. Only a box no part of which has one along an axis (wholly in the
    /// room between two zones' stretches) is `display_map_unresolved` (`between_zones`) at stage
    /// `display_input_map`.
    ///
    /// Workflow #522 S1 (the coordinator's ruling of 12-14, item 5): along an axis whose room is
    /// negative the stretches overlap (each zone's moved back by half the room or all of it), so a
    /// found box may have a base box of its size in two zones: the first of start, middle and end
    /// is taken. Either moves whole, with the zone of its centre, onto the box as found, so an input
    /// drawn in it lands where the box was found; on such an axis the stretches leave no room
    /// between them.
    pub fn base_input_box(&self, found: Rect) -> Result<Rect, DisplayMapUnresolved> {
        if self.kind != DisplayMapKind::Translate {
            return Ok(found);
        }
        let between = || self.unresolved(DisplayProblem::BetweenZones, DisplayLocation::InputMap);
        let (x, width) = unplace_span(
            found.x + self.frame_offset.x,
            found.width,
            self.anchor_area.x,
            self.anchor_area.width,
            self.base.width(),
        )
        .ok_or_else(between)?;
        let (y, height) = unplace_span(
            found.y + self.frame_offset.y,
            found.height,
            self.anchor_area.y,
            self.anchor_area.height,
            self.base.height(),
        )
        .ok_or_else(between)?;
        Ok(Rect::new(x, y, width, height))
    }

    /// Workflow #392 DA-2b-B fix round 1 (`contracts/display-adapter.md` section 10, "Found
    /// boxes"): the base point a `target_center` tap takes for `placed`, the box of the scale
    /// frame its (cut) base box was placed at: the base point the map places, by its own zone,
    /// at the box's centre `(x + width / 2, y + height / 2)` when one is ([`Self::base_point`]);
    /// else, along each axis on its own, the one it places at the coordinate of the box nearest
    /// that centre that one is placed at, the earlier at a tie ([`unplace_near`]), so the tap lands
    /// inside the box. Under every map but a translation the box's centre itself. A box no coordinate of
    /// which is placed along an axis is `display_map_unresolved` (`between_zones`) at stage
    /// `display_input_map`.
    pub fn base_point_in(&self, placed: Rect) -> Result<Point, DisplayMapUnresolved> {
        let centre = Point::new(placed.x + placed.width / 2, placed.y + placed.height / 2);
        if self.kind != DisplayMapKind::Translate {
            return Ok(centre);
        }
        let between = || self.unresolved(DisplayProblem::BetweenZones, DisplayLocation::InputMap);
        let x = unplace_near(
            centre.x + self.frame_offset.x,
            (
                placed.x + self.frame_offset.x,
                placed.right() + self.frame_offset.x,
            ),
            self.anchor_area.x,
            self.anchor_area.width,
            self.base.width(),
        )
        .ok_or_else(between)?;
        let y = unplace_near(
            centre.y + self.frame_offset.y,
            (
                placed.y + self.frame_offset.y,
                placed.bottom() + self.frame_offset.y,
            ),
            self.anchor_area.y,
            self.anchor_area.height,
            self.base.height(),
        )
        .ok_or_else(between)?;
        Ok(Point::new(x, y))
    }

    /// Workflow #522 S4a (`contracts/display-adapter.md` section 10, "Found boxes"): a box found on
    /// the scale frame as the base box an input is drawn in, when the caller gives the `anchor` the
    /// box moves with: the one box of its size the anchor's zones move onto it, whole, so that an
    /// input drawn in it with that anchor lands where the box was found. Along each axis one zone is
    /// given, so there is no room between stretches: never `between_zones`, never cut. Under every
    /// map but a translation the box is itself. Without an anchor, [`Self::base_input_box`], byte
    /// for byte.
    pub fn base_input_box_anchored(
        &self,
        found: Rect,
        anchor: Option<Anchor>,
    ) -> Result<Rect, DisplayMapUnresolved> {
        let Some(anchor) = anchor else {
            return self.base_input_box(found);
        };
        if self.kind != DisplayMapKind::Translate {
            return Ok(found);
        }
        let (zone_x, zone_y) = anchor.zones();
        Ok(Rect::new(
            found.x + self.frame_offset.x - self.place_x(0, zone_x),
            found.y + self.frame_offset.y - self.place_y(0, zone_y),
            found.width,
            found.height,
        ))
    }

    /// Workflow #522 S4a (`contracts/display-adapter.md` section 10, "Found boxes"): the base point a
    /// `target_center` tap takes for `placed`, the box of the scale frame its base box was placed at,
    /// when the caller gives the `anchor` the tap moves with: the base point the anchor's zones place
    /// at the box's centre `(x + width / 2, y + height / 2)`. One zone per axis: never
    /// `between_zones`. Under every map but a translation the box's centre itself. Without an
    /// anchor, [`Self::base_point_in`], byte for byte.
    pub fn base_point_in_anchored(
        &self,
        placed: Rect,
        anchor: Option<Anchor>,
    ) -> Result<Point, DisplayMapUnresolved> {
        let Some(anchor) = anchor else {
            return self.base_point_in(placed);
        };
        let centre = Point::new(placed.x + placed.width / 2, placed.y + placed.height / 2);
        if self.kind != DisplayMapKind::Translate {
            return Ok(centre);
        }
        let (zone_x, zone_y) = anchor.zones();
        Ok(Point::new(
            centre.x + self.frame_offset.x - self.place_x(0, zone_x),
            centre.y + self.frame_offset.y - self.place_y(0, zone_y),
        ))
    }

    /// Workflow #392 DA-2b-B: a point found on the scale frame (the centre of a found box a
    /// `target_center` click taps) as the base point the map places there by its own zone
    /// ([`Self::map_point`]); itself under every map but a translation. A point in the room
    /// between two zones' stretches is `display_map_unresolved` (`between_zones`) at stage
    /// `display_input_map`, as for [`Self::base_input_box`].
    pub fn base_point(&self, found: Point) -> Result<Point, DisplayMapUnresolved> {
        if self.kind != DisplayMapKind::Translate {
            return Ok(found);
        }
        let between = || self.unresolved(DisplayProblem::BetweenZones, DisplayLocation::InputMap);
        let x = unplace(
            found.x + self.frame_offset.x,
            self.anchor_area.x,
            self.anchor_area.width,
            self.base.width(),
            |x| Zone::of(x, self.base.width()),
        )
        .ok_or_else(between)?;
        let y = unplace(
            found.y + self.frame_offset.y,
            self.anchor_area.y,
            self.anchor_area.height,
            self.base.height(),
            |y| Zone::of(y, self.base.height()),
        )
        .ok_or_else(between)?;
        Ok(Point::new(x, y))
    }

    /// Workflow #392 DA-5ab (`contracts/display-adapter.md` sections 10 and 11): the one exit an
    /// input made in base coordinates takes to the device, a run's (DA-3) and a Lab operation's
    /// alike: the input side must send under this map ([`Self::admit_input`]), the map must be
    /// the one of the frame the input was decided on when that frame's size `decided` is known
    /// ([`Self::current_for`]), and the input then leaves in the logical display's coordinates
    /// ([`Self::device_input`], each point inside the device box of its input box in `boxes`).
    pub fn send_input(
        &self,
        action: &InputAction,
        boxes: &[Rect],
        decided: Option<CaptureExtent>,
    ) -> Result<InputAction, InputSendError> {
        self.send_input_anchored(action, boxes, &[], decided)
    }

    /// Workflow #522 S4a (`contracts/display-adapter.md` section 10, "Points"): [`Self::send_input`]
    /// with the anchors the caller gives the input's boxes and points, `anchors[i]` for the box
    /// `boxes[i]` or, where the step drew its `i`-th point in no box, for that point
    /// ([`Self::device_input_anchored`]). An empty `anchors`, or `None` in every place, is
    /// [`Self::send_input`] byte for byte.
    pub fn send_input_anchored(
        &self,
        action: &InputAction,
        boxes: &[Rect],
        anchors: &[Option<Anchor>],
        decided: Option<CaptureExtent>,
    ) -> Result<InputAction, InputSendError> {
        self.admit_input(action)
            .map_err(InputSendError::Unresolved)?;
        if let Some(decided) = decided {
            self.current_for(decided).map_err(InputSendError::Stale)?;
        }
        self.device_input_anchored(action, boxes, anchors, InputCoordinates::Display)
            .map_err(|error| match error {
                InputMapError::Unresolved(refusal) => InputSendError::Unresolved(refusal),
                InputMapError::OutOfBounds => InputSendError::OutOfBounds,
            })
    }

    /// Workflow #392 DA-3 (model 392 v1.2 §4.6, §6.1, §6.2, §6.4, §6.7): `action`, made in base
    /// coordinates, as it leaves for the device.
    ///
    /// - Each point goes into the scale frame by the anchor of its own zone (outside it:
    ///   `outside_frame`), then to the device frame to the nearest, `round_half_up(v · s)`.
    /// - A mapped point must lie inside the device frame and, when it was drawn in a box, inside
    ///   the device box that box maps to (inward). `boxes` are the input boxes the step drew its
    ///   points in, in order (a tap's or a long press's one, a drag's press and end); none for a
    ///   point. Workflow #392 DA-NEAREST: a point inside its box in the scale frame (a point
    ///   drawn in no box, and a brake's end: inside the scale frame) whose nearest pixel falls
    ///   outside the device box (the device frame) goes to the device box's nearest pixel, along
    ///   each axis on its own, at most one device pixel; a point outside it is
    ///   [`InputMapError::OutOfBounds`] and is not moved.
    /// - A length (a vertical drag's brake, the cross of a drag's brake) is
    ///   `round_half_up(|v| · s)` with its sign, from the point it starts at as that point is
    ///   sent; a path drag's own box maps inward and holds all its points.
    /// - Durations, holds, slopes and the number of points never change.
    /// - The points then take the backend's `coordinates`: a cropped frame's gain the crop's
    ///   offset (display coordinates), a turned frame's have the turn undone (frame coordinates).
    /// - Workflow #392 DA-3b: every input keeps its kind but one. Under a scale other than 1 a
    ///   vertical-brake drag leaves as a drag with a pause and a brake: its press and corner
    ///   mapped as above, its brake's end `round_half_up(brake · s)` straight above the corner
    ///   (above the scale frame: [`InputMapError::OutOfBounds`]), its horizontal duration, corner
    ///   hold and brake duration as the drag's, pause and brake durations. Under a scale of 1 it
    ///   leaves as a vertical-brake drag.
    ///
    /// Keys, text and the reset carry no coordinate and leave as they are.
    pub fn device_input(
        &self,
        action: &InputAction,
        boxes: &[Rect],
        coordinates: InputCoordinates,
    ) -> Result<InputAction, InputMapError> {
        self.device_input_anchored(action, boxes, &[], coordinates)
    }

    /// Workflow #522 S4a (`contracts/display-adapter.md` section 10, "Points"): [`Self::device_input`]
    /// with the anchors the caller gives the input, in the order of its points: `anchors[i]` for the
    /// `i`-th point's box `boxes[i]` (a tap's or a long press's one, a drag's press and end or
    /// corner; a path drag's own box is the first), or for the `i`-th point itself where the step
    /// drew it in no box. A box with an anchor is placed with it strictly ([`Self::map_input_box`]:
    /// wholly inside the scale frame, else `outside_frame` and nothing is sent) and its points move
    /// with the anchor's zones; a point drawn in no box with an anchor moves with the anchor's zones,
    /// bound by the frame. A brake's end follows its corner as before. Where `anchors` gives none (an
    /// empty slice, a `None`, a shorter slice), the box's or the point's own zones as before, byte for
    /// byte.
    pub fn device_input_anchored(
        &self,
        action: &InputAction,
        boxes: &[Rect],
        anchors: &[Option<Anchor>],
        coordinates: InputCoordinates,
    ) -> Result<InputAction, InputMapError> {
        Ok(match action {
            InputAction::Tap { x, y } => {
                let press = self.device_input_point(*x, *y, self.drawn_box(boxes, anchors, 0)?)?;
                let (x, y) = self.sent_point(press.device, coordinates)?;
                InputAction::Tap { x, y }
            }
            InputAction::LongTap { x, y, duration_ms } => {
                let press = self.device_input_point(*x, *y, self.drawn_box(boxes, anchors, 0)?)?;
                let (x, y) = self.sent_point(press.device, coordinates)?;
                InputAction::LongTap {
                    x,
                    y,
                    duration_ms: *duration_ms,
                }
            }
            InputAction::Swipe {
                x1,
                y1,
                x2,
                y2,
                duration_ms,
            } => {
                let start =
                    self.device_input_point(*x1, *y1, self.drawn_box(boxes, anchors, 0)?)?;
                let end = self.device_input_point(*x2, *y2, self.drawn_box(boxes, anchors, 1)?)?;
                let (x1, y1) = self.sent_point(start.device, coordinates)?;
                let (x2, y2) = self.sent_point(end.device, coordinates)?;
                InputAction::Swipe {
                    x1,
                    y1,
                    x2,
                    y2,
                    duration_ms: *duration_ms,
                }
            }
            InputAction::SingleTouchDragWithVerticalBrakeV1 {
                x1,
                y1,
                x2,
                y2,
                horizontal_duration_ms,
                corner_hold_ms,
                brake_distance_px,
                brake_duration_ms,
                slope_in,
                slope_out,
                ..
            } => {
                // The brake runs up the upright frame; a quarter turn undone for frame
                // coordinates would make it run across, which this drag cannot say.
                if coordinates == InputCoordinates::DeliveredFrame && self.turn.is_some() {
                    return Err(InputMapError::Unresolved(self.unresolved(
                        DisplayProblem::OrientationMismatch,
                        DisplayLocation::InputMap,
                    )));
                }
                let start =
                    self.device_input_point(*x1, *y1, self.drawn_box(boxes, anchors, 0)?)?;
                let corner =
                    self.device_input_point(*x2, *y2, self.drawn_box(boxes, anchors, 1)?)?;
                // The brake runs along the frame's height: the height's factor (Workflow #479
                // F-3b; `s` itself on every map but a display within a pixel of the base's shape).
                let brake = self.height_scale.up_nearest(i64::from(*brake_distance_px));
                // Workflow #392 DA-NEAREST: the end is bound by the frame, in the scale frame
                // the brake above the corner.
                let end = self.kept_within(
                    Point::new(
                        corner.scale.x,
                        corner.scale.y - i64::from(*brake_distance_px),
                    ),
                    Point::new(corner.device.x, corner.device.y - brake),
                    self.frame_bound(),
                )?;
                let (x1, y1) = self.sent_point(start.device, coordinates)?;
                let (x2, y2) = self.sent_point(corner.device, coordinates)?;
                let (x3, y3) = self.sent_point(end, coordinates)?;
                if self.scale.is_one() && self.height_scale.is_one() {
                    InputAction::SingleTouchDragWithVerticalBrakeV1 {
                        x1,
                        y1,
                        x2,
                        y2,
                        x3,
                        y3,
                        horizontal_duration_ms: *horizontal_duration_ms,
                        corner_hold_ms: *corner_hold_ms,
                        brake_distance_px: narrow(brake)?,
                        brake_duration_ms: *brake_duration_ms,
                        slope_in: *slope_in,
                        slope_out: *slope_out,
                    }
                } else {
                    // Workflow #392 DA-3b: the interface holds this kind's brake at 100 pixels;
                    // under a scale the brake is not 100 device pixels, so the drag leaves as the
                    // kind the device performs with the same events.
                    vertical_brake_as_paused_drag(
                        [(x1, y1), (x2, y2), (x3, y3)],
                        *horizontal_duration_ms,
                        *corner_hold_ms,
                        *brake_duration_ms,
                    )
                }
            }
            InputAction::SingleTouchDragWithPauseAndBrakeV1 {
                x1,
                y1,
                x2,
                y2,
                drag_duration_ms,
                pause_ms,
                x3,
                y3,
                brake_duration_ms,
            } => {
                let start =
                    self.device_input_point(*x1, *y1, self.drawn_box(boxes, anchors, 0)?)?;
                let end = self.device_input_point(*x2, *y2, self.drawn_box(boxes, anchors, 1)?)?;
                let (cross, down) = (
                    i64::from(*x3) - i64::from(*x2),
                    i64::from(*y3) - i64::from(*y2),
                );
                // Workflow #392 DA-NEAREST: the brake's end is bound by the frame, in the scale
                // frame the brake's cross from the end.
                let brake = self.kept_within(
                    Point::new(end.scale.x + cross, end.scale.y + down),
                    Point::new(
                        end.device.x + signed_length(self.scale, cross),
                        end.device.y + signed_length(self.height_scale, down),
                    ),
                    self.frame_bound(),
                )?;
                let (x1, y1) = self.sent_point(start.device, coordinates)?;
                let (x2, y2) = self.sent_point(end.device, coordinates)?;
                let (x3, y3) = self.sent_point(brake, coordinates)?;
                InputAction::SingleTouchDragWithPauseAndBrakeV1 {
                    x1,
                    y1,
                    x2,
                    y2,
                    drag_duration_ms: *drag_duration_ms,
                    pause_ms: *pause_ms,
                    x3,
                    y3,
                    brake_duration_ms: *brake_duration_ms,
                }
            }
            InputAction::SingleTouchPathDragV1 {
                box_x,
                box_y,
                box_width,
                box_height,
                points,
                segment_duration_ms,
                corner_hold_ms,
            } => {
                let bound = self
                    .input_bound(
                        Rect::new(
                            i64::from(*box_x),
                            i64::from(*box_y),
                            i64::from(*box_width),
                            i64::from(*box_height),
                        ),
                        // Workflow #522 S4a: the path drag's own box takes the first anchor.
                        anchor_at(anchors, 0),
                    )
                    .map_err(InputMapError::Unresolved)?;
                let device_box = bound.device;
                let points = points
                    .iter()
                    .map(|point| {
                        let placed = self.device_input_point(point.x, point.y, Some(bound))?;
                        let (x, y) = self.sent_point(placed.device, coordinates)?;
                        Ok(InputPathPoint { x, y })
                    })
                    .collect::<Result<Vec<_>, InputMapError>>()?;
                // The box's first and last pixels, sent as points: a turn may swap its sides.
                let first = self.sent_point(Point::new(device_box.x, device_box.y), coordinates)?;
                let last = self.sent_point(
                    Point::new(device_box.right() - 1, device_box.bottom() - 1),
                    coordinates,
                )?;
                let (left, top) = (first.0.min(last.0), first.1.min(last.1));
                let (right, bottom) = (first.0.max(last.0), first.1.max(last.1));
                InputAction::SingleTouchPathDragV1 {
                    box_x: left,
                    box_y: top,
                    box_width: right - left + 1,
                    box_height: bottom - top + 1,
                    points,
                    segment_duration_ms: segment_duration_ms.clone(),
                    corner_hold_ms: *corner_hold_ms,
                }
            }
            InputAction::Key { .. } | InputAction::Text { .. } | InputAction::Reset => {
                action.clone()
            }
        })
    }

    /// The device frame upright: the delivered frame, its sides swapped when it was turned.
    fn upright_frame(&self) -> CaptureExtent {
        match self.turn {
            Some(_) => swapped(self.frame),
            None => self.frame,
        }
    }

    fn in_device_frame(&self, point: Point) -> bool {
        let frame = self.upright_frame();
        (0..i64::from(frame.width())).contains(&point.x)
            && (0..i64::from(frame.height())).contains(&point.y)
    }

    /// Workflow #392 DA-NEAREST: the bound of a point drawn in no box and of a brake's end: the
    /// scale frame, and the device frame upright.
    fn frame_bound(&self) -> InputBound {
        let frame = self.upright_frame();
        InputBound {
            scale: self.full_frame(),
            device: Rect::new(0, 0, i64::from(frame.width()), i64::from(frame.height())),
            zones: None,
        }
    }

    /// The bound of the base input box `boxes[index]` (Workflow #392 DA-NEAREST: in the scale frame
    /// and on the device, inward), when the step drew its point in one. Workflow #522 S4a: placed
    /// with the anchor `anchors[index]` when the caller gives one (strictly, [`Self::map_input_box`]);
    /// a point drawn in no box with an anchor given has the frame's bound with the anchor's zones,
    /// and one with none has no bound, as before.
    fn drawn_box(
        &self,
        boxes: &[Rect],
        anchors: &[Option<Anchor>],
        index: usize,
    ) -> Result<Option<InputBound>, InputMapError> {
        let anchor = anchor_at(anchors, index);
        match boxes.get(index) {
            Some(rect) => self
                .input_bound(*rect, anchor)
                .map(Some)
                .map_err(InputMapError::Unresolved),
            None => Ok(anchor.map(|anchor| InputBound {
                zones: Some(anchor.zones()),
                ..self.frame_bound()
            })),
        }
    }

    /// A base point of an input in the scale frame and in device-frame pixels, inside the device
    /// frame and inside `within`, the box it was drawn in, when it has one (else the frame:
    /// [`Self::kept_within`]). Workflow #392 DA-2b-B: a point drawn in a box moves with the zones
    /// the box moved with (under a translation the zones of its centre), so it keeps its place in
    /// the box; a point drawn in no box moves with its own.
    fn device_input_point(
        &self,
        x: i32,
        y: i32,
        within: Option<InputBound>,
    ) -> Result<PlacedPoint, InputMapError> {
        let scale = self
            .map_point_with(
                Point::new(i64::from(x), i64::from(y)),
                within.and_then(|bound| bound.zones),
            )
            .map_err(InputMapError::Unresolved)?;
        let device = self.kept_within(
            scale,
            self.device_point(scale),
            within.unwrap_or_else(|| self.frame_bound()),
        )?;
        Ok(PlacedPoint { scale, device })
    }

    /// Workflow #392 DA-NEAREST (`contracts/display-adapter.md` section 10, "Points"): the device
    /// pixel a point is sent at, `scale` the point in the scale frame and `device` the pixel its
    /// mapping gave. A pixel inside the device frame and inside `bound`'s device box is sent as it
    /// is, as before. A pixel outside them, of a point inside `bound` in the scale frame, goes to
    /// the device box's nearest pixel, along each axis on its own: the contract's proof bounds that
    /// move by one device pixel along each axis, every factor being at least 1 and the device box
    /// having a pixel (else `collapsed` before). Any other point is out of bounds and is not
    /// moved.
    fn kept_within(
        &self,
        scale: Point,
        device: Point,
        bound: InputBound,
    ) -> Result<Point, InputMapError> {
        if self.in_device_frame(device) && rect_contains(bound.device, device) {
            return Ok(device);
        }
        if !rect_contains(bound.scale, scale) {
            return Err(InputMapError::OutOfBounds);
        }
        let kept = Point::new(
            nearest_in(device.x, bound.device.x, bound.device.right()),
            nearest_in(device.y, bound.device.y, bound.device.bottom()),
        );
        if self.in_device_frame(kept) && rect_contains(bound.device, kept) {
            Ok(kept)
        } else {
            Err(InputMapError::OutOfBounds)
        }
    }

    /// A device-frame point in the coordinates the backend takes.
    fn sent_point(
        &self,
        point: Point,
        coordinates: InputCoordinates,
    ) -> Result<(i32, i32), InputMapError> {
        let sent = match coordinates {
            InputCoordinates::Display => self.display_point(point),
            InputCoordinates::DeliveredFrame => self.delivered_point(point),
        };
        Ok((narrow(sent.x)?, narrow(sent.y)?))
    }

    fn region_in_frame(
        &self,
        region: Rect,
        anchor: Option<Anchor>,
        positional: bool,
        stage: DisplayLocation,
    ) -> Result<Rect, DisplayMapUnresolved> {
        // Workflow #522 C: the placement itself is `landing`'s, which `place_region` answers too;
        // here it is cut to the frame, or (a positional box with an anchor) placed strictly.
        let landed = self.landing(region, anchor, positional, stage)?.landing;
        let (left, top, right, bottom) = (landed.x, landed.y, landed.right(), landed.bottom());
        let (frame_width, frame_height) = (
            i64::from(self.scale_frame.width()),
            i64::from(self.scale_frame.height()),
        );
        // Workflow #522 S4a (`contracts/display-adapter.md` sections 3 and 4): a positional box with
        // an anchor is placed strictly, wholly inside the scale frame or `outside_frame`, never cut:
        // a colour probe's average or a text area's characters cut short would read something else.
        // A search hint with an anchor and every box without one are cut to the frame as before.
        if positional
            && anchor.is_some()
            && (left < 0 || top < 0 || right > frame_width || bottom > frame_height)
        {
            return Err(self.unresolved(DisplayProblem::OutsideFrame, stage));
        }
        let left = left.max(0);
        let top = top.max(0);
        let right = right.min(frame_width);
        let bottom = bottom.min(frame_height);
        if right <= left || bottom <= top {
            return Err(self.unresolved(DisplayProblem::OutsideFrame, stage));
        }
        Ok(Rect::new(left, top, right - left, bottom - top))
    }

    /// Workflow #522 C: the placement of [`Self::region_in_frame`] (and so of [`Self::map_region`],
    /// [`Self::map_input_box`] and [`Self::place_region`]): `region` in the scale frame, the frame
    /// area's offset taken off and nothing cut, and which placement placed it. Refused as
    /// `collapsed` at `stage` for a region with no width or height.
    fn landing(
        &self,
        region: Rect,
        anchor: Option<Anchor>,
        positional: bool,
        stage: DisplayLocation,
    ) -> Result<RegionPlacement, DisplayMapUnresolved> {
        let (start, end, by) = match anchor {
            // Workflow #522 S4a: an anchor moves the whole region with it and keeps its size under
            // every rule, a search hint too: S3a's growth below is only for a hint without one.
            Some(anchor) => (anchor.zones(), anchor.zones(), PlacedBy::Anchor(anchor)),
            // Workflow #392 DA-2b-A (the coordinator's ruling of 2026-12-03, replacing the
            // coordinator's ruling of 2026-10-13, item 1): under a translation a positional box
            // without an anchor moves whole with the zone of its centre and keeps its size, wherever
            // its corners lie; it is no longer refused for crossing a third line.
            None if positional && self.kind == DisplayMapKind::Translate => {
                let centre = (
                    Zone::of_centre(region.x, region.width, self.base.width()),
                    Zone::of_centre(region.y, region.height, self.base.height()),
                );
                (centre, centre, PlacedBy::Centre(Anchor::of_zones(centre)))
            }
            // Workflow #522 S3a (`contracts/display-adapter.md` sections 3 and 4): under a rule by
            // `factor` a search hint without an anchor takes, along each axis, the start's zone and
            // the end's, whatever its corners' zones: the envelope of the region moved whole by the
            // start, the middle and the end (the middle's move lies between the other two), the
            // region grown by |room| towards the room's side. A positional box, an explicit anchor
            // and every rule by `height` or `width` are placed as before.
            None if !positional
                && self
                    .rule
                    .is_some_and(|rule| rule.scale_by == DisplayScaleBy::Factor) =>
            {
                (
                    (Zone::Start, Zone::Start),
                    (Zone::End, Zone::End),
                    PlacedBy::EveryZone,
                )
            }
            None => (
                (
                    Zone::of(region.x, self.base.width()),
                    Zone::of(region.y, self.base.height()),
                ),
                (
                    Zone::of(region.right(), self.base.width()),
                    Zone::of(region.bottom(), self.base.height()),
                ),
                PlacedBy::Corners,
            ),
        };
        // Workflow #522 S1 (the coordinator's ruling of 12-14, item 4): a region with no width or
        // height is `collapsed`, as it always was. Along each axis on its own, the region is moved
        // whole by the zone of each of its two corners and the envelope of the two is taken. With
        // the same zone at both corners (an anchor, a positional box's centre) that is the region
        // moved whole, as before; under a room of at least 0 the first corner's zone moves no
        // further than the second's, so it is the region placed corner by corner, as before, pixel
        // for pixel; under a negative room it is never smaller than the region and covers both
        // places it may land, by the zone of either corner. Workflow #522 S3a: under a rule by
        // `factor` a search hint's two zones are the start and the end, so it covers every place
        // the region may land, whichever zone the game moves it with.
        if region.width < 1 || region.height < 1 {
            return Err(self.unresolved(DisplayProblem::Collapsed, stage));
        }
        let (left, right) = envelope(region.x, region.right(), (start.0, end.0), |value, zone| {
            self.place_x(value, zone)
        });
        let (top, bottom) = envelope(
            region.y,
            region.bottom(),
            (start.1, end.1),
            |value, zone| self.place_y(value, zone),
        );
        if right <= left || bottom <= top {
            return Err(self.unresolved(DisplayProblem::Collapsed, stage));
        }
        Ok(RegionPlacement {
            landing: Rect::new(
                left - self.frame_offset.x,
                top - self.frame_offset.y,
                right - left,
                bottom - top,
            ),
            by,
        })
    }

    fn place_x(&self, value: i64, zone: Zone) -> i64 {
        place(
            value,
            zone,
            self.anchor_area.x,
            self.anchor_area.width,
            self.base.width(),
        )
    }

    fn place_y(&self, value: i64, zone: Zone) -> i64 {
        place(
            value,
            zone,
            self.anchor_area.y,
            self.anchor_area.height,
            self.base.height(),
        )
    }

    fn unresolved(&self, problem: DisplayProblem, stage: DisplayLocation) -> DisplayMapUnresolved {
        DisplayMapUnresolved {
            problem,
            stage,
            frame: self.frame,
            base: self.base,
        }
    }
}

/// A base coordinate in the scale space along one axis (model 392 §4.3): the anchor area's
/// start, plus the coordinate, plus nothing, half (rounded down) or all of the room the area
/// has beyond the base, by zone.
fn place(value: i64, zone: Zone, area_start: i64, area_length: i64, base: u32) -> i64 {
    let room = area_length - i64::from(base);
    let offset = match zone {
        Zone::Start => 0,
        Zone::Middle => room.div_euclid(2),
        Zone::End => room,
    };
    area_start + value + offset
}

/// Workflow #522 S4a: the anchor the caller gives the `index`-th box or point of an input; `None`
/// where it gives none (an empty or a shorter slice, or `None` in that place).
fn anchor_at(anchors: &[Option<Anchor>], index: usize) -> Option<Anchor> {
    anchors.get(index).copied().flatten()
}

/// Workflow #522 S1 (`contracts/display-adapter.md` sections 3 and 4): along one axis, the span
/// `from .. to` of a region moved whole by each of `zones` (its first corner's, its far corner's;
/// Workflow #522 S3a: a search hint's under a rule by `factor`, the start and the end) with
/// `place`, and the envelope of the two: the nearer start and the further end.
fn envelope(
    from: i64,
    to: i64,
    (first, second): (Zone, Zone),
    place: impl Fn(i64, Zone) -> i64,
) -> (i64, i64) {
    (
        place(from, first).min(place(from, second)),
        place(to, first).max(place(to, second)),
    )
}

/// Workflow #392 DA-2b-B: the base coordinate [`place`] puts at `placed` of the scale space along
/// one axis, when one does: for each zone the coordinate its offset gives, kept when `zone_of`
/// (the rule that zone is judged by, of a coordinate or of a box's centre) puts it in that zone.
/// `None` when no zone does: `placed` lies in the room between two zones' stretches. Workflow #522
/// S1: under a negative room two zones may do, and the first of start, middle and end is taken.
fn unplace(
    placed: i64,
    area_start: i64,
    area_length: i64,
    base: u32,
    zone_of: impl Fn(i64) -> Zone,
) -> Option<i64> {
    [Zone::Start, Zone::Middle, Zone::End]
        .into_iter()
        .find_map(|zone| {
            let value = placed - place(0, zone, area_start, area_length, base);
            (zone_of(value) == zone).then_some(value)
        })
}

/// Workflow #392 DA-2b-B fix round 1 (the coordinator's ruling; `contracts/display-adapter.md`
/// section 10, "Found boxes"): along one axis, the base span an input follows for the span
/// `placed .. placed + length` found in the scale space: its start and its length. The whole span,
/// when a base span of its length moved whole with the zone of its centre lands on it
/// ([`unplace`]); else the longest part of it that one lands on, cut from one end only, by as
/// little as can be, from the end first at a tie, so that an input drawn in it lands inside what
/// was found. `None` when no part does: the span lies wholly in the room between two zones'
/// stretches.
fn unplace_span(
    placed: i64,
    length: i64,
    area_start: i64,
    area_length: i64,
    base: u32,
) -> Option<(i64, i64)> {
    let whole = |start: i64, kept: i64| {
        unplace(start, area_start, area_length, base, |value| {
            Zone::of_centre(value, kept, base)
        })
        .map(|value| (value, kept))
    };
    (0..length).find_map(|cut| {
        let kept = length - cut;
        whole(placed, kept).or_else(|| {
            if cut == 0 {
                None
            } else {
                whole(placed + cut, kept)
            }
        })
    })
}

/// Workflow #392 DA-2b-B fix round 1: along one axis, the base coordinate a tap at `centre` of the
/// scale space takes, `centre` lying in `start .. end`: the one [`place`] puts at `centre` by its own
/// zone, when one does; else the one it puts at the coordinate of `start .. end` nearest `centre`
/// that one is put at, the earlier at a tie. `None` when no coordinate of `start .. end` is put
/// anywhere: the span lies wholly in the room between two zones' stretches.
fn unplace_near(
    centre: i64,
    (start, end): (i64, i64),
    area_start: i64,
    area_length: i64,
    base: u32,
) -> Option<i64> {
    let at = |placed: i64| {
        if (start..end).contains(&placed) {
            unplace(placed, area_start, area_length, base, |value| {
                Zone::of(value, base)
            })
        } else {
            None
        }
    };
    (0..=end.saturating_sub(start))
        .find_map(|distance| at(centre - distance).or_else(|| at(centre + distance)))
}

/// Workflow #392 DA-2b-B fix round 1 (the coordinator's ruling of 2026-12-03, replacing
/// DA-NEAREST's "a box with no whole device pixel stays `collapsed`"; `contracts/display-adapter.md`
/// section 5 and section 10, "Points"): along one axis of factor `scale`, the device pixels of an
/// input box's span `start .. start + length` of the scale frame, as their first pixel and their
/// count. Inward, `⌈start · s⌉ .. ⌊(start + length) · s⌋`, when that keeps a pixel, as before;
/// otherwise the one pixel holding the centre of the span's exact device range,
/// `⌊(2 · start + length) · s / 2⌋`. Under a factor whose double is whole (1, 3/2, 2, …) the inward
/// span of every span at least one pixel long keeps a pixel, so nothing changes there. `None` for a
/// span of no length. Since 0.12.200 no pixel of it lies at or past `far`
/// ([`DisplayMap::far_edges`]).
fn device_input_span(scale: Scale, start: i64, length: i64, far: i64) -> Option<(i64, i64)> {
    if length < 1 {
        return None;
    }
    let low = scale.up_ceil(start);
    let high = scale.up_floor(start + length).min(far);
    if high > low {
        return Some((low, high - low));
    }
    Some((scale.up_half_floor(start * 2 + length).min(far - 1), 1))
}

/// Workflow #522 S4c (`contracts/display-adapter.md` section 10, "Records"): the input boxes an
/// effect intent's sampling regions name (base pixels), in order, and the anchor each carries
/// (`display_anchor`, ledger revision 17), the two slices [`DisplayMap::send_input_anchored`] and
/// [`DisplayMap::device_input_anchored`] take. The host's exit and the task evidence read an effect
/// intent by this one function. Without sampling, no box and no anchor; a region without an anchor
/// gives `None` in its place, so an input none of whose regions carries one leaves as before.
pub fn sampled_input_boxes(
    sampling: Option<&InputSamplingEvidence>,
) -> (Vec<Rect>, Vec<Option<Anchor>>) {
    sampling.map_or_else(
        || (Vec::new(), Vec::new()),
        |sampling| {
            sampling
                .source_regions()
                .iter()
                .map(|region| {
                    (
                        Rect::new(
                            i64::from(region.x()),
                            i64::from(region.y()),
                            i64::from(region.width()),
                            i64::from(region.height()),
                        ),
                        region.display_anchor().map(Anchor::from),
                    )
                })
                .unzip()
        },
    )
}

/// The insets of `area` (none for the screen); the safe area needs read insets that leave a
/// width and a height inside `source`.
fn area_insets(
    area: DisplayArea,
    observed: Option<CaptureInsets>,
    source: CaptureExtent,
    collapsed: DisplayMapError,
) -> Result<CaptureInsets, DisplayMapError> {
    match area {
        DisplayArea::Screen => Ok(NO_INSETS),
        DisplayArea::SafeArea => match observed {
            None => Err(DisplayMapError::SafeAreaUnavailable),
            Some(insets) if insets_fit(insets, source) => Ok(insets),
            Some(_) => Err(collapsed),
        },
    }
}

fn insets_fit(insets: CaptureInsets, source: CaptureExtent) -> bool {
    u64::from(insets.left) + u64::from(insets.right) < u64::from(source.width())
        && u64::from(insets.top) + u64::from(insets.bottom) < u64::from(source.height())
}

/// Whether a recorded crop is exactly the frame and lies inside the display (#402 RD-3i).
fn crop_shows(crop: CaptureFrameCrop, frame: CaptureExtent, display: CaptureExtent) -> bool {
    crop.width == frame.width()
        && crop.height == frame.height()
        && u64::from(crop.x) + u64::from(crop.width) <= u64::from(display.width())
        && u64::from(crop.y) + u64::from(crop.height) <= u64::from(display.height())
}

/// Whether `point` lies in `rect`, its right and bottom edges open.
fn rect_contains(rect: Rect, point: Point) -> bool {
    (rect.x..rect.right()).contains(&point.x) && (rect.y..rect.bottom()).contains(&point.y)
}

/// Workflow #392 DA-NEAREST: the pixel of `start .. end` (its end open) nearest to `value`; `start`
/// when the range holds no pixel, which its caller then finds outside it.
fn nearest_in(value: i64, start: i64, end: i64) -> i64 {
    value.min(end - 1).max(start)
}

/// A signed length in base pixels in device-frame pixels by the factor of its axis, `scale`: its
/// size to the nearest, its sign kept.
fn signed_length(scale: Scale, length: i64) -> i64 {
    let size = scale.up_nearest(length.abs());
    if length < 0 { -size } else { size }
}

/// A device coordinate as an input's `i32`; one that does not fit lies outside every frame.
fn narrow(value: i64) -> Result<i32, InputMapError> {
    i32::try_from(value).map_err(|_| InputMapError::OutOfBounds)
}

/// Workflow #392 DA-3b (`contracts/display-adapter.md` section 10, "The vertical brake"): a
/// vertical-brake drag as it leaves for a device under a scale other than 1, from its press, its
/// corner and its brake's end, already in the coordinates the backend takes, and its three
/// times: the drag with a pause and a brake from the press to the corner over the drag's
/// horizontal duration, held still at the corner for its corner hold, then moved to the brake's
/// end over its brake duration. The device layer performs it with the same events as a
/// vertical-brake drag of the same points: the press, a segment, the hold, a segment, the
/// release, each segment on the same curve. The slopes are the interface's constants, which no
/// plan reads, and are not sent. `InputAction` and the device layer accept this kind for a brake
/// of any length that moves the touch, so no bound of either moves.
fn vertical_brake_as_paused_drag(
    [(x1, y1), (x2, y2), (x3, y3)]: [(i32, i32); 3],
    horizontal_duration_ms: u64,
    corner_hold_ms: u64,
    brake_duration_ms: u64,
) -> InputAction {
    InputAction::SingleTouchDragWithPauseAndBrakeV1 {
        x1,
        y1,
        x2,
        y2,
        drag_duration_ms: horizontal_duration_ms,
        pause_ms: corner_hold_ms,
        x3,
        y3,
        brake_duration_ms,
    }
}

fn same_aspect(left: CaptureExtent, right: CaptureExtent) -> bool {
    u64::from(left.width()) * u64::from(right.height())
        == u64::from(left.height()) * u64::from(right.width())
}

fn swapped(extent: CaptureExtent) -> CaptureExtent {
    CaptureExtent::new(extent.height(), extent.width()).unwrap_or(extent)
}

fn extent_of(width: i64, height: i64) -> Option<CaptureExtent> {
    CaptureExtent::new(u32::try_from(width).ok()?, u32::try_from(height).ok()?)
}

fn greatest_common_divisor(mut left: u32, mut right: u32) -> u32 {
    while right != 0 {
        (left, right) = (right, left % right);
    }
    left
}

/// `numerator / denominator` to the nearest integer, halves up (towards positive infinity),
/// for a positive denominator.
fn round_half_up(numerator: i128, denominator: i128) -> i128 {
    (numerator * 2 + denominator).div_euclid(denominator * 2)
}

/// Narrows a computed coordinate, holding it at the ends of `i64`; no base or device value
/// comes near them.
fn saturate(value: i128) -> i64 {
    match i64::try_from(value) {
        Ok(narrow) => narrow,
        Err(_) if value < 0 => i64::MIN,
        Err(_) => i64::MAX,
    }
}
