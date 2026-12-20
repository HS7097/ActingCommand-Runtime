// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #392 DA-3 fix 1 (`contracts/display-adapter.md` section 10): the task evidence pairs
//! an input intent with the effect intent it came from in one coordinate system. The effect
//! intent keeps the input the package asked for in base pixels, its sampling regions (the base
//! boxes) and the device frame's size (`frame_extent`); the input intent records what was sent,
//! in device pixels. The effect intent records no base, so the scale is the one of the run's
//! geometry record in effect (`display_map`, which names the base and is written only for a map
//! that is not the plain identity) over the effect intent's own device frame. Under such a map
//! the effect intent's input is mapped to the device frame by the product's own conversion (the
//! display adapter's `DisplayMap::admit_input` and `device_input`, the host's) and compared;
//! without one, under the plain identity, the comparison is the effect intent's input itself,
//! byte for byte, as it was before.
//!
//! Fix 2: the run's geometry record is looked up in the whole snapshot, not only in the page
//! being judged, so a scaled run read in pages pairs as it does when read whole.
//!
//! Workflow #392 DA-3b: under a scale the product sends a vertical-brake drag as a drag with a
//! pause and a brake, so such a step's effect intent names the package's kind and its input
//! intent the kind sent; the same conversion pairs them, and nothing here reads the kind.
//!
//! Workflow #392 DA-2b-B: a run on a translated frame sends its inputs under the frame's map, which
//! a declared rule (the game's or the instance's) builds. The map is built again from the record:
//! under a declared rule (`declared`) its `scale_by`, `scale_area` and `anchor_area`, and, for a
//! rule that measures on the safe area, the insets the record's frame carried
//! (`frame.producer.safe_insets`), so a translated run pairs as a scaled one does. A record without
//! a declared rule builds the map as before, byte for byte.
//!
//! Workflow #392 DA-2b-R: the conversion is public, [`input_as_sent`]: what the product sent for
//! an effect intent's input by the records of its run (as asked, converted, or refused), so that
//! an interface drawing where an input landed converts it as the pairing does. The pairing
//! compares the input intent's input with it, byte for byte as before.
//!
//! Workflow #522 S1 (`ledger` revision 14): a record of a rule by `factor` names no scale area and
//! its factor as `scale_num / scale_den`; the map is built again with that factor, as the product
//! built it, and with a negative room as with any other, which the input side now sends under.

use actingcommand_contract::{
    CaptureExtent, CaptureGeometryObservation, CaptureInsets, DisplayArea, DisplayScaleBy,
    EventPayload, InputAction, InputSamplingEvidence, RunId, TaskGeometryDisplayMap,
    TaskGeometryObservation, TaskPayload, TaskSemanticFact,
};
use actingcommand_display_adapter::{
    DisplayMap, DisplayObservation, DisplayRule, InputCoordinates, Scale, sampled_input_boxes,
};
use actingcommand_ledger::PersistedEvent;
use std::cell::RefCell;
use std::collections::BTreeMap;

/// The display maps in effect for the effect intents of one page of the task evidence, read in
/// the whole snapshot (`events`, every record in ledger order) and not only in the page: a scaled
/// run read in pages has its geometry record on an earlier page.
pub(crate) struct RunDisplayMaps<'a> {
    events: &'a [PersistedEvent],
    /// The position in `events` of the page's first record.
    page_start: usize,
    /// Per run, the geometry record naming the display map in effect at the page's start, looked
    /// up once for the page.
    before_page: RefCell<BTreeMap<RunId, Option<&'a TaskGeometryObservation>>>,
}

impl<'a> RunDisplayMaps<'a> {
    /// The maps for the page of the records after `after_sequence`; `events` are the snapshot's
    /// records in ledger order.
    pub(crate) fn new(events: &'a [PersistedEvent], after_sequence: u64) -> Self {
        Self {
            events,
            page_start: events.partition_point(|event| event.sequence() <= after_sequence),
            before_page: RefCell::new(BTreeMap::new()),
        }
    }

    /// The geometry record whose display map is in effect for `effect`, an effect intent of the
    /// page: the last `task.geometry_observed` record of its run before it in the snapshot, when it
    /// names a `display_map`. `None` under the plain identity (whose records name no map), and when
    /// the snapshot holds no geometry record of the run before the intent. The search goes
    /// backwards from the effect intent's position (a binary search on its sequence): through the
    /// page's records before it, then, when they hold none of the run's, through the records
    /// before the page, once per run for the page, so each input walks at most the page, as when
    /// only the page was read. Workflow #392 DA-2b-B: the whole record, whose frame carries the
    /// insets a safe-area rule's map was built on.
    pub(crate) fn in_effect(&self, effect: &PersistedEvent) -> Option<&'a TaskGeometryObservation> {
        let run = effect.links().run_id()?;
        let position = self
            .events
            .partition_point(|event| event.sequence() < effect.sequence());
        if position < self.page_start {
            return last_display_map(&self.events[..position], run).flatten();
        }
        last_display_map(&self.events[self.page_start..position], run).unwrap_or_else(|| {
            *self
                .before_page
                .borrow_mut()
                .entry(*run)
                .or_insert_with(|| last_display_map(&self.events[..self.page_start], run).flatten())
        })
    }
}

/// The last `task.geometry_observed` record of `run` in `events`, when it names a `display_map`:
/// `None` when `events` hold no such record, `Some(None)` when it names no map (the plain
/// identity).
fn last_display_map<'a>(
    events: &'a [PersistedEvent],
    run: &RunId,
) -> Option<Option<&'a TaskGeometryObservation>> {
    events
        .iter()
        .rev()
        .filter(|event| event.links().run_id() == Some(run))
        .find_map(|event| match event.payload() {
            EventPayload::Task(TaskPayload::Semantic(payload)) => match payload.fact() {
                TaskSemanticFact::GeometryObserved { observation } => Some(
                    observation
                        .display_map
                        .is_some()
                        .then_some(observation.as_ref()),
                ),
                _ => None,
            },
            _ => None,
        })
}

