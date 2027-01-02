// SPDX-License-Identifier: AGPL-3.0-only

// REDRAG-FAR (`contracts/selection-graph.md`, "Declaration", `advance`, and "Select over a scan"):
// a forward drag the list did not follow (its press fell on a strip of the list that takes no
// finger) is followed by one whose press lies away from it. The session marks the forward drag made
// right after a forward viewport that repeated the one before it, and only that one; the source
// presses it in the part of its `from` box that lies, along each axis of at least 3 px, at least a
// third of the box's length (rounded up) from the press of the forward drag before it, the longer
// side of it and the lower one on a tie. Its evidence names that part, so that the seed and the
// evidence give its points back; its `to` box and every other move are drawn as before, and two
// repeating forward viewports in a row still fail the scan as before.
//
// The session runs over a fake source that replays synthetic viewports and draws every move as the
// runtime's source does (its seed per move, `drawn_input`, the drag's sampling and the press it
// keeps): SEL-L3's grid of three columns of 100 x 80 px cards at a pitch of 100 px in a 400 x 600
// frame, and SEL-L3b's strip, the same grid turned onto the horizontal axis in a 600 x 400 frame.
// The kernel's own source then runs over real frames without an action seed, online and replayed:
// SEL-L3's 64 x 96 list of one column of cards.

use super::online::{drag_seed, drawn_input, far_part, far_run, forward_press_of};
use super::{
    ScanBrake, ScanDeclaration, ScanDrag, ScanDragMotion, ScanDryRun, ScanEnd, ScanInput,
    ScanPause, ScanReadInstance, ScanReading, ScanSession, ScanSource,
};
use crate::contained_task::{
    ClickRect, ContainedTaskError, ContainedTaskRunError, PointDraw, TouchSampling,
    sampled_drag_with_pause_and_brake, sampled_swipe,
};
use actingcommand_contract::{
    CandidateFeature, CandidateFeatureMap, CandidateIdentitySource, CandidateRect, InputAction,
    InputSamplingEvidence, InputSamplingRegion, ScanAxis, ScanCoverageState,
};
use actingcommand_recognition::color_digest::{ColorDigest, ColorDigestGrid};
use actingcommand_recognition_pack::CandidateLayout;
use actingcommand_selection_policy::{SelectionFactSnapshot, SelectionPolicy};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::Duration;

// The step's action seed of the seeded runs, and the touch keys of the centre-hotspot one.
const SEED: u64 = 0x0123_4567_89ab_cdef;
const TOUCH: TouchSampling = TouchSampling {
    sigma_ratio_milli: 250,
    max_redraws: 8,
    candidate_count: 1,
};
const ACROSS: [i32; 3] = [20, 140, 260];

// The run `far_run` keeps, found by looking at every pixel of the box: those at least
// ⌈length / 3⌉ from `previous` before it and those after it, the longer kept and the lower on a
// tie; a box shorter than 3 px, or one where neither side keeps a pixel, kept whole.
fn far_run_by_pixels(start: i32, length: i32, previous: i32) -> (i32, i32) {
    if length < 3 {
        return (start, length);
    }
    let reach = length.unsigned_abs().div_ceil(3);
    let before = (start..start + length)
        .filter(|pixel| *pixel < previous && pixel.abs_diff(previous) >= reach)
        .collect::<Vec<_>>();
    let after = (start..start + length)
        .filter(|pixel| *pixel > previous && pixel.abs_diff(previous) >= reach)
        .collect::<Vec<_>>();
    let count = |pixels: &[i32]| i32::try_from(pixels.len()).expect("a run's length");
    match (before.first(), after.first()) {
        (None, None) => (start, length),
        (Some(&first), _) if before.len() >= after.len() => (first, count(before.as_slice())),
        (_, Some(&first)) => (first, count(after.as_slice())),
        (Some(&first), None) => (first, count(before.as_slice())),
    }
}

// A run `far_run` gave for the box `length` px from `start` and the press `previous`: at least
// 1 px, inside the box, and along a box of at least 3 px every pixel of it a third of the box's
// length (rounded up) or more from the press.
fn assert_far(case: &str, (start, length, previous): (i32, i32, i32), run: (i32, i32)) {
    let (run_start, run_length) = run;
    assert!(run_length >= 1, "{case}: {run:?}");
    assert!(
        start <= run_start && run_start + run_length <= start + length,
        "{case}: {run:?} outside ({start}, {length})"
    );
    if length >= 3 {
        let reach = length.unsigned_abs().div_ceil(3);
        for pixel in run_start..run_start + run_length {
            assert!(
                pixel.abs_diff(previous) >= reach,
                "{case}: pixel {pixel} of {run:?} is nearer than {reach} to {previous}"
            );
        }
    }
}

// T1: the part of the press box along one axis, case by case: a box shorter than 3 px kept whole,
// a press at either end of the box, in its middle and a pixel off it, two runs as long as each
// other (the lower kept), the boxes of the gates below, and a press outside the box. Then every box
// of 1 to 40 px from two starts against every press from 3 px before it to 3 px after it, held to
// the run found pixel by pixel. And the part of a box is the two axes' runs.
#[test]
fn redrag_far_t1_the_part_keeps_the_longer_run_a_third_of_the_box_from_the_last_press() {
    let table = [
        ("one pixel is kept whole", (10, 1, 10), (10, 1)),
        ("two pixels are kept whole", (10, 2, 11), (10, 2)),
        ("three pixels pressed at the low end", (0, 3, 0), (1, 2)),
        ("three pixels pressed in the middle tie", (0, 3, 1), (0, 1)),
        ("three pixels pressed at the high end", (0, 3, 2), (0, 2)),
        ("four pixels pressed at the second", (0, 4, 1), (3, 1)),
        ("four pixels pressed at the third", (0, 4, 2), (0, 1)),
        ("nine pixels pressed in the middle tie", (0, 9, 4), (0, 2)),
        ("100 px pressed at the low end", (150, 100, 150), (184, 66)),
        ("100 px pressed at the high end", (150, 100, 249), (150, 66)),
        ("100 px pressed at the centre", (150, 100, 200), (150, 17)),
        (
            "100 px pressed a pixel before the centre",
            (150, 100, 199),
            (233, 17),
        ),
        ("20 px pressed at the centre", (20, 20, 30), (20, 4)),
        ("10 px pressed at the centre", (60, 10, 65), (60, 2)),
        ("a press before the box", (100, 30, 50), (100, 30)),
    ];
    for (case, (start, length, previous), expected) in table {
        let run = far_run(start, length, previous);
        assert_eq!(run, expected, "{case}");
        assert_eq!(run, far_run_by_pixels(start, length, previous), "{case}");
        assert_far(case, (start, length, previous), run);
    }
    for length in 1..=40 {
        for start in [0, 13] {
            for previous in start - 3..start + length + 3 {
                let case = format!("({start}, {length}) pressed at {previous}");
                let run = far_run(start, length, previous);
                assert_eq!(run, far_run_by_pixels(start, length, previous), "{case}");
                assert_far(&case, (start, length, previous), run);
            }
        }
    }
    let from = ClickRect {
        x: 150,
        y: 450,
        width: 100,
        height: 20,
    };
    assert_eq!(
        far_part(from, (200, 460)),
        ClickRect {
            x: 150,
            y: 450,
            width: 17,
            height: 4,
        }
    );
}

