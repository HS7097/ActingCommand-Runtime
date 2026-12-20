// SPDX-License-Identifier: AGPL-3.0-only

// A drag's pause written as a range (`package` revision 52; the coordinator's work order of 12-20;
// `contracts/selection-graph.md`, "Declaration", a drag's `pause_ms`): a scan's drag (its advance,
// its reposition, a seek's drag within its sought page) may write `pause_ms` as
// `{"min_ms": a, "max_ms": b}`, and each drag then holds one whole number of milliseconds from a to
// b drawn by its own action seed (the step's seed mixed with the drag's index), apart from its
// points; the action its effect intent records and its input sends carries the number drawn. A
// whole number holds as written, byte for byte as before, and a = b is that number. Admission
// refuses a of 0, a above b, and a drag whose duration, b and brake together pass the contract's
// bound of an input's duration, as `hold=invalid`, as it refuses a pause of 0.
//
// The declarations are SEL-L3's kernel path's over a 64 x 96 list (an advance of 300 ms from the
// box (20, 60, 20, 10) to (20, 20, 20, 10), a reposition of 300 ms) and, for the drag within a
// sought page, one paged by page-order evidence whose seek drags 400 ms; the numbers are neutral.
// The kernel's own source then runs over real frames with an action seed.

use super::online::drag_seed;
use super::{Moves, MovesInvalid, ScanDeclaration, ScanInput, ScanPause};
use crate::contained_task::ClickRect;
use actingcommand_contract::MAX_INPUT_DURATION_MS;
use actingcommand_selection_policy::SelectionPolicy;
use serde_json::{Value, json};
use std::collections::BTreeSet;

// The step's action seed of the seeded draws.
const SEED: u64 = 0x0fed_cba9_8765_4321;

// The advance's press box and end box, and the reposition's.
const ADVANCE_FROM: ClickRect = ClickRect {
    x: 20,
    y: 60,
    width: 20,
    height: 10,
};
const ADVANCE_TO: ClickRect = ClickRect {
    x: 20,
    y: 20,
    width: 20,
    height: 10,
};
const REPOSITION_FROM: ClickRect = ClickRect {
    x: 20,
    y: 70,
    width: 20,
    height: 10,
};
const REPOSITION_TO: ClickRect = ClickRect {
    x: 20,
    y: 10,
    width: 20,
    height: 10,
};

// The durations of the advance, the reposition and the drag within a sought page.
const ADVANCE_MS: u64 = 300;
const REPOSITION_MS: u64 = 300;
const WITHIN_MS: u64 = 400;

fn rect_json(rect: ClickRect) -> Value {
    json!({"x": rect.x, "y": rect.y, "width": rect.width, "height": rect.height})
}