/// Workflow #392 DA-2b-R: what the product sent for an effect intent's input, converted as this
/// run's records say it was ([`input_as_sent`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SentInput {
    /// The input itself, as asked: no map is in effect, the frame's size is not recorded, or the
    /// map is the plain identity.
    AsAsked,
    /// The input in the device frame's display coordinates, as the product sends it under the
    /// map of the record in effect.
    Converted(InputAction),
    /// An input the product sends nothing for: a record whose map does not build, a map it does
    /// not send under, or a point outside its box.
    Refused,
}

/// Workflow #392 DA-2b-R: `asked`, the input an effect intent records (base pixels), as the
/// product sent it, by the records of its run: the effect intent's sampling evidence (`sampling`,
/// whose source regions are the boxes its points were drawn in) and its device frame's size
/// (`frame_extent`), and `recorded`, the run's geometry record in effect for it (the task
/// evidence's `RunDisplayMaps::in_effect`). The map is built again as the product
/// built it: the record's base on the effect intent's frame; under a declared rule (`declared`, the
/// game's or the instance's) with its `scale_by`, `scale_area` and `anchor_area`, and, for a rule
/// that measures on the safe area, the insets the record's frame carried
/// (`frame.producer.safe_insets`). The input then goes through the product's own conversion
/// (`DisplayMap::admit_input` and `device_input`, the host's one exit, for a backend that takes
/// display coordinates): a point drawn in a box moves with the box's zones, and a box with no
/// whole device pixel takes the pixel holding its centre. The task evidence pairs an input intent
/// with its effect intent by it, and an interface draws where an input landed by it.
pub fn input_as_sent(
    asked: &InputAction,
    sampling: Option<&InputSamplingEvidence>,
    frame_extent: Option<CaptureExtent>,
    recorded: Option<&TaskGeometryObservation>,
) -> SentInput {
    let insets = recorded
        .and_then(|record| record.frame.as_ref())
        .and_then(|frame| match &frame.producer {
            CaptureGeometryObservation::Observed(geometry) => geometry.safe_insets,
            _ => None,
        });
    input_under(
        asked,
        sampling,
        frame_extent,
        recorded.and_then(|record| record.display_map.as_ref()),
        insets,
    )
}

/// Workflow #392 DA-2b-B: whether `sent`, the input an input intent records, is `asked`, the
/// input of the effect intent it came from, as the product sent it under the records of its run
/// (`sampling`, `frame_extent` and `recorded`, the geometry record in effect,
/// [`RunDisplayMaps::in_effect`]). Workflow #392 DA-2b-R: by [`input_as_sent`]; `sent` must be
/// `asked` byte for byte when it is sent as asked, the conversion when it is converted, and
/// nothing pairs with an input the product refuses.
pub(crate) fn sent_as_recorded(
    sent: &InputAction,
    asked: &InputAction,
    sampling: Option<&InputSamplingEvidence>,
    frame_extent: Option<CaptureExtent>,
    recorded: Option<&TaskGeometryObservation>,
) -> bool {
    pairs(
        sent,
        asked,
        input_as_sent(asked, sampling, frame_extent, recorded),
    )
}

/// Tests only: [`sent_as_recorded`] on a record that names `display_map` and no insets.
#[cfg(test)]
pub(crate) fn sent_as_asked(
    sent: &InputAction,
    asked: &InputAction,
    sampling: Option<&InputSamplingEvidence>,
    frame_extent: Option<CaptureExtent>,
    display_map: Option<&TaskGeometryDisplayMap>,
) -> bool {
    pairs(
        sent,
        asked,
        input_under(asked, sampling, frame_extent, display_map, None),
    )
}

/// Whether `sent` is what the product sent for `asked`, `as_sent`.
fn pairs(sent: &InputAction, asked: &InputAction, as_sent: SentInput) -> bool {
    match as_sent {
        SentInput::AsAsked => sent == asked,
        SentInput::Converted(device) => device == *sent,
        SentInput::Refused => false,
    }
}