// One card of the synthetic list, in content coordinates: its leading edge along the axis, its
// leading edge across it, its identity and its signature colour.
#[derive(Debug, Clone)]
struct Card {
    axis: i32,
    cross: i32,
    identity: String,
    color: [u8; 3],
}

// `lines` lines of three distinct cards, the first line at content 60 along the axis.
fn cards(lines: usize) -> Vec<Card> {
    (0..lines * 3)
        .map(|index| Card {
            axis: 60 + 100 * i32::try_from(index / 3).expect("line"),
            cross: ACROSS[index % 3],
            identity: format!("member-{index:02}"),
            color: [
                u8::try_from(index % 32).expect("level"),
                u8::try_from((index / 32) % 32).expect("level"),
                9,
            ],
        })
        .collect()
}

fn domain(list: &[Card]) -> Vec<String> {
    list.iter()
        .map(|card| card.identity.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

fn digest(color: [u8; 3]) -> ColorDigest {
    ColorDigest::from_hex(
        ColorDigestGrid::new(1, 1).expect("grid"),
        &format!("{:02x}{:02x}{:02x}", color[0], color[1], color[2]),
    )
    .expect("digest")
}

fn features(card: &Card) -> CandidateFeatureMap {
    BTreeMap::from([
        (
            "member".to_owned(),
            CandidateFeature::Identity {
                value: card.identity.clone(),
                variant: None,
                source: CandidateIdentitySource::OcrAlias,
                distance: 0,
                confidence: Some(1000),
            },
        ),
        (
            "open".to_owned(),
            CandidateFeature::Boolean {
                value: true,
                confidence: None,
            },
        ),
    ])
}

// The frame of a scan along `axis`: SEL-L3's 400 x 600 grid, or SEL-L3b's 600 x 400 strip.
fn frame(axis: ScanAxis) -> (u32, u32) {
    match axis {
        ScanAxis::Vertical => (400, 600),
        ScanAxis::Horizontal => (600, 400),
    }
}

// The advance's press box and end box along `axis`: 100 x 20 px boxes 300 px apart down the grid,
// 20 x 100 px boxes 300 px apart along the strip.
fn advance_boxes(axis: ScanAxis) -> (ClickRect, ClickRect) {
    let (along, across) = (20, 100);
    let at = |axis_at: i32| match axis {
        ScanAxis::Vertical => ClickRect {
            x: 150,
            y: axis_at,
            width: across,
            height: along,
        },
        ScanAxis::Horizontal => ClickRect {
            x: axis_at,
            y: 150,
            width: along,
            height: across,
        },
    };
    (at(450), at(150))
}

fn rect_json(rect: ClickRect) -> Value {
    json!({"x": rect.x, "y": rect.y, "width": rect.width, "height": rect.height})
}

// One captured frame of the list.
#[derive(Debug, Clone)]
struct View {
    instances: Vec<ScanReadInstance>,
    start: bool,
    end: bool,
}

// The list along `axis` at content offset `offset`: every card that lies in the frame,
// actionable inside the readable band, with its features only then.
fn view(axis: ScanAxis, list: &[Card], offset: i32, start: bool, end: bool) -> View {
    let instances = list
        .iter()
        .filter_map(|card| {
            let along = card.axis - offset;
            (along >= 0 && along + 80 <= 600).then(|| {
                let actionable = along >= 60 && along + 80 <= 540;
                let rect = match axis {
                    ScanAxis::Vertical => CandidateRect {
                        x: card.cross,
                        y: along,
                        width: 100,
                        height: 80,
                    },
                    ScanAxis::Horizontal => CandidateRect {
                        x: along,
                        y: card.cross,
                        width: 80,
                        height: 100,
                    },
                };
                ScanReadInstance {
                    rect,
                    signature: Some(digest(card.color)),
                    actionable,
                    features: if actionable {
                        features(card)
                    } else {
                        CandidateFeatureMap::new()
                    },
                    passed_over: false,
                    name_read: None,
                }
            })
        })
        .collect();
    View {
        instances,
        start,
        end,
    }
}

// What the fake hands out: the dispatched frame, then its captures in order.
struct Script {
    dispatched: Vec<CandidateRect>,
    captures: VecDeque<View>,
}

impl Script {
    // `Pin`: the dispatched frame, and one equal capture, so it settles at once.
    fn starting_with(first: View) -> Self {
        Self {
            dispatched: first
                .instances
                .iter()
                .map(|instance| instance.rect)
                .collect(),
            captures: VecDeque::from([first]),
        }
    }

    // After a move: the moved frame, captured twice, so it settles at the second capture.
    fn then(mut self, moved: View) -> Self {
        self.captures.push_back(moved.clone());
        self.captures.push_back(moved);
        self
    }
}

// The draw of the move `index` of a step drawn with `draw`: the step's seed mixed with the move's
// index, as the runtime's source mixes it.
fn seeded(draw: PointDraw, index: u32) -> PointDraw {
    draw.with_seed(draw.action_seed.map(|seed| drag_seed(seed, index)))
}

// `input` drawn with `draw` as the runtime's source draws a scan's drag: a swipe, or the drag with
// its pause (drawn from the draw's seed, `package` revision 52) and brake.
fn drawn_of(input: ScanInput, draw: PointDraw) -> (InputAction, Option<InputSamplingEvidence>) {
    let drawn = match input {
        ScanInput::Drag {
            from,
            to,
            duration_ms,
        } => sampled_swipe(from, to, duration_ms, draw),
        ScanInput::HeldDrag {
            from,
            to,
            duration_ms,
            pause,
            brake,
        } => sampled_drag_with_pause_and_brake(
            (from, to, duration_ms),
            pause.drawn(draw.action_seed),
            brake.map(|brake| (brake.displacement, brake.duration_ms)),
            draw,
        ),
        ScanInput::Tap { .. } => panic!("the scans of this gate advance by a drag"),
    };
    drawn.expect("a drag drawn in its boxes")
}

// One move the fake was asked for, and how the runtime's source draws it.
#[derive(Debug, Clone)]
struct Drawn {
    drag: ScanDrag,
    action: InputAction,
    sampling: Option<InputSamplingEvidence>,
}

// A scan source that replays a script and draws each move as the runtime's source does: with the
// move's own seed, its press box away from the latest forward drag's press where the session marks
// it, and that press kept.
struct Fake {
    script: Script,
    current: Option<View>,
    clock: Duration,
    draw: PointDraw,
    press: Option<(i32, i32)>,
    drawn: Vec<Drawn>,
}

impl ScanSource for Fake {
    type Error = String;

    fn elapsed(&mut self) -> Duration {
        self.clock
    }

    fn dispatched(&mut self) -> Result<Vec<CandidateRect>, ContainedTaskRunError<String>> {
        Ok(self.script.dispatched.clone())
    }

    fn capture(
        &mut self,
        interval: Duration,
    ) -> Result<Vec<CandidateRect>, ContainedTaskRunError<String>> {
        self.clock += interval;
        let view = self
            .script
            .captures
            .pop_front()
            .ok_or_else(|| ContainedTaskRunError::Boundary("no further capture".to_owned()))?;
        let anchors = view
            .instances
            .iter()
            .map(|instance| instance.rect)
            .collect();
        self.current = Some(view);
        Ok(anchors)
    }

    fn viewport(&mut self) -> Result<ScanReading, ContainedTaskRunError<String>> {
        let view = self
            .current
            .clone()
            .ok_or_else(|| ContainedTaskRunError::Boundary("no capture yet".to_owned()))?;
        Ok(ScanReading {
            instances: view.instances,
            start_check: view.start,
            end_check: view.end,
            frame_id: None,
            suppressed_instances: None,
        })
    }

    fn drag(&mut self, drag: ScanDrag) -> Result<(), ContainedTaskRunError<String>> {
        let (action, sampling) = drawn_of(
            drawn_input(&drag, self.press),
            seeded(self.draw, drag.index),
        );
        if let Some(press) = forward_press_of(&drag, &action) {
            self.press = Some(press);
        }
        self.drawn.push(Drawn {
            drag,
            action,
            sampling,
        });
        Ok(())
    }
}

// The declaration of a scan along `axis` (SEL-L3's grid, or SEL-L3b's strip), advanced by a drag
// of 300 px of finger travel; `patch` changes it.
fn declaration(axis: ScanAxis, patch: impl FnOnce(&mut Value)) -> ScanDeclaration {
    let (from, to) = advance_boxes(axis);
    let (reposition_from, reposition_to, area) = match axis {
        ScanAxis::Vertical => (
            json!({"x": 150, "y": 500, "width": 100, "height": 20}),
            json!({"x": 150, "y": 80, "width": 100, "height": 20}),
            json!({"x": 0, "y": 40, "width": 400, "height": 520}),
        ),
        ScanAxis::Horizontal => (
            json!({"x": 500, "y": 150, "width": 20, "height": 100}),
            json!({"x": 80, "y": 150, "width": 20, "height": 100}),
            json!({"x": 40, "y": 0, "width": 520, "height": 400}),
        ),
    };
    let mut value = json!({
        "identity_feature": "member",
        "axis": axis,
        "advance": {"kind": "drag", "from": rect_json(from), "to": rect_json(to),
                    "duration_ms": 500, "min_content_step_px": 180, "max_content_step_px": 400},
        "reposition": {"kind": "drag", "from": reposition_from, "to": reposition_to,
                       "duration_ms": 400, "max_content_step_px": 480},
        "settle": {"interval_ms": 200, "timeout_ms": 1000},
        "track": {"area": area,
                  "edge_margin_px": 12,
                  "signature": {"rect": {"x": 0, "y": 0, "width": 20, "height": 20},
                                "columns": 1, "rows": 1},
                  "signature_max_distance_milli": 500,
                  "position_tolerance_px": 4,
                  "min_overlap_instances": 2,
                  "spacing": {"max_axis_gap_px": 120, "columns": 3, "max_trailing_gap_px": 200,
                              "max_cross_lead_px": 40, "max_cross_gap_px": 140}},
        "start": {"check": "check/list_start", "rewind": true},
        "end": {"check": "check/list_end"},
        "bounds": {"max_viewports": 32, "max_reposition_viewports": 8, "max_ms": 240000}
    });
    patch(&mut value);
    ScanDeclaration::for_test(value)
}

fn layout(axis: ScanAxis, identities: &[String]) -> CandidateLayout {
    let (order, instance_rect, click, band, name_offset, open_offset) = match axis {
        ScanAxis::Vertical => (
            "top_to_bottom",
            json!({"x": 0, "y": 0, "width": 100, "height": 80}),
            json!({"x": 10, "y": 10, "width": 80, "height": 40}),
            json!({"x": 0, "y": 60, "width": 400, "height": 480}),
            json!({"x": 0, "y": 50}),
            json!({"x": 80, "y": 0}),
        ),
        ScanAxis::Horizontal => (
            "left_to_right",
            json!({"x": 0, "y": 0, "width": 80, "height": 100}),
            json!({"x": 10, "y": 10, "width": 40, "height": 80}),
            json!({"x": 60, "y": 0, "width": 480, "height": 400}),
            json!({"x": 0, "y": 70}),
            json!({"x": 60, "y": 0}),
        ),
    };
    serde_json::from_value(json!({
        "id": "layout/cards", "page_id": "neutral/list", "kind": "repeated_anchor",
        "anchor": "ui/card", "max_instances": 64, "order": order,
        "instance_rect": instance_rect,
        "click": click,
        "readable_band": band,
        "unknown_identity": "reject",
        "features": [
            {"name": "member", "value": "identity", "target": "card/name",
             "offset": name_offset,
             "identity": {
                 "entries": identities.iter().map(|id| json!({"id": id, "aliases": [id]}))
                     .collect::<Vec<_>>(),
                 "recognition": {"kind": "ocr_aliases", "max_distance": 1, "minimum_margin": 1,
                                 "minimum_confidence_milli": 800}}},
            {"name": "open", "value": "passed", "target": "card/open",
             "offset": open_offset}
        ]
    }))
    .expect("layout")
}

// A member set: every open card is a member.
fn policy(identities: &[String]) -> SelectionPolicy {
    let policy: SelectionPolicy = serde_json::from_value(json!({
        "schema_version": "actingcommand.selection-policy.v1",
        "policy_id": "cards-open",
        "applies_to": {
            "candidate_layout_id": "layout/cards",
            "outcome_keys": {"selected": "card_selected", "empty": "card_empty",
                             "insufficient": "card_insufficient",
                             "ambiguous": "card_ambiguous", "unknown": "card_unknown"}
        },
        "fields": [
            {"name": "member", "value_type": {"type": "enum_string", "allowed": identities}},
            {"name": "open", "value_type": {"type": "boolean"}}
        ],
        "facts": [],
        "gates": [{"gate_id": "open",
                   "predicate": {"kind": "boolean_equals",
                                 "value": {"source": "field", "field": "open"},
                                 "expected": true},
                   "on_unknown": {"kind": "drop_candidate"}}],
        "scoring": [],
        "selection": {"mode": "none_allowed", "required_count": 1},
        "tie_break": [{"kind": "candidate_id", "direction": "lowest_first"}]
    }))
    .expect("policy");
    policy.validate().expect("valid policy");
    policy
}

struct Run {
    result: Result<ScanEnd, ContainedTaskRunError<String>>,
    summary: ScanDryRun,
    drawn: Vec<Drawn>,
}

// A session along `axis` over `script`, its moves drawn with `draw`.
fn run(
    axis: ScanAxis,
    scan: &ScanDeclaration,
    list: &[Card],
    script: Script,
    draw: PointDraw,
) -> Run {
    let identities = domain(list);
    let layout = layout(axis, &identities);
    let policy = policy(&identities);
    let facts = SelectionFactSnapshot {
        snapshot_id: "empty".into(),
        snapshot_at_unix_ms: 0,
        facts: BTreeMap::new(),
    };
    let mut session = ScanSession::new(
        scan,
        &layout,
        &policy,
        &facts,
        1_000,
        frame(axis),
        Duration::from_secs(1_800),
    )
    .expect("session");
    let mut fake = Fake {
        script,
        current: None,
        clock: Duration::ZERO,
        draw,
        press: None,
        drawn: Vec::new(),
    };
    let result = session.run(&mut fake);
    let summary = session.summary(result.as_ref().ok());
    Run {
        result,
        summary,
        drawn: fake.drawn,
    }
}

fn offsets(run: &Run) -> Vec<i64> {
    run.summary
        .viewports
        .iter()
        .map(|viewport| viewport.content_offset_px)
        .collect()
}

// Each move's motion, index and mark, in order.
fn marks(run: &Run) -> Vec<(ScanDragMotion, u32, bool)> {
    run.drawn
        .iter()
        .map(|drawn| (drawn.drag.motion, drawn.drag.index, drawn.drag.after_repeat))
        .collect()
}

// The task failure a run ended with.
fn failure(run: &Run) -> &ContainedTaskError {
    match &run.result {
        Err(ContainedTaskRunError::Task(error)) => error,
        other => panic!("expected a task failure, got {other:?}"),
    }
}

fn value(error: &ContainedTaskError, key: &str) -> Value {
    error.outcome().value(key).cloned().unwrap_or(Value::Null)
}

// The list along `axis` from its start to its end in steps of 300 px, its second forward drag
// absorbed: the coverage viewports at 0, 300, 300 (the list did not move), 600 and 760, the end.
fn absorbed_once(axis: ScanAxis, list: &[Card]) -> Script {
    Script::starting_with(view(axis, list, 0, true, false))
        .then(view(axis, list, 300, false, false))
        .then(view(axis, list, 300, false, false))
        .then(view(axis, list, 600, false, false))
        .then(view(axis, list, 760, false, true))
}

// A drag's press box and end box.
fn boxes(input: ScanInput) -> (ClickRect, ClickRect) {
    match input {
        ScanInput::Drag { from, to, .. } | ScanInput::HeldDrag { from, to, .. } => (from, to),
        ScanInput::Tap { .. } => panic!("the scans of this gate advance by a drag"),
    }
}

// The drag `input` with the press box `from` and the end box `to`, its timing, pause and brake
// kept.
fn reboxed(input: ScanInput, from: ClickRect, to: ClickRect) -> ScanInput {
    match input {
        ScanInput::Drag { duration_ms, .. } => ScanInput::Drag {
            from,
            to,
            duration_ms,
        },
        ScanInput::HeldDrag {
            duration_ms,
            pause,
            brake,
            ..
        } => ScanInput::HeldDrag {
            from,
            to,
            duration_ms,
            pause,
            brake,
        },
        ScanInput::Tap { .. } => panic!("the scans of this gate advance by a drag"),
    }
}

// Where a drag presses.
fn press(action: &InputAction) -> (i32, i32) {
    match action {
        InputAction::Swipe { x1, y1, .. }
        | InputAction::SingleTouchDragWithPauseAndBrakeV1 { x1, y1, .. } => (*x1, *y1),
        other => panic!("a drag, got {other:?}"),
    }
}

fn contains(rect: ClickRect, (x, y): (i32, i32)) -> bool {
    (rect.x..rect.x + rect.width).contains(&x) && (rect.y..rect.y + rect.height).contains(&y)
}

fn box_of(region: &InputSamplingRegion) -> ClickRect {
    ClickRect {
        x: region.x(),
        y: region.y(),
        width: region.width(),
        height: region.height(),
    }
}

// What every run over `absorbed_once` with the declared advance `declared`, drawn with the seeded
// `draw`, shows. The scan covers its list at 0, 300, 300, 600 and 760 with four forward drags, the
// session handing each the declared input and marking only the third, made right after the
// viewport that did not move. That one presses inside the declared press box and, along each of its
// axes, a third of the box's length (rounded up) or more from the second's press: it is the
// declared drag with the part `far_part` gives for that press as its press box, drawn with its own
// seed, its evidence names that part and the declared end box, and the evidence's seed and boxes
// give its points back. Every other drag is the one drawn in the declared boxes with its own seed,
// as before. Returns the marked drag's action.
fn assert_redrawn_once(case: &str, run: &Run, declared: ScanInput, draw: PointDraw) -> InputAction {
    assert!(
        matches!(run.result, Ok(ScanEnd::Covered)),
        "{case}: expected complete coverage, got {:?}",
        run.result
    );
    assert_eq!(run.summary.coverage, ScanCoverageState::Complete, "{case}");
    assert_eq!(offsets(run), [0, 300, 300, 600, 760], "{case}");
    assert_eq!(
        marks(run),
        [
            (ScanDragMotion::Advance, 0, false),
            (ScanDragMotion::Advance, 1, false),
            (ScanDragMotion::Advance, 2, true),
            (ScanDragMotion::Advance, 3, false)
        ],
        "{case}"
    );
    let (from, to) = boxes(declared);
    let previous = press(&run.drawn[1].action);
    let part = far_part(from, previous);
    for drawn in &run.drawn {
        assert_eq!(drawn.drag.input, declared, "{case}: the session's input");
        let input = if drawn.drag.after_repeat {
            reboxed(declared, part, to)
        } else {
            declared
        };
        assert_eq!(
            (drawn.action.clone(), drawn.sampling.clone()),
            drawn_of(input, seeded(draw, drawn.drag.index)),
            "{case}: move {}",
            drawn.drag.index
        );
    }
    let marked = &run.drawn[2];
    let pressed = press(&marked.action);
    assert!(
        contains(from, pressed),
        "{case}: {pressed:?} outside {from:?}"
    );
    for (at, length, last) in [
        (pressed.0, from.width, previous.0),
        (pressed.1, from.height, previous.1),
    ] {
        assert!(
            at.abs_diff(last) >= length.unsigned_abs().div_ceil(3),
            "{case}: {pressed:?} too near {previous:?} in {from:?}"
        );
    }
    assert_ne!(part, from, "{case}: the part is less than the press box");
    let evidence = marked
        .sampling
        .as_ref()
        .unwrap_or_else(|| panic!("{case}: a seeded drag names its boxes"));
    let named = evidence
        .source_regions()
        .iter()
        .map(box_of)
        .collect::<Vec<_>>();
    assert_eq!(named, [part, to], "{case}");
    let again = PointDraw {
        action_seed: Some(evidence.action_seed()),
        touch: draw.touch,
    };
    assert_eq!(
        drawn_of(reboxed(declared, named[0], named[1]), again).0,
        marked.action,
        "{case}: the evidence gives the press back"
    );
    marked.action.clone()
}

// T2 (SEL-L3's grid, a uniform draw and a centre-hotspot one): the second forward drag is absorbed;
// the third, and only it, is marked and presses away from the second's press, its evidence naming
// the part it pressed in; the scan covers its list as it would have; every other drag is drawn as
// before. A second absorbed drag in a row, the marked one, still fails the scan
// `selection_scan_end_unconfirmed` at `select_scan_end`, viewport 3, as before.
#[test]
fn redrag_far_t2_the_drag_after_an_absorbed_one_presses_away_from_it_and_names_its_part() {
    let axis = ScanAxis::Vertical;
    let list = cards(12);
    let scan = declaration(axis, |_| {});
    let (from, to) = advance_boxes(axis);
    let declared = ScanInput::Drag {
        from,
        to,
        duration_ms: 500,
    };
    for (case, draw) in [
        ("uniform", PointDraw::uniform(Some(SEED))),
        (
            "centre hotspot",
            PointDraw {
                action_seed: Some(SEED),
                touch: Some(TOUCH),
            },
        ),
    ] {
        let covered = run(axis, &scan, &list, absorbed_once(axis, &list), draw);
        let action = assert_redrawn_once(case, &covered, declared, draw);
        assert!(
            matches!(
                action,
                InputAction::Swipe {
                    duration_ms: 500,
                    ..
                }
            ),
            "{case}: {action:?}"
        );
        assert_eq!(covered.summary.positions, 36, "{case}");
        assert_eq!(covered.summary.members.len(), 36, "{case}");
    }

    let script = Script::starting_with(view(axis, &list, 0, true, false))
        .then(view(axis, &list, 300, false, false))
        .then(view(axis, &list, 300, false, false))
        .then(view(axis, &list, 300, false, false));
    let stuck = run(axis, &scan, &list, script, PointDraw::uniform(Some(SEED)));
    let error = failure(&stuck);
    assert_eq!(error.code().as_str(), "selection_scan_end_unconfirmed");
    assert_eq!(value(error, "stage"), "select_scan_end");
    assert_eq!(value(error, "viewport_index"), 3);
    assert_eq!(
        marks(&stuck),
        [
            (ScanDragMotion::Advance, 0, false),
            (ScanDragMotion::Advance, 1, false),
            (ScanDragMotion::Advance, 2, true)
        ]
    );
    let previous = press(&stuck.drawn[1].action);
    assert_eq!(
        stuck.drawn[2].sampling.as_ref().map(|evidence| evidence
            .source_regions()
            .iter()
            .map(box_of)
            .collect::<Vec<_>>()),
        Some(vec![far_part(from, previous), to])
    );
}

// T3 (SEL-L3b's strip along x): the same along the horizontal axis, where the press box is 20 px
// along the axis and 100 px across it.
#[test]
fn redrag_far_t3_along_the_horizontal_axis_the_drag_after_an_absorbed_one_presses_away_from_it() {
    let axis = ScanAxis::Horizontal;
    let list = cards(12);
    let (from, to) = advance_boxes(axis);
    let declared = ScanInput::Drag {
        from,
        to,
        duration_ms: 500,
    };
    let draw = PointDraw::uniform(Some(SEED));
    let strip = run(
        axis,
        &declaration(axis, |_| {}),
        &list,
        absorbed_once(axis, &list),
        draw,
    );
    assert_redrawn_once("along x", &strip, declared, draw);
    assert_eq!(strip.summary.positions, 36);
    let last = strip
        .summary
        .members
        .iter()
        .find(|member| member.identity == "member-35")
        .expect("the last card is a member");
    assert_eq!((last.content_axis_px, last.cross_px), (1160, 260));
}

// T4 (SEL-L3's grid, the drag with a pause and a brake): the marked drag presses away from the
// second's press as a swipe does, and keeps its end box, its pause and its brake, which moves the
// touch 20 px across the axis from the drag's end.
#[test]
fn redrag_far_t4_a_held_drag_after_an_absorbed_one_presses_away_from_it_and_keeps_its_brake() {
    let axis = ScanAxis::Vertical;
    let list = cards(12);
    let scan = declaration(axis, |value| {
        value["advance"]["pause_ms"] = json!(150);
        value["advance"]["brake"] = json!({"cross_px": 20, "duration_ms": 200});
    });
    let (from, to) = advance_boxes(axis);
    let declared = ScanInput::HeldDrag {
        from,
        to,
        duration_ms: 500,
        pause: ScanPause::fixed(150),
        brake: Some(ScanBrake {
            displacement: (20, 0),
            duration_ms: 200,
        }),
    };
    let draw = PointDraw::uniform(Some(SEED));
    let held = run(axis, &scan, &list, absorbed_once(axis, &list), draw);
    let action = assert_redrawn_once("held", &held, declared, draw);
    let (end, braked, timing) = match action {
        InputAction::SingleTouchDragWithPauseAndBrakeV1 {
            x2,
            y2,
            drag_duration_ms,
            pause_ms,
            x3,
            y3,
            brake_duration_ms,
            ..
        } => (
            (x2, y2),
            (x3, y3),
            (drag_duration_ms, pause_ms, brake_duration_ms),
        ),
        other => panic!("the drag with a pause and a brake, got {other:?}"),
    };
    assert!(contains(to, end), "{end:?} outside {to:?}");
    assert_eq!(braked, (end.0 + 20, end.1));
    assert_eq!(timing, (500, 150, 200));
}

// T5 without frames (the kernel path's press box and end box): the forward drag marked as made
// right after an absorbed one, the forward drag before it pressed at (30, 65), the centre of the
// press box (20, 60, 20, 10), is drawn in the part (20, 60, 4, 2) of that box and its declared end
// box (20, 20, 20, 10). Without an action seed, as the kernel's source draws a run's drags, it is
// the swipe between their centres, (22, 61) to (30, 25), and names no evidence, nothing having
// been drawn at random. Unmarked, the same drag is drawn in its declared boxes.
#[test]
fn redrag_far_t5_without_a_seed_the_marked_drag_is_drawn_at_its_parts_centre_with_no_evidence() {
    let from = ClickRect {
        x: 20,
        y: 60,
        width: 20,
        height: 10,
    };
    let to = ClickRect {
        x: 20,
        y: 20,
        width: 20,
        height: 10,
    };
    let declared = ScanInput::Drag {
        from,
        to,
        duration_ms: 300,
    };
    let marked = ScanDrag {
        motion: ScanDragMotion::Advance,
        input: declared,
        index: 1,
        after_repeat: true,
    };
    let input = drawn_input(&marked, Some((30, 65)));
    assert_eq!(
        input,
        ScanInput::Drag {
            from: ClickRect {
                x: 20,
                y: 60,
                width: 4,
                height: 2,
            },
            to,
            duration_ms: 300,
        }
    );
    let (action, sampling) = drawn_of(input, seeded(PointDraw::uniform(None), marked.index));
    assert_eq!(
        action,
        InputAction::Swipe {
            x1: 22,
            y1: 61,
            x2: 30,
            y2: 25,
            duration_ms: 300,
        }
    );
    assert!(sampling.is_none(), "{sampling:?}");
    let unmarked = ScanDrag {
        motion: ScanDragMotion::Advance,
        input: declared,
        index: 1,
        after_repeat: false,
    };
    assert_eq!(drawn_input(&unmarked, Some((30, 65))), declared);
}

// The kernel's own source over real frames (SEL-L3's kernel path): a 64 x 96 list holds one column
// of cards, card k a noise marker (the anchor template, 8 x 6 px) at x 4 and content y 10 + 12 k
// with a 4 x 4 patch of its own colour to its right (its signature). Pixel (0, 0) is red on the
// list page, pixel (1, 0) green at the list's start and pixel (2, 0) blue at its end. The readable
// band lies below every card, so no card is actionable and no text is read. The scan's runs draw
// without an action seed, so every drag runs between its boxes' centres.
mod kernel_path {
    use super::super::online::run_scan;
    use super::{far_part, policy};
    use crate::contained_task::*;
    use actingcommand_device::CaptureBackendName;
    use actingcommand_recognition_pack::{AssetResolver, RecognitionPack, RecognitionPackResult};
    use actingcommand_selection_policy::SelectionFactSnapshot;
    use serde_json::json;

    const WIDTH: u32 = 64;
    const HEIGHT: u32 = 96;
    const CARDS: u32 = 6;

    // Deterministic pixel noise: a shifted copy of it correlates with it near zero.
    fn noise(x: u32, y: u32) -> [u8; 3] {
        let mut state = u64::from(y * 64 + x).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ 0x2545_f491;
        let mut next = || {
            state ^= state >> 33;
            state = state.wrapping_mul(0xff51_afd7_ed55_8ccd);
            state ^= state >> 33;
            (state & 0xff) as u8
        };
        [next(), next(), next()]
    }

    fn image(width: u32, height: u32, pixel: impl Fn(u32, u32) -> [u8; 3]) -> Frame {
        let pixel = &pixel;
        Frame::from_pixels(
            width,
            height,
            (0..height)
                .flat_map(|y| (0..width).flat_map(move |x| pixel(x, y)))
                .collect(),
            PixelFormat::Rgb8,
            CaptureBackendName::FixtureSimulation,
        )
        .expect("fixture frame")
    }

    // The list at content offset `offset`, with its start and end marks.
    fn list(offset: u32, start: bool, end: bool) -> Frame {
        image(WIDTH, HEIGHT, |x, y| {
            match (x, y) {
                (0, 0) => return [255, 0, 0],
                (1, 0) if start => return [0, 255, 0],
                (2, 0) if end => return [0, 0, 255],
                _ => {}
            }
            let content = y + offset;
            for card in 0..CARDS {
                let top = 10 + 12 * card;
                if (top..top + 6).contains(&content) && (4..12).contains(&x) {
                    return noise(x - 4, content - top);
                }
                if (top..top + 4).contains(&content) && (12..16).contains(&x) {
                    let level = u8::try_from(30 + 36 * card).expect("level");
                    return [level, 220 - level / 2, 90];
                }
            }
            [30, 31, 32]
        })
    }

    #[derive(Debug)]
    struct Marker(Vec<u8>);

    impl AssetResolver for Marker {
        fn read_asset(&self, path: &str) -> RecognitionPackResult<Vec<u8>> {
            assert_eq!(path, "assets/card.png");
            Ok(self.0.clone())
        }
    }

    // A prepared task whose one select step `pick` runs on the list page over the card layout.
    fn scan_task() -> PreparedContainedTask {
        let pack: RecognitionPack = serde_json::from_value(json!({
            "schema_version": "0.7",
            "game": "neutral",
            "server": "test",
            "coordinate_space": {"width": WIDTH, "height": HEIGHT},
            "defaults": {"match_metric": "ccoeff_normed", "color_max_distance": 0.0},
            "targets": [
                {"type": "color", "id": "page/list",
                 "region": {"x": 0, "y": 0, "width": 1, "height": 1}, "expected": [255, 0, 0]},
                {"type": "color", "id": "check/list_start",
                 "region": {"x": 1, "y": 0, "width": 1, "height": 1}, "expected": [0, 255, 0]},
                {"type": "color", "id": "check/list_end",
                 "region": {"x": 2, "y": 0, "width": 1, "height": 1}, "expected": [0, 0, 255]},
                {"type": "template", "id": "ui/card", "template_path": "assets/card.png",
                 "region": "full_frame", "threshold": 0.95},
                {"type": "ocr", "id": "card/name",
                 "region": {"x": 0, "y": 0, "width": 8, "height": 6},
                 "languages": ["en"], "timeout_ms": 2000, "match_mode": "exact",
                 "expected": ["a"], "case_sensitive": true, "minimum_confidence": 0.8,
                 "model_ref": "PP-OCRv6_medium", "model_sha256": "a".repeat(64)}
            ],
            "candidate_layouts": [{
                "id": "layout/cards", "page_id": "neutral/list", "kind": "repeated_anchor",
                "anchor": "ui/card", "max_instances": 16, "order": "top_to_bottom",
                "instance_rect": {"x": 0, "y": 0, "width": 16, "height": 8},
                "click": {"x": 2, "y": 1, "width": 4, "height": 4},
                "readable_band": {"x": 0, "y": 88, "width": 64, "height": 8},
                "unknown_identity": "reject",
                "features": [{"name": "member", "value": "identity", "target": "card/name",
                              "offset": {"x": 0, "y": 0},
                              "identity": {
                                  "entries": [{"id": "member-a", "aliases": ["a"]}],
                                  "recognition": {"kind": "ocr_aliases", "max_distance": 1,
                                                  "minimum_margin": 1,
                                                  "minimum_confidence_milli": 800}}}]
            }]
        }))
        .expect("recognition pack");
        let marker = image(8, 6, noise).png_for_artifact().expect("marker PNG");
        let evaluator = RecognitionEvaluator::with_asset_resolver(pack, Arc::new(Marker(marker)))
            .expect("recognition evaluator");
        let control: TaskControl = serde_json::from_value(json!({
            "schema_version": "Lab-1y.control.v1",
            "package_id": "neutral.scan.task",
            "execution_mode": "navigable_route",
            "game": "neutral",
            "server": "test",
            "resolution": {"width": WIDTH, "height": HEIGHT},
            "entry_task_id": "task",
            "capture_interval_ms": 1,
            "step_timeout_ms": 10_000,
            "timeout_ms": 60_000
        }))
        .expect("task control");
        let mut program: TaskProgram = serde_json::from_value(json!({
            "schema_version": "0.6",
            "task_id": "task",
            "game": "neutral",
            "server_scope": ["test"],
            "coordinate_space": {"width": WIDTH, "height": HEIGHT},
            "target_page": "list",
            "operations": [{
                "id": "pick", "from": "list", "unguarded_trusted_coordinate": true,
                "select": {"layout_id": "layout/cards",
                           "policy": {"path": "policies/select.json", "sha256": "b".repeat(64)}}
            }]
        }))
        .expect("task program");
        program.operations[0].prepared_select = Some(Box::new(
            selection::PreparedSelect::for_test("layout/cards", policy(&["member-a".to_owned()])),
        ));
        let page_set: PageSet = serde_json::from_value(json!({
            "schema_version": "0.3",
            "pages": [{"id": "neutral/list", "required": ["page/list"]}]
        }))
        .expect("page set");
        let detector = PageDetector::new(page_set).expect("page detector");
        detector
            .validate(&evaluator)
            .expect("page detector targets");
        PreparedContainedTask {
            control,
            program,
            evaluator,
            detector,
            entry_page: None,
            scheduling_outcome: None,
            post_admission_ocr: None,
            post_admission_fields: None,
            entry_count: 1,
            task_count: 1,
        }
    }

    // The scan over the card list: the advance from the box (20, 60, 20, 10) to (20, 20, 20, 10),
    // its centres (30, 65) and (30, 25).
    fn card_scan() -> ScanDeclaration {
        ScanDeclaration::for_test(json!({
            "identity_feature": "member",
            "axis": "vertical",
            "advance": {"kind": "drag",
                        "from": {"x": 20, "y": 60, "width": 20, "height": 10},
                        "to": {"x": 20, "y": 20, "width": 20, "height": 10},
                        "duration_ms": 300, "min_content_step_px": 12,
                        "max_content_step_px": 40},
            "reposition": {"kind": "drag",
                           "from": {"x": 20, "y": 70, "width": 20, "height": 10},
                           "to": {"x": 20, "y": 10, "width": 20, "height": 10},
                           "duration_ms": 300, "max_content_step_px": 60},
            "settle": {"interval_ms": 1, "timeout_ms": 1000},
            "track": {"area": {"x": 0, "y": 4, "width": WIDTH, "height": 92},
                      "edge_margin_px": 2,
                      "signature": {"rect": {"x": 8, "y": 0, "width": 4, "height": 4},
                                    "columns": 1, "rows": 1},
                      "signature_max_distance_milli": 500,
                      "position_tolerance_px": 1,
                      "min_overlap_instances": 2,
                      "spacing": {"max_axis_gap_px": 20, "columns": 1,
                                  "max_trailing_gap_px": 100, "max_cross_lead_px": 10,
                                  "max_cross_gap_px": 10}},
            "start": {"check": "check/list_start", "rewind": false},
            "end": {"check": "check/list_end"},
            "bounds": {"max_viewports": 8, "max_reposition_viewports": 4, "max_ms": 60_000}
        }))
    }

    fn no_facts() -> SelectionFactSnapshot {
        SelectionFactSnapshot {
            snapshot_id: "empty".into(),
            snapshot_at_unix_ms: 0,
            facts: BTreeMap::new(),
        }
    }

    // A runtime that shows the list as the inputs it took left it, however often it is captured,
    // and keeps every trace and input: the list at its top with its start mark before any input,
    // at its top without it after the first (the list absorbed it), and at its top with its end
    // mark after the second and any later one. A replay sends a forward drag's input as a run
    // does, so both passes count the same inputs.
    struct Recording {
        traces: Vec<ContainedTaskTrace>,
        inputs: Vec<InputAction>,
    }

    impl ContainedTaskRuntime for Recording {
        type Error = ContainedTaskError;

        fn capture(&mut self) -> Result<ObservedFrame, ContainedTaskError> {
            let shown = match self.inputs.len() {
                0 => list(0, true, false),
                1 => list(0, false, false),
                _ => list(0, false, true),
            };
            Ok(ObservedFrame::from(shown))
        }

        fn input(
            &mut self,
            action: InputAction,
            _frame: Option<InputFrameContext>,
        ) -> Result<(), ContainedTaskError> {
            self.inputs.push(action);
            Ok(())
        }

        fn record(&mut self, trace: ContainedTaskTrace) -> Result<(), ContainedTaskError> {
            self.traces.push(trace);
            Ok(())
        }
    }

    // Each effect intent's action and sampling evidence, in order.
    fn intents(runtime: &Recording) -> Vec<(InputAction, Option<InputSamplingEvidence>)> {
        runtime
            .traces
            .iter()
            .filter_map(|trace| match trace {
                ContainedTaskTrace::EffectIntent {
                    action, sampling, ..
                } => Some((action.clone(), sampling.clone())),
                _ => None,
            })
            .collect()
    }

    // T5, the draw without a seed, online and replayed alike, over the runtime above, so neither
    // pass depends on how many captures a settle takes: the list starts at its top, absorbs the
    // first forward drag and shows its end mark, still at its top, after the second, as SEL-L3's
    // kernel path shows it after its one drag. (A list that moved would open a gap between the
    // readable bands, 8 px long as a card is, which a corrective reverse drag closes: one input
    // more online, and a move a replay holds no frame for.) The first drag runs between its
    // boxes' centres, (30, 65) to (30, 25); the second, made right after the viewport that did not
    // move, presses at the centre of the part of its press box away from (30, 65), not at the
    // box's: the part is (20, 60, 4, 2), the 4 px of the box's 20 at least 7 px left of x 30 and
    // the 2 px of its 10 at least 4 px above y 65, and its centre (22, 61); it still ends at
    // (30, 25). These two are the scan's only inputs, each the effect intent of that action with
    // no evidence (nothing was drawn) and the input that follows it. The end follows from the
    // session: the second forward viewport passes the end check, which `EndTest` takes before the
    // repeats, no band moved, so no corrective follows, and `Decide` finds the first card's
    // position unread (no card lies in the readable band): `selection_scan_position_unread`, as
    // SEL-L3's kernel path fails.
    #[test]
    fn redrag_far_t5_without_a_seed_the_drag_after_an_absorbed_one_presses_at_its_parts_centre() {
        let task = scan_task();
        let from = ClickRect {
            x: 20,
            y: 60,
            width: 20,
            height: 10,
        };
        let part = far_part(from, (30, 65));
        assert_eq!(
            part,
            ClickRect {
                x: 20,
                y: 60,
                width: 4,
                height: 2,
            }
        );
        assert_eq!(
            (part.x + part.width / 2, part.y + part.height / 2),
            (22, 61)
        );
        let declared = InputAction::Swipe {
            x1: 30,
            y1: 65,
            x2: 30,
            y2: 25,
            duration_ms: 300,
        };
        let redrawn = InputAction::Swipe {
            x1: 22,
            y1: 61,
            x2: 30,
            y2: 25,
            duration_ms: 300,
        };
        for replay in [false, true] {
            let mut runtime = Recording {
                traces: Vec::new(),
                inputs: Vec::new(),
            };
            let error = run_scan(
                &task,
                &mut runtime,
                ("pick", &card_scan()),
                (&no_facts(), 1_000),
                replay,
            )
            .expect_err("no card is readable");
            // A task failure, not the runtime's: no pass runs out of frames.
            let error = match error {
                ContainedTaskRunError::Task(error) => error,
                other => panic!("replay {replay}: expected a task failure, got {other:?}"),
            };
            assert_eq!(
                error.code().as_str(),
                "selection_scan_position_unread",
                "replay {replay}"
            );
            assert_eq!(
                runtime.inputs,
                [declared.clone(), redrawn.clone()],
                "replay {replay}"
            );
            assert_eq!(
                intents(&runtime),
                [(declared.clone(), None), (redrawn.clone(), None)],
                "replay {replay}"
            );
        }
    }
}