// The scan over SEL-L3's kernel-path list; `patch` changes it.
fn declaration(patch: impl FnOnce(&mut Value)) -> Value {
    let mut value = json!({
        "identity_feature": "member",
        "axis": "vertical",
        "advance": {"kind": "drag", "from": rect_json(ADVANCE_FROM), "to": rect_json(ADVANCE_TO),
                    "duration_ms": ADVANCE_MS, "min_content_step_px": 12,
                    "max_content_step_px": 40},
        "reposition": {"kind": "drag", "from": rect_json(REPOSITION_FROM),
                       "to": rect_json(REPOSITION_TO), "duration_ms": REPOSITION_MS,
                       "max_content_step_px": 60},
        "settle": {"interval_ms": 1, "timeout_ms": 1000},
        "track": {"area": {"x": 0, "y": 4, "width": 64, "height": 92},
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
    });
    patch(&mut value);
    value
}

// The drag within a sought page: down from the advance's press box to its end box over
// `WITHIN_MS`, with `members` written on it.
fn within_drag(members: impl FnOnce(&mut Value)) -> Value {
    let mut drag = json!({"kind": "drag", "from": rect_json(ADVANCE_FROM),
                          "to": rect_json(ADVANCE_TO), "duration_ms": WITHIN_MS,
                          "min_content_step_px": 1, "max_content_step_px": 40});
    members(&mut drag);
    drag
}

// The scan paged by page-order evidence (one page check) whose seek drags `within` inside the
// sought page.
fn seeking(within: Value) -> Value {
    declaration(|value| {
        value["advance"] = json!({
            "kind": "rect",
            "rect": {"x": 50, "y": 40, "width": 10, "height": 10},
            "back_rect": {"x": 2, "y": 40, "width": 10, "height": 10},
            "page_order": {"checks": ["check/page_0"], "page_step_px": 60,
                           "seek": {"variable": "stage", "members": [["member-a"]],
                                    "within_page": within}}
        });
    })
}

// Where a scan's drag stands: its advance, its reposition, or a seek's drag within the sought
// page.
#[derive(Debug, Clone, Copy)]
enum Place {
    Advance,
    Reposition,
    WithinPage,
}

impl Place {
    const ALL: [Self; 3] = [Self::Advance, Self::Reposition, Self::WithinPage];

    // The drag's own duration.
    const fn duration_ms(self) -> u64 {
        match self {
            Self::Advance => ADVANCE_MS,
            Self::Reposition => REPOSITION_MS,
            Self::WithinPage => WITHIN_MS,
        }
    }

    // How admission refuses a pause or a brake of the drag here.
    const fn refusal(self) -> MovesInvalid {
        match self {
            Self::Advance => MovesInvalid::AdvanceHold,
            Self::Reposition => MovesInvalid::RepositionHold,
            Self::WithinPage => MovesInvalid::WithinPageHold,
        }
    }

    // The scan whose drag here writes `pause_ms` and, when given, the brake of `brake_ms`.
    fn scan(self, pause: Value, brake_ms: Option<u64>) -> Value {
        let write = |drag: &mut Value| {
            drag["pause_ms"] = pause;
            if let Some(brake_ms) = brake_ms {
                drag["brake"] = json!({"cross_px": 20, "duration_ms": brake_ms});
            }
        };
        match self {
            Self::Advance => declaration(|value| write(&mut value["advance"])),
            Self::Reposition => declaration(|value| write(&mut value["reposition"])),
            Self::WithinPage => seeking(within_drag(write)),
        }
    }
}

// The refusal admission gives the scan `value`'s moves, `None` when it resolves them.
fn refusal(value: Value) -> Option<MovesInvalid> {
    Moves::of(&ScanDeclaration::for_test(value)).err()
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

// T1, the draw: a range's pause, drawn from each of 32 drags' own seeds (the step's seed mixed
// with the drag's index), lies within its bounds, is the same when drawn again from the same seed,
// and is not one value for every index; a range of two values draws both. A range of one value,
// and a whole number, is that number, whatever the seed; without a seed a range holds its middle,
// rounded down, as such a drag presses its boxes' centres.
#[test]
fn hold_range_t1_a_range_is_drawn_within_its_bounds_by_each_drags_own_seed() {
    let range = ScanPause {
        min_ms: 1_200,
        max_ms: 1_800,
    };
    let mut drawn = BTreeSet::new();
    for index in 0..32 {
        let seed = drag_seed(SEED, index);
        let pause = range.drawn(Some(seed));
        assert!((1_200..=1_800).contains(&pause), "drag {index}: {pause}");
        assert_eq!(range.drawn(Some(seed)), pause, "drag {index}: drawn again");
        drawn.insert(pause);
    }
    assert!(drawn.len() > 1, "one pause for every drag: {drawn:?}");
    let two = ScanPause {
        min_ms: 700,
        max_ms: 701,
    };
    assert_eq!(
        (0..64)
            .map(|index| two.drawn(Some(drag_seed(SEED, index))))
            .collect::<BTreeSet<_>>(),
        BTreeSet::from([700, 701])
    );
    let one = ScanPause {
        min_ms: 900,
        max_ms: 900,
    };
    assert_eq!(one, ScanPause::fixed(900));
    for seed in [None, Some(0), Some(SEED), Some(drag_seed(SEED, 3))] {
        assert_eq!(one.drawn(seed), 900, "{seed:?}");
    }
    assert_eq!(range.drawn(None), 1_500);
    assert_eq!(two.drawn(None), 700);
}

// T2, the declaration: a pause written as a whole number resolves every drag of the scan to the
// held drag that pauses exactly that number, as before; written `{"min_ms": a, "max_ms": a}` to the
// very same moves; written as a range to the held drags that carry the range, the corrective and
// the reverse ones too, at each of the three places a drag stands.
#[test]
fn hold_range_t2_a_whole_number_and_a_range_of_one_value_resolve_to_the_same_moves() {
    let advance = |from, to, pause| ScanInput::HeldDrag {
        from,
        to,
        duration_ms: ADVANCE_MS,
        pause,
        brake: None,
    };
    let fixed = ScanDeclaration::for_test(Place::Advance.scan(json!(900), None));
    let one =
        ScanDeclaration::for_test(Place::Advance.scan(json!({"min_ms": 900, "max_ms": 900}), None));
    let fixed = Moves::of(&fixed).expect("a whole number");
    let one = Moves::of(&one).expect("a range of one value");
    assert_eq!(
        fixed.advance,
        advance(ADVANCE_FROM, ADVANCE_TO, ScanPause::fixed(900))
    );
    assert_eq!(
        fixed.corrective,
        advance(ADVANCE_TO, ADVANCE_FROM, ScanPause::fixed(900))
    );
    assert_eq!(
        [
            one.advance,
            one.corrective,
            one.rewind,
            one.reposition_forward
        ],
        [
            fixed.advance,
            fixed.corrective,
            fixed.rewind,
            fixed.reposition_forward
        ]
    );

    let range = ScanPause {
        min_ms: 1_200,
        max_ms: 1_800,
    };
    let written = json!({"min_ms": 1_200, "max_ms": 1_800});
    let scan = ScanDeclaration::for_test(Place::Advance.scan(written.clone(), None));
    let moves = Moves::of(&scan).expect("an advance's range");
    assert_eq!(moves.advance, advance(ADVANCE_FROM, ADVANCE_TO, range));
    assert_eq!(moves.corrective, advance(ADVANCE_TO, ADVANCE_FROM, range));
    let reposition = |from, to| ScanInput::HeldDrag {
        from,
        to,
        duration_ms: REPOSITION_MS,
        pause: range,
        brake: None,
    };
    let scan = ScanDeclaration::for_test(Place::Reposition.scan(written.clone(), None));
    let moves = Moves::of(&scan).expect("a reposition's range");
    assert_eq!(moves.rewind, reposition(REPOSITION_TO, REPOSITION_FROM));
    assert_eq!(
        moves.reposition_forward,
        reposition(REPOSITION_FROM, REPOSITION_TO)
    );
    let within = |from, to| ScanInput::HeldDrag {
        from,
        to,
        duration_ms: WITHIN_MS,
        pause: range,
        brake: None,
    };
    let scan = ScanDeclaration::for_test(Place::WithinPage.scan(written, None));
    let moves = Moves::of(&scan).expect("a drag within the sought page's range");
    let drags = moves.within.expect("the drag within the sought page");
    assert_eq!(drags.forward, within(ADVANCE_FROM, ADVANCE_TO));
    assert_eq!(drags.reverse, within(ADVANCE_TO, ADVANCE_FROM));
}

// T3, admission: at each of the three places, a pause of 0, a range whose least is 0 or above its
// most, and a drag whose duration, its pause at its most and its brake together pass the contract's
// bound of an input's duration are refused `hold=invalid` (the advance's, the reposition's, the
// seek's `within_page=hold_invalid`), the bound taken at the most whatever the least is; the drag
// that reaches the bound exactly is admitted, with a whole number as with a range. A range with
// another member, without its most, and a pause that is no whole number do not read.
#[test]
fn hold_range_t3_admission_refuses_0_a_least_above_its_most_and_a_most_past_the_input_bound() {
    let detail = |place: Place, pause: Value, brake_ms: Option<u64>| {
        refusal(place.scan(pause, brake_ms)).map(MovesInvalid::detail)
    };
    for place in Place::ALL {
        let refused = Some(place.refusal().detail());
        let room = MAX_INPUT_DURATION_MS - place.duration_ms();
        for (case, pause, brake_ms) in [
            ("a whole number 0", json!(0), None),
            ("a least of 0", json!({"min_ms": 0, "max_ms": 500}), None),
            (
                "a least above its most",
                json!({"min_ms": 600, "max_ms": 500}),
                None,
            ),
            ("a whole number past the bound", json!(room + 1), None),
            (
                "a most past the bound",
                json!({"min_ms": 100, "max_ms": room + 1}),
                None,
            ),
            (
                "a most past the bound beside a brake",
                json!({"min_ms": 100, "max_ms": room - 250 + 1}),
                Some(250),
            ),
        ] {
            assert_eq!(detail(place, pause, brake_ms), refused, "{place:?}: {case}");
        }
        for (case, pause, brake_ms) in [
            ("a whole number at the bound", json!(room), None),
            (
                "a most at the bound",
                json!({"min_ms": 100, "max_ms": room}),
                None,
            ),
            (
                "a most at the bound beside a brake",
                json!({"min_ms": 100, "max_ms": room - 250}),
                Some(250),
            ),
            (
                "a range of one value",
                json!({"min_ms": 1, "max_ms": 1}),
                None,
            ),
        ] {
            assert_eq!(detail(place, pause, brake_ms), None, "{place:?}: {case}");
        }
        for (case, pause) in [
            (
                "another member",
                json!({"min_ms": 100, "max_ms": 200, "step_ms": 10}),
            ),
            ("no most", json!({"min_ms": 100})),
            ("a negative number", json!(-5)),
            ("a text", json!("1500")),
        ] {
            assert!(
                serde_json::from_value::<ScanDeclaration>(place.scan(pause, None)).is_err(),
                "{place:?}: {case}"
            );
        }
    }
    assert_eq!(
        MovesInvalid::AdvanceHold.detail(),
        "scan advance=drag hold=invalid"
    );
    assert_eq!(
        MovesInvalid::WithinPageHold.detail(),
        "scan seek within_page=hold_invalid"
    );
}

// The kernel's own source over real frames (SEL-L3's kernel path, as REDRAG-FAR's gate runs it): a
// 64 x 96 list holds one column of cards, card k a noise marker (the anchor template, 8 x 6 px) at
// x 4 and content y 10 + 12 k with a 4 x 4 patch of its own colour to its right (its signature).
// Pixel (0, 0) is red on the list page, pixel (1, 0) green at the list's start and pixel (2, 0)
// blue at its end. The readable band lies below every card, so no card is actionable and no text is
// read. The runs draw with the step's action seed `SEED`, as a run's select step does.
mod kernel_path {
    use super::super::online::{drag_seed, far_part, run_scan_drawn};
    use super::{ADVANCE_FROM, ADVANCE_MS, ADVANCE_TO, SEED, ScanPause, policy};
    use crate::contained_task::*;
    use actingcommand_device::CaptureBackendName;
    use actingcommand_recognition_pack::{AssetResolver, RecognitionPack, RecognitionPackResult};
    use actingcommand_selection_policy::SelectionFactSnapshot;
    use serde_json::{Value, json};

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

    // The scan over the card list whose advance writes `pause_ms` as `pause`.
    fn card_scan(pause: Value) -> ScanDeclaration {
        ScanDeclaration::for_test(super::declaration(|value| {
            value["advance"]["pause_ms"] = pause;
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
    // mark after the second and any later one.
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

    // A drag's action and its sampling evidence.
    type Drawn = (InputAction, Option<InputSamplingEvidence>);

    // Each effect intent's action and sampling evidence, in order.
    fn intents(runtime: &Recording) -> Vec<Drawn> {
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

    // One online run of the scan whose advance writes `pause_ms` as `pause`, drawn with `SEED`:
    // the list absorbs the first forward drag and shows its end mark after the second, so the scan
    // sends two forward drags and then finds the first card's position unread
    // (`selection_scan_position_unread`, as SEL-L3's kernel path fails). Its effect intents (each
    // action with its evidence) and its inputs, in order.
    fn run(task: &PreparedContainedTask, pause: Value) -> (Vec<Drawn>, Vec<InputAction>) {
        let mut runtime = Recording {
            traces: Vec::new(),
            inputs: Vec::new(),
        };
        let error = run_scan_drawn(
            task,
            &mut runtime,
            ("pick", &card_scan(pause)),
            (&no_facts(), 1_000),
            PointDraw::uniform(Some(SEED)),
        )
        .expect_err("no card is readable");
        let error = match error {
            ContainedTaskRunError::Task(error) => error,
            other => panic!("expected a task failure, got {other:?}"),
        };
        assert_eq!(error.code().as_str(), "selection_scan_position_unread");
        (intents(&runtime), runtime.inputs)
    }

    // The two forward drags of `run` whose advance pauses `pause`, drawn as the runtime's source
    // draws a held drag: its points with its own seed (the step's seed mixed with its index), the
    // first in the declared boxes, the second, made right after the viewport that did not move, in
    // the part of the press box away from the first's press (REDRAG-FAR); and the pause its own seed
    // draws. For a whole number this is the drag drawn with the number as written, the very call
    // the source made before this revision.
    fn expected(pause: ScanPause) -> Vec<Drawn> {
        let drag = |from: ClickRect, index: u32| {
            let seed = drag_seed(SEED, index);
            sampled_drag_with_pause_and_brake(
                (from, ADVANCE_TO, ADVANCE_MS),
                pause.drawn(Some(seed)),
                None,
                PointDraw::uniform(Some(seed)),
            )
            .expect("a drag drawn in its boxes")
        };
        let first = drag(ADVANCE_FROM, 0);
        let press = match &first.0 {
            InputAction::SingleTouchDragWithPauseAndBrakeV1 { x1, y1, .. } => (*x1, *y1),
            other => panic!("the drag with a pause, got {other:?}"),
        };
        let second = drag(far_part(ADVANCE_FROM, press), 1);
        vec![first, second]
    }

    // T4: with the range 1200 to 1800 each of the two drags holds the pause its own seed draws,
    // within the range; the action its effect intent records, with its evidence, and the input
    // sent after it carry that number, its points drawn as the drag's points are drawn whatever it
    // pauses, no brake.
    #[test]
    fn hold_range_t4_each_drag_sends_and_records_the_pause_its_own_seed_draws() {
        let task = scan_task();
        let range = ScanPause {
            min_ms: 1_200,
            max_ms: 1_800,
        };
        let (intents, inputs) = run(&task, json!({"min_ms": 1_200, "max_ms": 1_800}));
        assert_eq!(intents, expected(range));
        assert_eq!(
            inputs,
            intents
                .iter()
                .map(|(action, _)| action.clone())
                .collect::<Vec<_>>(),
            "each input is the action its effect intent recorded"
        );
        for (index, (action, _)) in (0_u32..).zip(&intents) {
            match action {
                InputAction::SingleTouchDragWithPauseAndBrakeV1 {
                    x2,
                    y2,
                    drag_duration_ms,
                    pause_ms,
                    x3,
                    y3,
                    brake_duration_ms,
                    ..
                } => {
                    assert_eq!(*pause_ms, range.drawn(Some(drag_seed(SEED, index))));
                    assert!(
                        (1_200..=1_800).contains(pause_ms),
                        "drag {index}: {pause_ms}"
                    );
                    assert_eq!((*drag_duration_ms, *brake_duration_ms), (ADVANCE_MS, 0));
                    assert_eq!((*x3, *y3), (*x2, *y2), "drag {index}: no brake");
                }
                other => panic!("drag {index}: the drag with a pause, got {other:?}"),
            }
        }
    }

    // T5: a pause written as the whole number 170 is drawn, recorded and sent byte for byte as the
    // source drew it before this revision (each drag pausing 170, its points and evidence drawn
    // from its own seed), and the range of the one value 170 is that very run.
    #[test]
    fn hold_range_t5_a_whole_number_is_sent_as_before_and_a_range_of_one_value_is_it() {
        let task = scan_task();
        let whole = run(&task, json!(170));
        let (intents, inputs) = &whole;
        assert_eq!(*intents, expected(ScanPause::fixed(170)));
        assert_eq!(
            *inputs,
            intents
                .iter()
                .map(|(action, _)| action.clone())
                .collect::<Vec<_>>()
        );
        for (action, _) in intents {
            assert!(
                matches!(
                    action,
                    InputAction::SingleTouchDragWithPauseAndBrakeV1 { pause_ms: 170, .. }
                ),
                "{action:?}"
            );
        }
        assert_eq!(run(&task, json!({"min_ms": 170, "max_ms": 170})), whole);
    }
}