/// What the product sent for `asked`, the input of an effect intent. With the run's map in effect
/// (`display_map`) and the effect intent's device frame (`frame_extent`), `asked` goes through the
/// product's conversion on the map of that base and frame, the effect intent's sampling regions
/// its boxes, for a backend that takes display coordinates (the host's one exit): an input the
/// product refuses (a map it does not send under, a point outside its box) is refused, and a point
/// the product moves into its device box (Workflow #392 DA-NEAREST) is converted where it was
/// moved. Without a map, or without the frame's size, it is sent as asked. Workflow #392 DA-2b-B:
/// a record of a declared rule (`declared`, the game's or the instance's) builds the map under that
/// rule, with `insets` (the record's frame's) when the rule measures on the safe area, so a
/// translated run's inputs convert; a record without one builds it as before.
fn input_under(
    asked: &InputAction,
    sampling: Option<&InputSamplingEvidence>,
    frame_extent: Option<CaptureExtent>,
    display_map: Option<&TaskGeometryDisplayMap>,
    insets: Option<CaptureInsets>,
) -> SentInput {
    let (Some(frame), Some(recorded)) = (frame_extent, display_map) else {
        return SentInput::AsAsked;
    };
    // Workflow #522 S1: a rule by `factor` gave its factor, recorded as `scale_num / scale_den`,
    // and named no scale area; it is built again with that factor.
    let factor = if recorded.scale_by == DisplayScaleBy::Factor {
        Scale::from_fraction(recorded.scale_num, recorded.scale_den)
    } else {
        None
    };
    let rule = recorded.declared.then_some(DisplayRule {
        scale_by: recorded.scale_by,
        scale_area: recorded.scale_area.unwrap_or(DisplayArea::Screen),
        anchor_area: recorded.anchor_area,
        factor,
    });
    let safe_area = recorded.declared
        && (recorded.scale_area == Some(DisplayArea::SafeArea)
            || recorded.anchor_area == DisplayArea::SafeArea);
    let Some(map) =
        CaptureExtent::new(recorded.base_width, recorded.base_height).and_then(|base| {
            DisplayMap::build(
                base,
                DisplayObservation {
                    frame,
                    display: frame,
                    rotation: None,
                    crop: None,
                    insets: if safe_area { insets } else { None },
                },
                rule,
            )
            .ok()
        })
    else {
        return SentInput::Refused;
    };
    if map.is_plain_identity() {
        return SentInput::AsAsked;
    }
    // Workflow #522 S4c (`ledger` revision 17): each box with the anchor its sampling region
    // carries, read as the host's exit reads it (`sampled_input_boxes`); without one, as before.
    let (boxes, anchors) = sampled_input_boxes(sampling);
    if map.admit_input(asked).is_err() {
        return SentInput::Refused;
    }
    map.device_input_anchored(asked, &boxes, &anchors, InputCoordinates::Display)
        .map_or(SentInput::Refused, SentInput::Converted)
}

#[cfg(test)]
mod tests {
    //! Workflow #392 DA-3 fix 1 (the coordinator's work order, point 2): the pairing at the pure
    //! level. Every expected device point is worked out by hand from the rounding table
    //! (`round_half_up(v · s)`), never by the code under test; the sizes are neutral examples.

    use super::*;
    use actingcommand_contract::{
        DisplayArea, DisplayMapKind, DisplayScaleBy, InputPathPoint, InputSamplingRegion,
        TaskGeometryConclusion, TaskGeometryPhase,
    };

    fn extent(width: u32, height: u32) -> CaptureExtent {
        CaptureExtent::new(width, height).expect("a test extent has two positive sides")
    }

    /// The `display_map` a geometry record names for an undeclared pure scale `num / den` of a
    /// `base` package.
    fn scale_record(base: (u32, u32), num: u32, den: u32) -> TaskGeometryDisplayMap {
        TaskGeometryDisplayMap {
            kind: DisplayMapKind::Scale,
            scale_num: num,
            scale_den: den,
            scale_width: base.0,
            scale_height: base.1,
            base_width: base.0,
            base_height: base.1,
            scale_by: DisplayScaleBy::Width,
            scale_area: Some(DisplayArea::Screen),
            anchor_area: DisplayArea::Screen,
            insets_source: None,
            declared: false,
        }
    }

    /// Workflow #392 DA-2b-B: a run on a translated frame pairs under the rule its record names.
    /// The record of 1560x720 for a 1280x720 package by height on the screen (s = 1, scale space
    /// 1560x720, the game's or the instance's rule): the tap (421, 310) drawn in (420, 300, 40, 40),
    /// whose centre 440 is in the middle third, was sent at (561, 310), moved with its box by 140;
    /// the swipe (101, 101) → (1201, 601), drawn in (100, 100, 40, 40) and (1180, 580, 40, 40), at
    /// (101, 101) → (1481, 601). The tap at its base place, or moved by its own zone only, pairs
    /// with nothing; the same record without its rule (`declared` false) builds no map for that
    /// frame and pairs nothing either.
    #[test]
    fn da2b_b_a_translated_input_pairs_under_its_recorded_rule() {
        let translated = TaskGeometryDisplayMap {
            kind: DisplayMapKind::Translate,
            scale_num: 1,
            scale_den: 1,
            scale_width: 1560,
            scale_height: 720,
            base_width: 1280,
            base_height: 720,
            scale_by: DisplayScaleBy::Height,
            scale_area: Some(DisplayArea::Screen),
            anchor_area: DisplayArea::Screen,
            insets_source: None,
            declared: true,
        };
        let device = Some(extent(1560, 720));
        let pressed = sampling(&[(420, 300, 40, 40)]);
        assert!(sent_as_asked(
            &tap(561, 310),
            &tap(421, 310),
            Some(&pressed),
            device,
            Some(&translated)
        ));
        for sent in [tap(421, 310), tap(560, 310)] {
            assert!(
                !sent_as_asked(
                    &sent,
                    &tap(421, 310),
                    Some(&pressed),
                    device,
                    Some(&translated)
                ),
                "{sent:?}"
            );
        }
        let swipe = |x1, y1, x2, y2| InputAction::Swipe {
            x1,
            y1,
            x2,
            y2,
            duration_ms: 300,
        };
        assert!(sent_as_asked(
            &swipe(101, 101, 1481, 601),
            &swipe(101, 101, 1201, 601),
            Some(&sampling(&[(100, 100, 40, 40), (1180, 580, 40, 40)])),
            device,
            Some(&translated)
        ));
        let undeclared = TaskGeometryDisplayMap {
            declared: false,
            ..translated
        };
        assert!(!sent_as_asked(
            &tap(561, 310),
            &tap(421, 310),
            Some(&pressed),
            device,
            Some(&undeclared)
        ));
    }

    /// An effect intent's sampling evidence: one draw in each of `regions`.
    fn sampling(regions: &[(i32, i32, i32, i32)]) -> InputSamplingEvidence {
        InputSamplingEvidence::new(
            7,
            regions
                .iter()
                .map(|(x, y, width, height)| {
                    InputSamplingRegion::new(*x, *y, *width, *height).expect("a sampling region")
                })
                .collect(),
        )
        .expect("sampling evidence")
    }

    fn tap(x: i32, y: i32) -> InputAction {
        InputAction::Tap { x, y }
    }

    /// A scaled run pairs: at s = 2 (16x9 on 32x18) the tap (5, 3) drawn in (4, 2, 4, 3) was sent
    /// at (10, 6) and the swipe (1, 5) → (11, 5) drawn in (1, 5, 3, 3) and (10, 4, 4, 3) at
    /// (2, 10) → (22, 10), its 300 ms kept; at s = 3 the path drag in (2, 2, 12, 6) through
    /// (3, 3), (13, 7) at three times its box and points; at s = 3/2 (1280x720 on 1920x1080) the
    /// tap (1, 0) without a box at (2, 0), `round_half_up(1.5)` = 2.
    #[test]
    fn da3_fix1_a_scaled_input_pairs_with_its_effect_intent() {
        let double = scale_record((16, 9), 2, 1);
        let device = Some(extent(32, 18));
        let pressed = sampling(&[(4, 2, 4, 3)]);
        assert!(sent_as_asked(
            &tap(10, 6),
            &tap(5, 3),
            Some(&pressed),
            device,
            Some(&double)
        ));
        let swiped = sampling(&[(1, 5, 3, 3), (10, 4, 4, 3)]);
        let swipe = |x1, y1, x2, y2| InputAction::Swipe {
            x1,
            y1,
            x2,
            y2,
            duration_ms: 300,
        };
        assert!(sent_as_asked(
            &swipe(2, 10, 22, 10),
            &swipe(1, 5, 11, 5),
            Some(&swiped),
            device,
            Some(&double)
        ));
        let path = |k: i32| InputAction::SingleTouchPathDragV1 {
            box_x: 2 * k,
            box_y: 2 * k,
            box_width: 12 * k,
            box_height: 6 * k,
            points: vec![
                InputPathPoint { x: 3 * k, y: 3 * k },
                InputPathPoint {
                    x: 13 * k,
                    y: 7 * k,
                },
            ],
            segment_duration_ms: vec![600],
            corner_hold_ms: 40,
        };
        assert!(sent_as_asked(
            &path(3),
            &path(1),
            None,
            Some(extent(48, 27)),
            Some(&scale_record((16, 9), 3, 1))
        ));
        assert!(sent_as_asked(
            &tap(2, 0),
            &tap(1, 0),
            None,
            Some(extent(1920, 1080)),
            Some(&scale_record((1280, 720), 3, 2))
        ));
    }

    /// A truly mismatched input under a scale is still reported: at s = 2 the tap (5, 3) sent
    /// as it was asked, in base pixels, or one device pixel off, at (11, 6), or as another kind
    /// pairs with nothing. Workflow #392 DA-NEAREST (it replaces DA-3 fix 1's assertion that at
    /// s = 5/4, a scale the input side did not send under, the tap (1, 0) paired with nothing even
    /// at (1, 0)): at s = 5/4 (16x12 on 20x15) the tap (1, 1) drawn in (1, 1, 2, 2), which spans
    /// 1.25 .. 3.75 on each axis, inward 2 .. 3, pairs with (2, 2), where the input side moves it
    /// into its device box, and with nothing at (1, 1), where `round_half_up(1.25)` puts it.
    #[test]
    fn da3_fix1_a_mismatched_input_under_a_scale_is_still_reported() {
        let double = scale_record((16, 9), 2, 1);
        let device = Some(extent(32, 18));
        let pressed = sampling(&[(4, 2, 4, 3)]);
        for sent in [
            tap(5, 3),
            tap(11, 6),
            InputAction::LongTap {
                x: 10,
                y: 6,
                duration_ms: 800,
            },
        ] {
            assert!(
                !sent_as_asked(&sent, &tap(5, 3), Some(&pressed), device, Some(&double)),
                "{sent:?}"
            );
        }
        let quarters = scale_record((16, 12), 5, 4);
        let drawn = sampling(&[(1, 1, 2, 2)]);
        assert!(sent_as_asked(
            &tap(2, 2),
            &tap(1, 1),
            Some(&drawn),
            Some(extent(20, 15)),
            Some(&quarters)
        ));
        assert!(!sent_as_asked(
            &tap(1, 1),
            &tap(1, 1),
            Some(&drawn),
            Some(extent(20, 15)),
            Some(&quarters)
        ));
    }

    /// Under the plain identity (no map recorded, with or without the frame's size) the pairing
    /// is byte for byte, as on the base: the tap (5, 3) pairs with (5, 3) only, never with its
    /// double.
    #[test]
    fn da3_fix1_under_the_identity_the_pairing_compares_byte_for_byte() {
        let pressed = sampling(&[(4, 2, 4, 3)]);
        for frame_extent in [Some(extent(16, 9)), None] {
            assert!(sent_as_asked(
                &tap(5, 3),
                &tap(5, 3),
                Some(&pressed),
                frame_extent,
                None
            ));
            assert!(!sent_as_asked(
                &tap(10, 6),
                &tap(5, 3),
                Some(&pressed),
                frame_extent,
                None
            ));
        }
    }

    /// The vertical-brake drag the kernel makes from the press (`x1`, `y1`) to the corner (`x2`,
    /// `y2`), its brake of 100 straight above the corner, with the interface's times and slopes.
    fn vertical(x1: i32, y1: i32, x2: i32, y2: i32) -> InputAction {
        InputAction::SingleTouchDragWithVerticalBrakeV1 {
            x1,
            y1,
            x2,
            y2,
            x3: x2,
            y3: y2 - 100,
            horizontal_duration_ms: 200,
            corner_hold_ms: 150,
            brake_distance_px: 100,
            brake_duration_ms: 200,
            slope_in: 2,
            slope_out: 0,
        }
    }

    /// A drag with a pause and a brake through the press, the corner and the brake's end, with the
    /// vertical-brake drag's three times: drag 200 ms, pause 150 ms, brake 200 ms.
    fn paused((x1, y1): (i32, i32), (x2, y2): (i32, i32), (x3, y3): (i32, i32)) -> InputAction {
        InputAction::SingleTouchDragWithPauseAndBrakeV1 {
            x1,
            y1,
            x2,
            y2,
            drag_duration_ms: 200,
            pause_ms: 150,
            x3,
            y3,
            brake_duration_ms: 200,
        }
    }

    /// Workflow #392 DA-3b (the coordinator's work order, point 2): a scaled run's vertical-brake
    /// step pairs, its effect intent's drag converted by the product's own function. At s = 2
    /// (320x180 on 640x360) the drag from (300, 150), drawn in (300, 150, 1, 1), to the corner
    /// (20, 150), drawn in (20, 150, 1, 1), was sent as the drag with a pause and a brake
    /// (600, 300) → (40, 300) → (40, 100), its brake 200; at s = 3/2 (1280x720 on 1920x1080) the
    /// drag (201, 601) → (901, 501), drawn in (180, 580, 40, 40) and (880, 480, 40, 40), as
    /// (302, 902) → (1352, 752) → (1352, 602), its brake 150 (301.5, 901.5, 1351.5 and 751.5 up).
    #[test]
    fn da3b_a_scaled_vertical_brake_step_pairs_with_the_drag_sent() {
        assert!(sent_as_asked(
            &paused((600, 300), (40, 300), (40, 100)),
            &vertical(300, 150, 20, 150),
            Some(&sampling(&[(300, 150, 1, 1), (20, 150, 1, 1)])),
            Some(extent(640, 360)),
            Some(&scale_record((320, 180), 2, 1))
        ));
        assert!(sent_as_asked(
            &paused((302, 902), (1352, 752), (1352, 602)),
            &vertical(201, 601, 901, 501),
            Some(&sampling(&[(180, 580, 40, 40), (880, 480, 40, 40)])),
            Some(extent(1920, 1080)),
            Some(&scale_record((1280, 720), 3, 2))
        ));
    }

    /// Workflow #392 DA-3b: a step whose input truly is not its effect intent's is still
    /// reported. At s = 2, against the drag of the test above, none of these pairs: the vertical
    /// kind at the device points with a brake of 200, the drag with a pause and a brake braked by
    /// the base's 100 (to (40, 200)), the same drag at the base points, the base drag itself, the
    /// drag one device pixel off at its press, or with a pause of 120. Under the identity (no map
    /// recorded, with or without the frame's size) the drag pairs with itself only, never with the
    /// drag with a pause and a brake through its own points.
    #[test]
    fn da3b_a_mismatched_vertical_brake_step_is_still_reported() {
        let asked = vertical(300, 150, 20, 150);
        let drawn = sampling(&[(300, 150, 1, 1), (20, 150, 1, 1)]);
        let double = scale_record((320, 180), 2, 1);
        for sent in [
            InputAction::SingleTouchDragWithVerticalBrakeV1 {
                x1: 600,
                y1: 300,
                x2: 40,
                y2: 300,
                x3: 40,
                y3: 100,
                horizontal_duration_ms: 200,
                corner_hold_ms: 150,
                brake_distance_px: 200,
                brake_duration_ms: 200,
                slope_in: 2,
                slope_out: 0,
            },
            paused((600, 300), (40, 300), (40, 200)),
            paused((300, 150), (20, 150), (20, 50)),
            asked.clone(),
            paused((601, 300), (40, 300), (40, 100)),
            InputAction::SingleTouchDragWithPauseAndBrakeV1 {
                x1: 600,
                y1: 300,
                x2: 40,
                y2: 300,
                drag_duration_ms: 200,
                pause_ms: 120,
                x3: 40,
                y3: 100,
                brake_duration_ms: 200,
            },
        ] {
            assert!(
                !sent_as_asked(
                    &sent,
                    &asked,
                    Some(&drawn),
                    Some(extent(640, 360)),
                    Some(&double)
                ),
                "{sent:?}"
            );
        }
        for frame_extent in [Some(extent(320, 180)), None] {
            assert!(sent_as_asked(
                &asked,
                &asked,
                Some(&drawn),
                frame_extent,
                None
            ));
            assert!(!sent_as_asked(
                &paused((300, 150), (20, 150), (20, 50)),
                &asked,
                Some(&drawn),
                frame_extent,
                None
            ));
        }
    }

    /// Workflow #392 DA-2b-R: a run's geometry record that names `display_map`, as the task
    /// evidence finds it in effect for an effect intent.
    fn recorded(display_map: TaskGeometryDisplayMap) -> TaskGeometryObservation {
        TaskGeometryObservation {
            phase: TaskGeometryPhase::Initial,
            frame: None,
            observation: None,
            conclusion: TaskGeometryConclusion::Pass,
            trigger: None,
            original_failure: None,
            unavailable: None,
            display_map: Some(display_map),
        }
    }

    /// The `display_map` a geometry record names for a 1280x720 package under a declared rule by
    /// height on the screen: the scale `num / den`, the scale space `width` x 720.
    fn by_height(num: u32, den: u32, width: u32) -> TaskGeometryDisplayMap {
        TaskGeometryDisplayMap {
            kind: DisplayMapKind::Translate,
            scale_num: num,
            scale_den: den,
            scale_width: width,
            scale_height: 720,
            base_width: 1280,
            base_height: 720,
            scale_by: DisplayScaleBy::Height,
            scale_area: Some(DisplayArea::Screen),
            anchor_area: DisplayArea::Screen,
            insets_source: None,
            declared: true,
        }
    }

    /// Workflow #392 DA-2b-R (the work order's values, recorded on a 1334x750 device): with no
    /// rule (each axis its own factor, 667/640 across and 25/24 down) the tap (22, 234) drawn in
    /// the one-pixel box (22, 234, 1, 1), which keeps no whole device pixel inward, was sent at the
    /// pixel holding the box's centre, (23, 244). Under the rule by height on the screen (25/24,
    /// the scale frame 1281x720, room 1 across): the same tap at (23, 244); (466, 283) in
    /// (466, 283, 1, 1), its box in the middle third (moved by half the room, 0), at (485, 295);
    /// (1229, 24) in (1220, 20, 20, 25), its box in the last third (moved by 1), at (1281, 25),
    /// 1230 · 25/24 = 1281.25. The pairing pairs each with that input, not with the input asked.
    #[test]
    fn da2b_r_input_as_sent_gives_the_inputs_recorded_on_1334x750() {
        let device = Some(extent(1334, 750));
        let unruled = recorded(scale_record((1280, 720), 667, 640));
        let ruled = recorded(by_height(25, 24, 1281));
        for (record, asked, drawn, sent) in [
            (&unruled, tap(22, 234), (22, 234, 1, 1), tap(23, 244)),
            (&ruled, tap(22, 234), (22, 234, 1, 1), tap(23, 244)),
            (&ruled, tap(466, 283), (466, 283, 1, 1), tap(485, 295)),
            (&ruled, tap(1229, 24), (1220, 20, 20, 25), tap(1281, 25)),
        ] {
            let sampling = sampling(&[drawn]);
            assert_eq!(
                input_as_sent(&asked, Some(&sampling), device, Some(record)),
                SentInput::Converted(sent.clone()),
                "{asked:?} in {drawn:?}"
            );
            assert!(sent_as_recorded(
                &sent,
                &asked,
                Some(&sampling),
                device,
                Some(record)
            ));
            assert!(!sent_as_recorded(
                &asked,
                &asked,
                Some(&sampling),
                device,
                Some(record)
            ));
        }
    }

    /// Workflow #392 DA-2b-R: on 1560x720 under the rule by height on the screen (scale 1, room
    /// 280 across) a point drawn in a box moves with the third of the box's centre: (120, 320) in
    /// (100, 300, 40, 40), the first third, at (120, 320); (440, 320) in (420, 300, 40, 40),
    /// across the first third line with its centre 440 in the middle third, at (580, 320), moved
    /// by 140; (1200, 320) in (1180, 300, 40, 40), the last third, at (1480, 320), moved by 280.
    #[test]
    fn da2b_r_input_as_sent_moves_each_point_with_its_box_on_1560x720() {
        let device = Some(extent(1560, 720));
        let record = recorded(by_height(1, 1, 1560));
        for (asked, drawn, sent) in [
            (tap(120, 320), (100, 300, 40, 40), tap(120, 320)),
            (tap(440, 320), (420, 300, 40, 40), tap(580, 320)),
            (tap(1200, 320), (1180, 300, 40, 40), tap(1480, 320)),
        ] {
            assert_eq!(
                input_as_sent(&asked, Some(&sampling(&[drawn])), device, Some(&record)),
                SentInput::Converted(sent),
                "{asked:?} in {drawn:?}"
            );
        }
    }

    /// Workflow #392 DA-2b-R: an input on a frame of the base's size is sent as asked, with no
    /// record in effect (the plain identity names no map) and under a record whose rule maps
    /// 1280x720 to itself; so is one whose effect intent recorded no frame size. An input the
    /// product sends nothing for is refused: on 1560x720 the tap (500, 320) lies outside the box
    /// (100, 300, 40, 40) it was drawn in. Under the rule by height a 1440x1080 frame (its scale
    /// frame 960x720, narrower than the base) was a translation the input side did not send under;
    /// Workflow #522 S1 (the coordinator's ruling of 12-14, item 3): it sends under it, and the tap
    /// (22, 234) in (22, 234, 1, 1), its box in the first third (moved by nothing), was sent at
    /// (33, 351), 22 · 3/2 and 234 · 3/2.
    #[test]
    fn da2b_r_input_as_sent_is_as_asked_on_the_base_and_refused_where_nothing_is_sent() {
        let asked = tap(22, 234);
        let drawn = sampling(&[(22, 234, 1, 1)]);
        let base = Some(extent(1280, 720));
        let identity = recorded(by_height(1, 1, 1280));
        for (frame_extent, record) in [
            (base, None),
            (base, Some(&identity)),
            (None, Some(&identity)),
        ] {
            assert_eq!(
                input_as_sent(&asked, Some(&drawn), frame_extent, record),
                SentInput::AsAsked
            );
        }
        let narrow = recorded(by_height(3, 2, 960));
        assert_eq!(
            input_as_sent(
                &asked,
                Some(&drawn),
                Some(extent(1440, 1080)),
                Some(&narrow)
            ),
            SentInput::Converted(tap(33, 351))
        );
        let wide = recorded(by_height(1, 1, 1560));
        assert_eq!(
            input_as_sent(
                &tap(500, 320),
                Some(&sampling(&[(100, 300, 40, 40)])),
                Some(extent(1560, 720)),
                Some(&wide)
            ),
            SentInput::Refused
        );
    }

    /// Workflow #522 S1 (`ledger` revision 14; the coordinator's ruling of 12-14, items 6 and 9): a
    /// record of an instance's rule by the factor 1735 on 2400x1080 names `factor`, 347/200, the
    /// scale space 1383x622 and no scale area, and the map is built again from it: a room of 103
    /// across (the middle moved by 51, the end by 103) and of -98 down (the middle by -49, the end
    /// by -98). (120, 320) in (100, 300, 40, 40), its box's centre in the first third across and the
    /// middle down, was sent at (208, 470): 120 · 1.735 = 208.2 and 271 · 1.735 = 470.19;
    /// (1200, 600) in (1180, 580, 40, 40), the last third both ways, at (2261, 871): 1303 · 1.735 =
    /// 2260.71 and 502 · 1.735 = 870.97; (640, 360) in (620, 340, 40, 40), the middle both ways, at
    /// (1199, 540): 691 · 1.735 = 1198.89 and 311 · 1.735 = 539.59. Each lies inside its box's
    /// device box; the pairing pairs each with it, not with the input asked.
    #[test]
    fn s1_input_as_sent_builds_the_map_of_a_rule_by_a_factor_again_from_its_record() {
        let device = Some(extent(2400, 1080));
        let record = recorded(TaskGeometryDisplayMap {
            kind: DisplayMapKind::Translate,
            scale_num: 347,
            scale_den: 200,
            scale_width: 1383,
            scale_height: 622,
            base_width: 1280,
            base_height: 720,
            scale_by: DisplayScaleBy::Factor,
            scale_area: None,
            anchor_area: DisplayArea::Screen,
            insets_source: None,
            declared: true,
        });
        for (asked, drawn, sent) in [
            (tap(120, 320), (100, 300, 40, 40), tap(208, 470)),
            (tap(1200, 600), (1180, 580, 40, 40), tap(2261, 871)),
            (tap(640, 360), (620, 340, 40, 40), tap(1199, 540)),
        ] {
            let sampling = sampling(&[drawn]);
            assert_eq!(
                input_as_sent(&asked, Some(&sampling), device, Some(&record)),
                SentInput::Converted(sent.clone()),
                "{asked:?} in {drawn:?}"
            );
            assert!(sent_as_recorded(
                &sent,
                &asked,
                Some(&sampling),
                device,
                Some(&record)
            ));
            assert!(!sent_as_recorded(
                &asked,
                &asked,
                Some(&sampling),
                device,
                Some(&record)
            ));
        }
    }

    /// Workflow #522 S4c (`ledger` revision 17): a sampling region that carries the anchor of the
    /// target its input follows converts in that anchor's zones, as the host's exit sent it (both
    /// read the effect intent by `sampled_input_boxes`). The record of the factor 1734 (867/500) on
    /// 2400x1080 with its anchors on the screen: the scale frame 1384x623, rooms of 104 across and
    /// -97 down. The tap (1254, 310) drawn in (1244, 300, 20, 20) under `top` was sent at
    /// (2265, 538): 1306 · 1.734 = 2264.60 and 310 · 1.734 = 537.54; the same region without the
    /// anchor, its centre in the last third across and the middle down, at (2355, 453): 1358 ·
    /// 1.734 = 2354.77 and 261 · 1.734 = 452.57. Each pairs with its own and not with the other's.
    #[test]
    fn s4c_an_anchored_input_pairs_in_its_anchors_zones() {
        let device = Some(extent(2400, 1080));
        let record = recorded(TaskGeometryDisplayMap {
            kind: DisplayMapKind::Translate,
            scale_num: 867,
            scale_den: 500,
            scale_width: 1384,
            scale_height: 623,
            base_width: 1280,
            base_height: 720,
            scale_by: DisplayScaleBy::Factor,
            scale_area: None,
            anchor_area: DisplayArea::Screen,
            insets_source: None,
            declared: true,
        });
        let asked = tap(1254, 310);
        let plain = sampling(&[(1244, 300, 20, 20)]);
        let anchored = plain
            .clone()
            .with_display_anchor(Some(actingcommand_contract::DisplayAnchor::Top));
        assert_eq!(
            input_as_sent(&asked, Some(&anchored), device, Some(&record)),
            SentInput::Converted(tap(2265, 538))
        );
        assert_eq!(
            input_as_sent(&asked, Some(&plain), device, Some(&record)),
            SentInput::Converted(tap(2355, 453))
        );
        for (sent, with_anchor, pairs) in [
            (tap(2265, 538), true, true),
            (tap(2355, 453), true, false),
            (tap(2355, 453), false, true),
            (tap(2265, 538), false, false),
        ] {
            let sampling = if with_anchor { &anchored } else { &plain };
            assert_eq!(
                sent_as_recorded(&sent, &asked, Some(sampling), device, Some(&record)),
                pairs,
                "{sent:?} anchored {with_anchor}"
            );
        }
    }

    /// Workflow #522 S4d (`ledger` revision 17's member, no record shape added): a `point` whose
    /// click declares its own anchor is recorded as the one-pixel region at its point, carrying the
    /// anchor, and converts in that anchor's zones, as the host's exit sent it; the same point
    /// recorded without a region, as a click that declares none is, converts by its own zones. The
    /// record of S4c's test above (the factor 1734 on 2400x1080, its anchors on the screen, rooms of
    /// 104 across and -97 down): the point (1254, 310) under `top` was sent at (2265, 538) (1306 ·
    /// 1.734 = 2264.6 and 310 · 1.734 = 537.5), without the region at (2355, 453) (its own zones, the
    /// last third across and the middle down: 1358 · 1.734 = 2354.8 and 261 · 1.734 = 452.6). Each
    /// pairs with its own record and not with the other's.
    #[test]
    fn s4d_a_point_recorded_as_its_anchored_pixel_pairs_in_its_anchors_zones() {
        let device = Some(extent(2400, 1080));
        let record = recorded(TaskGeometryDisplayMap {
            kind: DisplayMapKind::Translate,
            scale_num: 867,
            scale_den: 500,
            scale_width: 1384,
            scale_height: 623,
            base_width: 1280,
            base_height: 720,
            scale_by: DisplayScaleBy::Factor,
            scale_area: None,
            anchor_area: DisplayArea::Screen,
            insets_source: None,
            declared: true,
        });
        let asked = tap(1254, 310);
        let pixel = sampling(&[(1254, 310, 1, 1)])
            .with_display_anchor(Some(actingcommand_contract::DisplayAnchor::Top));
        assert_eq!(
            input_as_sent(&asked, Some(&pixel), device, Some(&record)),
            SentInput::Converted(tap(2265, 538))
        );
        assert_eq!(
            input_as_sent(&asked, None, device, Some(&record)),
            SentInput::Converted(tap(2355, 453))
        );
        for (sent, recorded_pixel, pairs) in [
            (tap(2265, 538), true, true),
            (tap(2355, 453), true, false),
            (tap(2355, 453), false, true),
            (tap(2265, 538), false, false),
        ] {
            let sampling = recorded_pixel.then_some(&pixel);
            assert_eq!(
                sent_as_recorded(&sent, &asked, sampling, device, Some(&record)),
                pairs,
                "{sent:?} recorded as its pixel {recorded_pixel}"
            );
        }
    }

    /// Workflow #522 S4e (`ledger` revision 17's member, no record shape added): a scan's drag whose
    /// layout declares its anchor records both its one-pixel boxes carrying that anchor and converts
    /// in its zones, as the host's exit sent it. On 1560x720 under the rule by height on the screen
    /// (scale 1, room 280 across, none down) the drag (1000, 340) → (440, 340) under `center` was sent
    /// at (1140, 340) → (580, 340), both ends moved by 140; the same boxes recorded without the anchor
    /// convert by their own centres, the press in the last third moved by 280, at (1280, 340) →
    /// (580, 340). Each pairs with its own record and not with the other's.
    #[test]
    fn s4e_a_scans_drag_recorded_with_its_layouts_anchor_pairs_in_its_zones() {
        let swipe = |x1: i32, x2: i32| InputAction::Swipe {
            x1,
            y1: 340,
            x2,
            y2: 340,
            duration_ms: 300,
        };
        let device = Some(extent(1560, 720));
        let record = recorded(by_height(1, 1, 1560));
        let asked = swipe(1000, 440);
        let plain = sampling(&[(1000, 340, 1, 1), (440, 340, 1, 1)]);
        let anchored = plain
            .clone()
            .with_display_anchor(Some(actingcommand_contract::DisplayAnchor::Center));
        assert_eq!(
            input_as_sent(&asked, Some(&anchored), device, Some(&record)),
            SentInput::Converted(swipe(1140, 580))
        );
        assert_eq!(
            input_as_sent(&asked, Some(&plain), device, Some(&record)),
            SentInput::Converted(swipe(1280, 580))
        );
        for (sent, with_anchor, pairs) in [
            (swipe(1140, 580), true, true),
            (swipe(1280, 580), true, false),
            (swipe(1280, 580), false, true),
            (swipe(1140, 580), false, false),
        ] {
            let sampling = if with_anchor { &anchored } else { &plain };
            assert_eq!(
                sent_as_recorded(&sent, &asked, Some(sampling), device, Some(&record)),
                pairs,
                "{sent:?} recorded with the anchor {with_anchor}"
            );
        }
    }

    /// Workflow #522 S4e fix round 1 (`ledger` revision 17's member, no record shape added): the
    /// tap of a slot whose layout declares its anchor records its region carrying that anchor and
    /// converts in its zones, as the host's exit sent it, where the slot is read. On 1560x720 under
    /// the rule by height on the screen the tap (542, 320) drawn in (542, 320, 1, 1) under `right`
    /// was sent at (822, 320), moved by 280; the same region recorded without the anchor converts by
    /// its centre's zone, the middle third, at (682, 320), moved by 140. Each pairs with its own
    /// record and not with the other's.
    #[test]
    fn s4e_a_slots_tap_recorded_with_its_layouts_anchor_pairs_in_its_zones() {
        let device = Some(extent(1560, 720));
        let record = recorded(by_height(1, 1, 1560));
        let asked = tap(542, 320);
        let plain = sampling(&[(542, 320, 1, 1)]);
        let anchored = plain
            .clone()
            .with_display_anchor(Some(actingcommand_contract::DisplayAnchor::Right));
        assert_eq!(
            input_as_sent(&asked, Some(&anchored), device, Some(&record)),
            SentInput::Converted(tap(822, 320))
        );
        assert_eq!(
            input_as_sent(&asked, Some(&plain), device, Some(&record)),
            SentInput::Converted(tap(682, 320))
        );
        for (sent, with_anchor, pairs) in [
            (tap(822, 320), true, true),
            (tap(682, 320), true, false),
            (tap(682, 320), false, true),
            (tap(822, 320), false, false),
        ] {
            let sampling = if with_anchor { &anchored } else { &plain };
            assert_eq!(
                sent_as_recorded(&sent, &asked, Some(sampling), device, Some(&record)),
                pairs,
                "{sent:?} recorded with the anchor {with_anchor}"
            );
        }
    }
}
