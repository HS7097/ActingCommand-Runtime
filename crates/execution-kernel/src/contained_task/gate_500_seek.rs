// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #500 SEEK (0.12.110; `package` revision 37; contracts/selection-graph.md, "A scan that
// seeks its page"): a select step's scan paged by page-order evidence may write `seek {variable,
// members}` in its `page_order`. It then pins, from the step's facts, the key the package's
// variable ranks first and the one page whose members show it; it places its first frame on any
// one page by its page checks, taps `rect` toward a later page and `back_rect` toward an earlier
// one, each frame judged by its page checks alone (the next page that way, or the same page for an
// absorbed tap), and reads the sought page alone, as its one coverage viewport. The codes are the
// scan's own: a second absorbed tap in a row `selection_scan_start_unconfirmed`, a frame on no
// page, two pages or another page `selection_scan_alignment_rejected`, a tap past
// `max_reposition_viewports` `selection_scan_bounds_exceeded` (all at `select_scan_start`), the
// wanted stage missing from its page `selection_not_selected`, an unread stage there
// `selection_result_blocked`, a run without the variable's value
// `contained_task_variable_value_missing`.
//
// Every expected value comes from that contract and the fixtures below, never from the code. The
// list holds three pages of two made-up stages each (`STAGES`). The first tests run the session
// over a stand-in that shows one page per frame and moves to its next scripted page on each tap;
// the stand-in's cards lie 120 px apart from y 60 in a 400 x 600 frame (the grid of the SEL-L3
// gate). The later tests admit synthetic `neutral` packages by the kernel's whole admission and
// run them over
// real 64 x 60 frames: pixel 0 names the page (list or detail), pixel 3 is the list's guard, pixel
// 4 + k marks page k, and each page shows its two stages' cards (a noise marker, the anchor, and a
// patch whose colour names the stage, which a scripted OCR provider reads) at y 10 and 22.

use super::scan::{
    ScanDeclaration, ScanDrag, ScanDragMotion, ScanDryRun, ScanEnd, ScanInput, ScanReadInstance,
    ScanReading, ScanSelectEnd, ScanSelection, ScanSession, ScanSource, replay_scan,
};
use super::tests::scripted::{ScriptedFrame, ScriptedRuntime};
use super::*;
use actingcommand_contract::{
    CandidateFeature, CandidateFeatureMap, CandidateIdentitySource, CandidateRect, FactRecord,
    FrameId, IdentifierIssuer, InputFrameReference, InstanceFactContext, InstanceFactSnapshot,
    MAX_FACT_TTL_MS, ScanCandidateProjection, ScanCoverageState, ScanStartEvidence,
    ScanViewportMotion, TaskSelectionConfirmation, TaskSelectionProjection, TaskSelectionRecord,
};
use actingcommand_device::CaptureBackendName;
use actingcommand_recognition::color_digest::{ColorDigest, ColorDigestGrid};
use actingcommand_recognition_pack::{
    CandidateLayout, NnProviderRequest, NnProviderResult, OcrProviderRequest, OcrProviderResult,
    VisionProviderError, VisionProviderErrorCode,
};
use actingcommand_selection_policy::{
    ScalarValue, SelectionFactEntry, SelectionFactSnapshot, SelectionOutcome, SelectionPolicy,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};
use std::io::{Cursor, Write};
use std::time::Duration;
use zip::{ZipWriter, write::FileOptions};

const START_UNCONFIRMED: &str = ExecutionKernelCode::SelectionScanStartUnconfirmed.as_str();
const ALIGNMENT_REJECTED: &str = ExecutionKernelCode::SelectionScanAlignmentRejected.as_str();
const BOUNDS_EXCEEDED: &str = ExecutionKernelCode::SelectionScanBoundsExceeded.as_str();
const NOT_SELECTED: &str = ExecutionKernelCode::SelectionNotSelected.as_str();
const RESULT_BLOCKED: &str = ExecutionKernelCode::SelectionResultBlocked.as_str();
const SELECT_INVALID: &str = ExecutionKernelCode::ContainedTaskSelectInvalid.as_str();
const VALUE_MISSING: &str = ExecutionKernelCode::ContainedTaskVariableValueMissing.as_str();

const PACKAGE_ID: &str = "neutral.linear.seek";
const NOW: u64 = 1_000_000;
// The variable the scan seeks its page by, and the key a run reads it under.
const STAGE: &str = "stage";
const STAGE_KEY: &str = "session.dispatch.parameter.stage";
// The stages each of the list's three pages shows, page 0 first: the scan's `members`.
const STAGES: [[&str; 2]; 3] = [
    ["stage_0a", "stage_0b"],
    ["stage_1a", "stage_1b"],
    ["stage_2a", "stage_2b"],
];

fn stage_ids() -> Vec<&'static str> {
    STAGES.iter().flatten().copied().collect()
}

fn stage_index(stage: &str) -> usize {
    stage_ids()
        .iter()
        .position(|id| *id == stage)
        .unwrap_or_else(|| panic!("{stage} is no stage"))
}

// The policy of every select here: a stage is a member when the variable's list holds it (the
// recorder's document for a variable, `keyed_fact` rank at least 1), the first of the list first.
fn policy_json() -> Value {
    let rank = json!({"source": "keyed_fact", "fact_key": STAGE_KEY, "key_field": "member",
                      "value_column": "rank", "absent": {"type": "integer", "value": 0}});
    json!({
        "schema_version": "actingcommand.selection-policy.v1",
        "policy_id": "stages-wanted",
        "applies_to": {
            "candidate_layout_id": "layout/stages",
            "outcome_keys": {"selected": "stage_selected", "empty": "stage_empty",
                             "insufficient": "stage_insufficient",
                             "ambiguous": "stage_ambiguous", "unknown": "stage_unknown"}
        },
        "fields": [{"name": "member",
                    "value_type": {"type": "enum_string", "allowed": stage_ids()}}],
        "facts": [{"fact_key": STAGE_KEY, "max_age_ms": MAX_FACT_TTL_MS,
                   "minimum_confidence_milli": 1000,
                   "value_type": {"type": "record_list", "key_column": "key",
                                  "columns": {"rank": {"type": "integer"}}}}],
        "gates": [{"gate_id": "wanted.stage",
                   "predicate": {"kind": "integer_at_least", "value": rank, "threshold": 1},
                   "on_unknown": {"kind": "abort_evaluation"}}],
        "scoring": [{"term_id": "rank.stage", "value": rank, "transform": {"kind": "identity"},
                     "weight_milli": -1000, "on_unknown": {"kind": "abort_evaluation"}}],
        "selection": {"mode": "none_allowed", "required_count": 1},
        "tie_break": [{"kind": "candidate_id", "direction": "lowest_first"}]
    })
}

// ---------------------------------------------------------------------------------------------
// The session over a stand-in.
// ---------------------------------------------------------------------------------------------

const FRAME: (u32, u32) = (400, 600);
const NEXT: ClickRect = ClickRect {
    x: 300,
    y: 560,
    width: 80,
    height: 30,
};
const PREVIOUS: ClickRect = ClickRect {
    x: 20,
    y: 560,
    width: 80,
    height: 30,
};
const FORWARD: ScanDragMotion = ScanDragMotion::Seek {
    toward_start: false,
};
const BACK: ScanDragMotion = ScanDragMotion::Seek { toward_start: true };

fn digest(color: [u8; 3]) -> ColorDigest {
    ColorDigest::from_hex(
        ColorDigestGrid::new(1, 1).expect("grid"),
        &format!("{:02x}{:02x}{:02x}", color[0], color[1], color[2]),
    )
    .expect("digest")
}

fn identity(stage: &str) -> CandidateFeatureMap {
    BTreeMap::from([(
        "member".to_owned(),
        CandidateFeature::Identity {
            value: stage.to_owned(),
            variant: None,
            source: CandidateIdentitySource::OcrAlias,
            distance: 0,
            confidence: Some(1000),
        },
    )])
}

// The cards of a frame of the stand-in, in its slots from y 60, 120 px apart: each a stage, or
// `None` for a card whose name reads nothing.
fn cards(shown: &[Option<&str>]) -> Vec<ScanReadInstance> {
    shown
        .iter()
        .enumerate()
        .map(|(slot, stage)| {
            // A digest cell's bytes are 5-bit levels (at most 0x1f).
            let level = stage.map_or(31, |stage| {
                u8::try_from(1 + 5 * stage_index(stage)).expect("level")
            });
            ScanReadInstance {
                rect: CandidateRect {
                    x: 20,
                    y: 60 + 120 * i32::try_from(slot).expect("slot"),
                    width: 100,
                    height: 80,
                },
                signature: Some(digest([level, 5, 9])),
                actionable: true,
                features: stage.map(identity).unwrap_or_default(),
                passed_over: false,
                name_read: None,
            }
        })
        .collect()
}

// One frame of the stand-in: its cards, the page checks that pass on it, and its start and end
// checks.
#[derive(Debug, Clone)]
struct View {
    instances: Vec<ScanReadInstance>,
    pages: Vec<u32>,
    start: bool,
    end: bool,
}

// Page `page` showing `shown`: its one page check, the start check on page 0, the end check on the
// last.
fn showing(page: usize, shown: &[Option<&str>]) -> View {
    View {
        instances: cards(shown),
        pages: vec![u32::try_from(page).expect("page")],
        start: page == 0,
        end: page + 1 == STAGES.len(),
    }
}

// Page `page` as the scan declares it: its two stages.
fn page(page: usize) -> View {
    let [first, second] = STAGES[page];
    showing(page, &[Some(first), Some(second)])
}

// Page 0's cards, with the page checks `pages` passing.
fn checks(pages: &[u32]) -> View {
    View {
        pages: pages.to_vec(),
        ..page(0)
    }
}

// The identity of the n-th capture's frame.
fn frame_id(capture: u32) -> FrameId {
    serde_json::from_value(json!(format!("frame_{capture:032x}"))).expect("frame id")
}

// The stand-in: it shows `current`, and after each tap the next view of `moved`, keeping the last
// one once they run out (a tap it absorbs). It keeps every move it was asked for.
struct Device {
    current: View,
    moved: VecDeque<View>,
    clock: Duration,
    captures: u32,
    drags: Vec<ScanDrag>,
}

fn device(first: View, moved: Vec<View>) -> Device {
    Device {
        current: first,
        moved: moved.into(),
        clock: Duration::ZERO,
        captures: 0,
        drags: Vec::new(),
    }
}

impl Device {
    fn anchors(&self) -> Vec<CandidateRect> {
        self.current
            .instances
            .iter()
            .map(|instance| instance.rect)
            .collect()
    }
}

impl ScanSource for Device {
    type Error = String;

    fn elapsed(&mut self) -> Duration {
        self.clock
    }

    fn dispatched(&mut self) -> Result<Vec<CandidateRect>, ContainedTaskRunError<String>> {
        Ok(self.anchors())
    }

    fn capture(
        &mut self,
        interval: Duration,
    ) -> Result<Vec<CandidateRect>, ContainedTaskRunError<String>> {
        self.clock += interval;
        self.captures += 1;
        Ok(self.anchors())
    }

    fn viewport(&mut self) -> Result<ScanReading, ContainedTaskRunError<String>> {
        Ok(ScanReading {
            instances: self.current.instances.clone(),
            start_check: self.current.start,
            end_check: self.current.end,
            frame_id: Some(frame_id(self.captures)),
        })
    }

    fn drag(&mut self, drag: ScanDrag) -> Result<(), ContainedTaskRunError<String>> {
        self.drags.push(drag);
        if let Some(next) = self.moved.pop_front() {
            self.current = next;
        }
        Ok(())
    }

    fn page_checks(
        &mut self,
        checks: &[String],
    ) -> Result<Vec<u32>, ContainedTaskRunError<String>> {
        assert_eq!(checks, ["check/page_0", "check/page_1", "check/page_2"]);
        Ok(self.current.pages.clone())
    }
}

fn stand_in_layout() -> CandidateLayout {
    let entries = stage_ids()
        .into_iter()
        .map(|id| json!({"id": id, "aliases": [id]}))
        .collect::<Vec<_>>();
    serde_json::from_value(json!({
        "id": "layout/stages", "page_id": "neutral/list", "kind": "repeated_anchor",
        "anchor": "ui/card", "max_instances": 64, "order": "top_to_bottom",
        "instance_rect": {"x": 0, "y": 0, "width": 100, "height": 80},
        "click": {"x": 10, "y": 10, "width": 80, "height": 40},
        "readable_band": {"x": 0, "y": 60, "width": 400, "height": 480},
        "unknown_identity": "reject",
        "features": [{"name": "member", "value": "identity", "target": "card/name",
                      "offset": {"x": 0, "y": 50},
                      "identity": {
                          "entries": entries,
                          "recognition": {"kind": "ocr_aliases", "max_distance": 1,
                                          "minimum_margin": 1,
                                          "minimum_confidence_milli": 800}}}]
    }))
    .expect("layout")
}

fn rect_json(rect: ClickRect) -> Value {
    json!({"x": rect.x, "y": rect.y, "width": rect.width, "height": rect.height})
}

// The stand-in's scan: pages of 500 px placed by page-order evidence, the page flip a tap on `NEXT`
// (its reverse on `PREVIOUS`), seeking its page by `stage` over `STAGES`; `patch` changes it.
fn stand_in_scan(patch: impl FnOnce(&mut Value)) -> ScanDeclaration {
    let mut declared = json!({
        "identity_feature": "member",
        "axis": "vertical",
        "advance": {"kind": "rect", "rect": rect_json(NEXT), "back_rect": rect_json(PREVIOUS),
                    "page_order": {"checks": ["check/page_0", "check/page_1", "check/page_2"],
                                   "page_step_px": 500,
                                   "seek": {"variable": STAGE, "members": STAGES}}},
        "reposition": {"kind": "rect", "rect": rect_json(NEXT), "back_rect": rect_json(PREVIOUS),
                       "max_content_step_px": 480},
        "settle": {"interval_ms": 200, "timeout_ms": 1000},
        "track": {"area": {"x": 0, "y": 40, "width": 400, "height": 520},
                  "edge_margin_px": 12,
                  "signature": {"rect": {"x": 0, "y": 0, "width": 20, "height": 20},
                                "columns": 1, "rows": 1},
                  "signature_max_distance_milli": 500,
                  "position_tolerance_px": 4,
                  "min_overlap_instances": 2,
                  "spacing": {"max_axis_gap_px": 400, "columns": 1, "max_trailing_gap_px": 400,
                              "max_cross_lead_px": 40, "max_cross_gap_px": 140}},
        "start": {"check": "check/list_start", "rewind": true},
        "end": {"check": "check/list_end"},
        "bounds": {"max_viewports": 8, "max_reposition_viewports": 4, "max_ms": 240000}
    });
    patch(&mut declared);
    ScanDeclaration::for_test(declared)
}

// The step's facts: the variable's list holding `wanted` alone, ranked first.
fn wanted(stage: &str) -> SelectionFactSnapshot {
    let row = BTreeMap::from([
        ("key".to_owned(), ScalarValue::String(stage.to_owned())),
        ("rank".to_owned(), ScalarValue::Integer(1)),
    ]);
    SelectionFactSnapshot {
        snapshot_id: "snapshot:seek".into(),
        snapshot_at_unix_ms: NOW,
        facts: BTreeMap::from([(
            STAGE_KEY.to_owned(),
            SelectionFactEntry::RecordList {
                rows: vec![row],
                published_at_unix_ms: NOW,
                expires_at_unix_ms: None,
                confidence_milli: 1000,
            },
        )]),
    }
}

fn stand_in_policy() -> SelectionPolicy {
    let policy: SelectionPolicy = serde_json::from_value(policy_json()).expect("policy");
    policy.validate().expect("valid policy");
    policy
}

// A select step's session over the stand-in seeking `stage`, to its coverage checks.
struct Seeked {
    result: Result<ScanEnd, ContainedTaskRunError<String>>,
    summary: ScanDryRun,
    device: Device,
}

fn seek_on(scan: &ScanDeclaration, stage: &str, mut device: Device) -> Seeked {
    let layout = stand_in_layout();
    let policy = stand_in_policy();
    let facts = wanted(stage);
    let mut session = ScanSession::new(
        scan,
        &layout,
        &policy,
        &facts,
        NOW,
        FRAME,
        Duration::from_secs(1_800),
    )
    .expect("session");
    session.pin_seek(PACKAGE_ID).expect("the sought page");
    let result = session.run(&mut device);
    let summary = session.summary(result.as_ref().ok());
    Seeked {
        result,
        summary,
        device,
    }
}

// The same session, to its decision and what follows it.
fn select_on(scan: &ScanDeclaration, stage: &str, mut device: Device) -> ScanSelection<String> {
    let layout = stand_in_layout();
    let policy = stand_in_policy();
    let facts = wanted(stage);
    let mut session = ScanSession::new(
        scan,
        &layout,
        &policy,
        &facts,
        NOW,
        FRAME,
        Duration::from_secs(1_800),
    )
    .expect("session");
    session.pin_seek(PACKAGE_ID).expect("the sought page");
    session
        .select(&mut device, false)
        .unwrap_or_else(|error| panic!("expected a decision, got {error:?}"))
}

fn motions(device: &Device) -> Vec<ScanDragMotion> {
    device.drags.iter().map(|drag| drag.motion).collect()
}

fn inputs(device: &Device) -> Vec<ScanInput> {
    device.drags.iter().map(|drag| drag.input).collect()
}

fn offsets(summary: &ScanDryRun) -> Vec<i64> {
    summary
        .viewports
        .iter()
        .map(|viewport| viewport.content_offset_px)
        .collect()
}

fn failure<'a>(
    case: &str,
    result: &'a Result<ScanEnd, ContainedTaskRunError<String>>,
) -> &'a ContainedTaskError {
    match result {
        Err(ContainedTaskRunError::Task(error)) => error,
        other => panic!("{case}: expected a task failure, got {other:?}"),
    }
}

fn value(error: &ContainedTaskError, key: &str) -> Value {
    error.outcome().value(key).cloned().unwrap_or(Value::Null)
}

// The scan read the sought page alone, its one coverage viewport, the start at offset 0, after
// `taps` taps (each a rewind viewport), and `stage` is its one member.
fn assert_sought(case: &str, seeked: &Seeked, stage: &str, taps: u32) {
    assert!(
        matches!(seeked.result, Ok(ScanEnd::EarlyStopped)),
        "{case}: expected the sought page read, got {:?}",
        seeked.result
    );
    let summary = &seeked.summary;
    assert_eq!(summary.coverage, ScanCoverageState::EarlyStopped, "{case}");
    assert_eq!(offsets(summary), [0], "{case}");
    assert_eq!(
        summary.viewports[0].motion,
        ScanViewportMotion::Start,
        "{case}"
    );
    let start = if taps == 0 {
        ScanStartEvidence::StartCheck
    } else {
        ScanStartEvidence::RewindCheck
    };
    assert_eq!(summary.start, Some(start), "{case}");
    assert_eq!(summary.rewind_viewports, taps, "{case}");
    assert_eq!(
        summary
            .members
            .iter()
            .map(|member| member.identity.as_str())
            .collect::<Vec<_>>(),
        [stage],
        "{case}"
    );
    assert_eq!(
        seeked.device.drags.len(),
        usize::try_from(taps).expect("taps")
    );
}

// Test 1: a first screen that is already the sought page: no tap, the page read with the start
// evidence `start_check`. Without `seek`, the same scan on the same first screen rewinds to page 0
// and reads every page to the end check, as before: one rewind on `PREVIOUS`, two advances on
// `NEXT`, viewports at 0, 500 and 1000, coverage complete.
#[test]
fn seek_a_first_screen_on_the_sought_page_taps_nothing() {
    let seeked = seek_on(&stand_in_scan(|_| {}), "stage_1b", device(page(1), vec![]));
    assert_sought("on the sought page", &seeked, "stage_1b", 0);

    let without = stand_in_scan(|declared| {
        declared["advance"]["page_order"]
            .as_object_mut()
            .expect("page_order")
            .remove("seek");
    });
    let before = seek_on(
        &without,
        "stage_1b",
        device(page(1), vec![page(0), page(1), page(2)]),
    );
    assert!(
        matches!(before.result, Ok(ScanEnd::Covered)),
        "{:?}",
        before.result
    );
    assert_eq!(before.summary.coverage, ScanCoverageState::Complete);
    assert_eq!(before.summary.start, Some(ScanStartEvidence::RewindCheck));
    assert_eq!(offsets(&before.summary), [0, 500, 1000]);
    assert_eq!(
        motions(&before.device),
        [
            ScanDragMotion::Rewind,
            ScanDragMotion::Advance,
            ScanDragMotion::Advance
        ]
    );
    assert_eq!(
        inputs(&before.device),
        [
            ScanInput::Tap { rect: PREVIOUS },
            ScanInput::Tap { rect: NEXT },
            ScanInput::Tap { rect: NEXT }
        ]
    );
}

// Test 2: the sought page after the first screen and before it, the last page and page 0: from
// page 0 to page 2 by two taps on `rect`, from page 2 to page 0 by two taps on `back_rect`, from
// page 2 to page 1 by one; each time the sought page alone is read, with `rewind_check`.
#[test]
fn seek_taps_straight_toward_the_sought_page_either_way() {
    let after = seek_on(
        &stand_in_scan(|_| {}),
        "stage_2a",
        device(page(0), vec![page(1), page(2)]),
    );
    assert_sought("the last page, after", &after, "stage_2a", 2);
    assert_eq!(motions(&after.device), [FORWARD, FORWARD]);
    assert_eq!(inputs(&after.device), [ScanInput::Tap { rect: NEXT }; 2]);

    let before = seek_on(
        &stand_in_scan(|_| {}),
        "stage_0b",
        device(page(2), vec![page(1), page(0)]),
    );
    assert_sought("page 0, before", &before, "stage_0b", 2);
    assert_eq!(motions(&before.device), [BACK, BACK]);
    assert_eq!(
        inputs(&before.device),
        [ScanInput::Tap { rect: PREVIOUS }; 2]
    );

    let one = seek_on(
        &stand_in_scan(|_| {}),
        "stage_1a",
        device(page(2), vec![page(1)]),
    );
    assert_sought("one page before", &one, "stage_1a", 1);
    assert_eq!(motions(&one.device), [BACK]);
}

// Test 3: a tap the list absorbs (the same page again) is tapped again and counts as a tap; a
// second absorbed tap in a row fails `selection_scan_start_unconfirmed` at `select_scan_start`.
#[test]
fn seek_an_absorbed_tap_is_tapped_again_and_a_second_in_a_row_fails() {
    let once = seek_on(
        &stand_in_scan(|_| {}),
        "stage_1a",
        device(page(0), vec![page(0), page(1)]),
    );
    assert_sought("absorbed once", &once, "stage_1a", 2);
    assert_eq!(motions(&once.device), [FORWARD, FORWARD]);

    let twice = seek_on(
        &stand_in_scan(|_| {}),
        "stage_1a",
        device(page(0), vec![page(0), page(0)]),
    );
    let error = failure("absorbed twice", &twice.result);
    assert_eq!(error.code().as_str(), START_UNCONFIRMED, "{error}");
    assert_eq!(value(error, "stage"), "select_scan_start");
    assert_eq!(value(error, "viewport_index"), 0);
    assert_eq!(motions(&twice.device), [FORWARD, FORWARD]);
}

// Test 4: a tap that goes two pages at once fails: after page 0 the frame shows page 0 or page 1,
// never page 2 (`unexpected_displacement`, one page check passed of the one required).
#[test]
fn seek_a_tap_over_two_pages_fails_unexpected_displacement() {
    let skipped = seek_on(
        &stand_in_scan(|_| {}),
        "stage_2a",
        device(page(0), vec![page(2)]),
    );
    let error = failure("two pages at once", &skipped.result);
    assert_eq!(error.code().as_str(), ALIGNMENT_REJECTED, "{error}");
    assert_eq!(value(error, "stage"), "select_scan_start");
    assert_eq!(value(error, "viewport_index"), 0);
    assert_eq!(
        value(error, "scan_alignment_failure"),
        "unexpected_displacement"
    );
    assert_eq!(value(error, "count"), 1);
    assert_eq!(value(error, "limit_count"), 1);
    assert_eq!(motions(&skipped.device), [FORWARD]);
}

// Test 5: a first screen that passes no page check, or two, shows no one page: the scan fails
// before any tap (`no_consistent_shift`, `ambiguous_shift`).
#[test]
fn seek_a_first_screen_without_a_page_check_or_with_two_fails() {
    for (case, pages, word, count) in [
        ("no page check", &[][..], "no_consistent_shift", 0),
        ("two page checks", &[0, 1][..], "ambiguous_shift", 2),
    ] {
        let seeked = seek_on(
            &stand_in_scan(|_| {}),
            "stage_1a",
            device(checks(pages), vec![]),
        );
        let error = failure(case, &seeked.result);
        assert_eq!(error.code().as_str(), ALIGNMENT_REJECTED, "{case}: {error}");
        assert_eq!(value(error, "stage"), "select_scan_start", "{case}");
        assert_eq!(value(error, "viewport_index"), 0, "{case}");
        assert_eq!(value(error, "scan_alignment_failure"), word, "{case}");
        assert_eq!(value(error, "count"), count, "{case}");
        assert_eq!(value(error, "limit_count"), 1, "{case}");
        assert!(seeked.device.drags.is_empty(), "{case}");
    }
}

// Test 6: every tap counts against `max_reposition_viewports`: two taps to page 2 with a bound of
// 2 reach it; with a bound of 1 the second tap is not made, `selection_scan_bounds_exceeded`
// (`reposition_viewports`, the bound 1).
#[test]
fn seek_taps_count_against_max_reposition_viewports() {
    let bounded = |bound: u32| {
        stand_in_scan(|declared| {
            declared["bounds"]["max_reposition_viewports"] = json!(bound);
        })
    };
    let at = seek_on(
        &bounded(2),
        "stage_2a",
        device(page(0), vec![page(1), page(2)]),
    );
    assert_sought("at the bound", &at, "stage_2a", 2);

    let over = seek_on(
        &bounded(1),
        "stage_2a",
        device(page(0), vec![page(1), page(2)]),
    );
    let error = failure("over the bound", &over.result);
    assert_eq!(error.code().as_str(), BOUNDS_EXCEEDED, "{error}");
    assert_eq!(value(error, "stage"), "select_scan_start");
    assert_eq!(value(error, "scan_bound"), "reposition_viewports");
    assert_eq!(value(error, "limit_count"), 1);
    assert_eq!(motions(&over.device), [FORWARD]);
}

// Test 7: on the sought page the wanted stage is missing: the decision is `empty` with nothing
// unknown and the step, which declares no `on_empty`, fails `selection_not_selected`. With a card
// there whose name reads nothing, the empty decision is blocked: `selection_result_blocked`,
// `unknown_instances`, one.
#[test]
fn seek_the_wanted_stage_missing_from_its_page_is_not_selected() {
    let missing = select_on(
        &stand_in_scan(|_| {}),
        "stage_2a",
        device(page(0), vec![page(1), showing(2, &[Some("stage_2b")])]),
    );
    assert_eq!(missing.coverage, ScanCoverageState::EarlyStopped);
    assert_eq!(missing.decision.outcome, SelectionOutcome::Empty);
    match &missing.end {
        ScanSelectEnd::Failed(ContainedTaskRunError::Task(error)) => {
            assert_eq!(error.code().as_str(), NOT_SELECTED, "{error}");
        }
        other => panic!("expected selection_not_selected, got {:?}", end_word(other)),
    }

    let unread = select_on(
        &stand_in_scan(|_| {}),
        "stage_2a",
        device(
            page(0),
            vec![page(1), showing(2, &[Some("stage_2b"), None])],
        ),
    );
    assert_eq!(unread.decision.outcome, SelectionOutcome::Empty);
    assert_eq!(unread.unknown_check.unknown_instances, 1);
    match &unread.end {
        ScanSelectEnd::Failed(ContainedTaskRunError::Task(error)) => {
            assert_eq!(error.code().as_str(), RESULT_BLOCKED, "{error}");
            assert_eq!(value(error, "selection_blocking"), "unknown_instances");
            assert_eq!(value(error, "count"), 1);
        }
        other => panic!(
            "expected selection_result_blocked, got {:?}",
            end_word(other)
        ),
    }
}

// How a select's attempt ended, for a failure message.
fn end_word(end: &ScanSelectEnd<String>) -> String {
    match end {
        ScanSelectEnd::Confirmed { identity, .. } => format!("confirmed {identity}"),
        ScanSelectEnd::Empty => "empty".to_owned(),
        ScanSelectEnd::Failed(error) => format!("failed {error:?}"),
    }
}

// ---------------------------------------------------------------------------------------------
// The packages: admission, a step plan's run and the offline entries.
// ---------------------------------------------------------------------------------------------

const WIDTH: u32 = 64;
const HEIGHT: u32 = 60;
const INSTANCE: &str = "neutral.instance";
const DETAIL_PAGE: &str = "neutral/detail";
// The names the provider reads, one per stage in `STAGES` order.
const NAMES: [&str; 6] = ["alpha", "bravo", "charlie", "delta", "echo", "foxtrot"];
const LIST: [u8; 3] = [255, 0, 0];
const DETAIL: [u8; 3] = [0, 0, 160];
const GREEN: [u8; 3] = [0, 255, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const YELLOW: [u8; 3] = [255, 255, 0];
const BACKGROUND: [u8; 3] = [30, 31, 32];
// The device's page flip, `[x, y, width, height]`: the advance's `rect` and `back_rect`.
const TAP_NEXT: [i32; 4] = [44, 50, 10, 6];
const TAP_PREVIOUS: [i32; 4] = [4, 50, 10, 6];
// The click box of the card in a page's first slot (the layout's `click` at its anchor, 4, 10).
const FIRST_SLOT_CLICK: [i32; 4] = [6, 11, 4, 4];

// What the device shows: a page of the list, or the detail page.
#[derive(Debug, Clone, Copy)]
enum Screen {
    Page(usize),
    Detail,
}

// Deterministic pixel noise, the SEL-L6b gate's: a shifted copy of it correlates with it near
// zero.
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

// The red level of a stage's patch; the green and blue follow from it.
fn level(stage: usize) -> u8 {
    u8::try_from(30 + 36 * stage).expect("level")
}

fn pixel(screen: Screen, x: u32, y: u32) -> [u8; 3] {
    let Screen::Page(page) = screen else {
        return if (x, y) == (0, 0) { DETAIL } else { BACKGROUND };
    };
    if y == 0 {
        let mark = usize::try_from(x).expect("x");
        return match mark {
            0 => LIST,
            3 => GREEN,
            _ if mark == 4 + page => YELLOW,
            _ => BACKGROUND,
        };
    }
    for (slot, stage) in (0_u32..).zip(STAGES[page]) {
        let top = 10 + 12 * slot;
        if (top..top + 6).contains(&y) && (4..12).contains(&x) {
            return noise(x - 4, y - top);
        }
        if (top..top + 4).contains(&y) && (12..16).contains(&x) {
            let red = level(stage_index(stage));
            return [red, 220 - red / 2, 90];
        }
    }
    BACKGROUND
}

fn pixels(screen: Screen) -> Vec<[u8; 3]> {
    (0..HEIGHT)
        .flat_map(|y| (0..WIDTH).map(move |x| pixel(screen, x, y)))
        .collect()
}

fn scripted(screen: Screen) -> ScriptedFrame {
    ScriptedFrame::rgb(WIDTH, HEIGHT, &pixels(screen))
}

fn saved(screen: Screen) -> Frame {
    Frame::from_pixels(
        WIDTH,
        HEIGHT,
        pixels(screen).concat(),
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("saved frame")
}

// The saved frames of a run over `screens`, as the offline entries take them: the dispatched frame,
// then every capture of the scan, each frame settling on two equal captures (s0, s0, s1, s1, …).
fn settled(screens: &[Screen]) -> Vec<Frame> {
    screens
        .iter()
        .flat_map(|screen| [saved(*screen), saved(*screen)])
        .collect()
}

// The anchor template: the noise marker, 8 x 6 px.
fn marker_png() -> Vec<u8> {
    let pixels = (0..6)
        .flat_map(|y| (0..8).flat_map(move |x| noise(x, y)))
        .collect::<Vec<u8>>();
    Frame::from_pixels(
        8,
        6,
        pixels,
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("marker frame")
    .png_for_artifact()
    .expect("marker PNG")
}

// Reads a stage's name from the colour of its card's patch: the name region starts at the card's
// anchor, and the patch lies 8 px to its right.
#[derive(Debug)]
struct StageNames;

impl VisionProvider for StageNames {
    fn require_ocr_model(
        &self,
        _model_ref: &str,
        _model_sha256: &str,
    ) -> Result<(), VisionProviderError> {
        Ok(())
    }

    fn require_nn_model(
        &self,
        _model_ref: &str,
        _model_sha256: &str,
    ) -> Result<(), VisionProviderError> {
        Err(VisionProviderError::new(
            VisionProviderErrorCode::Unavailable,
            "no NN model in this fixture",
        ))
    }

    fn read_text(
        &self,
        request: OcrProviderRequest<'_>,
    ) -> Result<OcrProviderResult, VisionProviderError> {
        let x = usize::try_from(request.region.x + 9).expect("x");
        let y = usize::try_from(request.region.y + 1).expect("y");
        let width = usize::try_from(request.frame.width).expect("width");
        let red = request.frame.rgb8_pixels[(y * width + x) * 3];
        let text = (0..NAMES.len())
            .find(|stage| level(*stage) == red)
            .map_or("", |stage| NAMES[stage]);
        Ok(OcrProviderResult {
            ppocr_diagnostics: Vec::new(),
            text: text.to_owned(),
            blocks: Vec::new(),
            confidence: Some(0.99),
            detection: None,
        })
    }

    fn classify(
        &self,
        _request: NnProviderRequest<'_>,
    ) -> Result<NnProviderResult, VisionProviderError> {
        Err(VisionProviderError::new(
            VisionProviderErrorCode::Unavailable,
            "no NN model in this fixture",
        ))
    }
}

// The stages' cards as a `repeated_anchor` layout on the list page, each naming its stage.
fn stage_layout() -> Value {
    let entries = stage_ids()
        .into_iter()
        .zip(NAMES)
        .map(|(id, name)| json!({"id": id, "aliases": [name]}))
        .collect::<Vec<_>>();
    json!({
        "id": "layout/stages", "page_id": "neutral/list", "kind": "repeated_anchor",
        "anchor": "ui/card", "max_instances": 16, "order": "top_to_bottom",
        "instance_rect": {"x": 0, "y": 0, "width": 16, "height": 8},
        "click": {"x": 2, "y": 1, "width": 4, "height": 4},
        "readable_band": {"x": 0, "y": 4, "width": WIDTH, "height": 56},
        "unknown_identity": "reject",
        "features": [{"name": "member", "value": "identity", "target": "card/name",
                      "offset": {"x": 0, "y": 0},
                      "identity": {
                          "entries": entries,
                          "recognition": {"kind": "ocr_aliases", "max_distance": 1,
                                          "minimum_margin": 1,
                                          "minimum_confidence_milli": 800}}}]
    })
}

fn tap_json([x, y, width, height]: [i32; 4]) -> Value {
    json!({"x": x, "y": y, "width": width, "height": height})
}

// The package's scan: three pages placed by page-order evidence, a tap at `TAP_NEXT` or
// `TAP_PREVIOUS`, seeking its page by `stage` over `STAGES`.
fn seek_scan() -> Value {
    json!({
        "identity_feature": "member",
        "axis": "vertical",
        "advance": {"kind": "rect", "rect": tap_json(TAP_NEXT),
                    "back_rect": tap_json(TAP_PREVIOUS),
                    "page_order": {"checks": ["check/page_0", "check/page_1", "check/page_2"],
                                   "page_step_px": 56,
                                   "seek": {"variable": STAGE, "members": STAGES}}},
        "reposition": {"kind": "rect", "rect": tap_json(TAP_NEXT),
                       "back_rect": tap_json(TAP_PREVIOUS), "max_content_step_px": 56},
        "settle": {"interval_ms": 1, "timeout_ms": 1000},
        "track": {"area": {"x": 0, "y": 4, "width": WIDTH, "height": 56},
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
        "bounds": {"max_viewports": 8, "max_reposition_viewports": 4, "max_ms": 120_000}
    })
}

// The task of the one step `pick`, which selects over `scan` the stage the variable names, from
// the list (the entry) to the detail page, guarded by the list's mark.
fn pick_task(scan: Value) -> Value {
    json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "coordinate_space": {"width": WIDTH, "height": HEIGHT},
        "entry_page": "list",
        "target_page": "detail",
        "max_steps": 1,
        "candidate_layouts": [stage_layout()],
        "operations": [{
            "id": "pick", "from": "list", "to": "detail",
            "expect_after": {"page_id": "detail", "timeout_ms": 5000, "interval_ms": 200},
            "guard": {"page_id": "list", "target_id": "guard/list",
                      "expected_rect": {"x": 3, "y": 0, "width": 1, "height": 1},
                      "color_probe": "guard/list"},
            "select": {"layout_id": "layout/stages", "policy": {"path": "policies/select.json"},
                       "scan": scan}
        }]
    })
}

// The variable `stage`: `ordered`, one of the six stages, its default `stage_1b`; `patch` changes
// it.
fn stage_variable(patch: impl FnOnce(&mut Value)) -> Value {
    let options = stage_ids()
        .into_iter()
        .map(|id| json!({"value": id, "title": {"en": id}}))
        .collect::<Vec<_>>();
    let mut declared = json!({"name": STAGE, "type": "ordered", "title": {"en": "Stage"},
                              "options": options, "min_count": 1, "max_count": 1,
                              "default": ["stage_1b"]});
    patch(&mut declared);
    declared
}

// The same variable, which only a rule gives: no default.
fn rule_variable() -> Value {
    stage_variable(|declared| {
        let declared = declared.as_object_mut().expect("variable");
        declared.remove("default");
        declared.insert("given_by".to_owned(), json!("rule"));
    })
}

// The control of the step plan, declaring `variable`.
fn control(variable: Value) -> Value {
    json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": PACKAGE_ID,
        "execution_mode": "linear_steps",
        "game": "neutral",
        "server": "test",
        "resolution": {"width": WIDTH, "height": HEIGHT},
        "entry_task_id": "task",
        "capture_interval_ms": 100,
        "step_timeout_ms": 32_000,
        "timeout_ms": 300_000,
        "max_steps": 1,
        "variables": [variable]
    })
}

// The page set: the list and the detail page, each told by pixel (0, 0).
fn pages() -> Value {
    let declared = ["list", "detail"].map(|name| {
        json!({"id": format!("neutral/{name}"), "required": [format!("page/{name}")],
               "optional": [], "forbidden": []})
    });
    json!({"schema_version": "0.3", "pages": declared})
}

// The recognition pack: the pages' colours, the scan's start and end checks (which no frame shows),
// the three page checks, the guard, the card anchor and name, and the stages' layout.
fn pack() -> Value {
    let colour = |id: &str, x: u32, expected: [u8; 3]| {
        json!({"type": "color", "id": id,
               "region": {"x": x, "y": 0, "width": 1, "height": 1}, "expected": expected})
    };
    json!({
        "schema_version": "0.7",
        "game": "neutral",
        "server": "test",
        "coordinate_space": {"width": WIDTH, "height": HEIGHT},
        "defaults": {"match_metric": "ccoeff_normed", "color_max_distance": 0.0},
        "targets": [
            colour("page/list", 0, LIST),
            colour("page/detail", 0, DETAIL),
            colour("check/list_start", 1, GREEN),
            colour("check/list_end", 2, BLUE),
            colour("check/page_0", 4, YELLOW),
            colour("check/page_1", 5, YELLOW),
            colour("check/page_2", 6, YELLOW),
            colour("guard/list", 3, GREEN),
            {"type": "template", "id": "ui/card", "template_path": "assets/card.png",
             "region": "full_frame", "threshold": 0.95},
            {"type": "ocr", "id": "card/name",
             "region": {"x": 0, "y": 0, "width": 12, "height": 4},
             "languages": ["en"], "timeout_ms": 2000, "match_mode": "exact",
             "expected": ["alpha"], "case_sensitive": true, "minimum_confidence": 0.8,
             "model_ref": "PP-OCRv6_medium", "model_sha256": "a".repeat(64)}
        ],
        "candidate_layouts": [stage_layout()]
    })
}

fn bytes(value: &Value) -> Vec<u8> {
    serde_json::to_vec(value).expect("JSON bytes")
}

// The step plan of `control` and `task`, with the select's policy.
fn package(control: &Value, task: &Value) -> Vec<u8> {
    let entries = [
        ("control.json", bytes(control)),
        (
            "resources/manifest.json",
            bytes(&json!({"schema_version": "0.3", "entry_task_id": "task"})),
        ),
        ("resources/operations/task/task.json", bytes(task)),
        (
            "resources/operations/task/policies/select.json",
            bytes(&policy_json()),
        ),
        ("resources/assets/card.png", marker_png()),
        (
            "resources/recognition/neutral.test.pack.json",
            bytes(&pack()),
        ),
        (
            "resources/recognition/neutral.test.pages.json",
            bytes(&pages()),
        ),
    ];
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, content) in entries {
        zip.start_file(path, options).expect("zip entry");
        zip.write_all(&content).expect("zip bytes");
    }
    zip.finish().expect("finish zip").into_inner()
}

// The package as contained task admission prepares it, or its refusal.
fn load(control: &Value, task: &Value) -> Result<PreparedContainedTask, ContainedTaskError> {
    PreparedContainedTask::load_with_vision_provider(
        INSTANCE,
        &package(control, task),
        Arc::new(StageNames),
    )
}

fn admitted(case: &str, control: &Value, task: &Value) -> PreparedContainedTask {
    load(control, task).unwrap_or_else(|error| panic!("{case}: refused: {error}"))
}

// The instance's fact snapshot: no facts.
fn snapshot() -> InstanceFactSnapshot {
    InstanceFactSnapshot {
        snapshot_id: "snapshot:seek".to_owned(),
        ledger_position: 1,
        context: InstanceFactContext {
            instance_id: INSTANCE.to_owned(),
            server_id: "test".to_owned(),
            game_id: "neutral".to_owned(),
        },
        records: Vec::new(),
    }
}

// The records of the run's fact snapshot as the host overlays `parameters` on the instance's
// records (`RunParameters::overlay`), here on none.
fn overlaid(parameters: &crate::RunParameters) -> Vec<FactRecord> {
    let mut snapshot = snapshot();
    parameters.overlay(&mut snapshot, NOW);
    snapshot.records
}

// `stage` as a dispatch's reason, `--variable` or a rule hands it: a list of one key.
fn given(stage: &str) -> Vec<(String, Value)> {
    vec![(STAGE.to_owned(), json!([stage]))]
}

// Test 8, admission: a step plan whose select scans pages by page-order evidence and seeks its page
// by `stage` is admitted. Each rule refuses its own case, `contained_task_select_invalid` with its
// detail: one group of members fewer than the page checks; a member that is no entry of the stage
// dictionary; a variable the package does not declare; an `ordered` variable that may hold two
// keys, or none; an option on no page, and one on two pages. A step that may end empty (`on_empty`,
// or the first select of a loop) is refused by the same check, read here on the admitted scan.
#[test]
fn seek_admission_takes_a_scan_that_seeks_its_page_and_refuses_each_rule() {
    let task = admitted(
        "a scan that seeks its page",
        &control(stage_variable(|_| {})),
        &pick_task(seek_scan()),
    );
    let with_members = |members: Value| {
        let mut scan = seek_scan();
        scan["advance"]["page_order"]["seek"]["members"] = members;
        pick_task(scan)
    };
    let declared = |patch: fn(&mut Value)| control(stage_variable(patch));
    let cases = [
        (
            "one group of members fewer than the page checks",
            declared(|_| {}),
            with_members(json!([STAGES[0], STAGES[1]])),
            "scan seek members=not_one_group_per_page_check",
        ),
        (
            "a member out of the dictionary",
            declared(|_| {}),
            with_members(json!([
                ["stage_0a", "stage_0b", "stage_9z"],
                STAGES[1],
                STAGES[2]
            ])),
            "scan seek member=stage_9z identity=undeclared",
        ),
        (
            "a variable the package does not declare",
            declared(|variable| variable["name"] = json!("level")),
            pick_task(seek_scan()),
            "scan seek variable=undeclared",
        ),
        (
            "two keys",
            declared(|variable| variable["max_count"] = json!(2)),
            pick_task(seek_scan()),
            "scan seek variable=not_one_ordered_key",
        ),
        (
            "no key",
            declared(|variable| variable["min_count"] = json!(0)),
            pick_task(seek_scan()),
            "scan seek variable=not_one_ordered_key",
        ),
        (
            "an option on no page",
            declared(|_| {}),
            with_members(json!([STAGES[0], STAGES[1], ["stage_2a"]])),
            "scan seek option=stage_2b pages=0",
        ),
        (
            "an option on two pages",
            declared(|_| {}),
            with_members(json!([
                STAGES[0],
                ["stage_1a", "stage_1b", "stage_0a"],
                STAGES[2]
            ])),
            "scan seek option=stage_0a pages=2",
        ),
    ];
    for (case, control, task, detail) in cases {
        let error = match load(&control, &task) {
            Ok(_) => panic!("{case}: admitted"),
            Err(error) => error,
        };
        assert_eq!(error.code().as_str(), SELECT_INVALID, "{case}: {error}");
        let expected = format!("operation=pick {detail}");
        assert_eq!(error.detail(), Some(expected.as_str()), "{case}");
    }
    let scan = ScanDeclaration::for_test(seek_scan());
    let layout = task
        .evaluator
        .candidate_layout("layout/stages")
        .expect("the layout");
    let variables = task.declared_variables();
    assert_eq!(
        scan.seek_refusal(layout, variables, true).as_deref(),
        Some("scan seek on_empty=declared")
    );
    assert_eq!(scan.seek_refusal(layout, variables, false), None);
}

// The scripted device behind a runtime that answers the run's fact snapshot as the host does
// (`records` on the run's instance at `NOW`) and commits every frame it gives with a reference of
// its own, as the host's are (K-b's stand-in, `gate_463_kbc`).
struct RunDevice {
    script: ScriptedRuntime,
    records: Vec<FactRecord>,
    ids: IdentifierIssuer,
    captured: Vec<InputFrameReference>,
}

fn run_device(screens: &[Screen], records: Vec<FactRecord>) -> RunDevice {
    RunDevice {
        script: ScriptedRuntime::new(
            screens
                .iter()
                .map(|screen| vec![scripted(*screen)])
                .collect(),
        ),
        records,
        ids: IdentifierIssuer::new().expect("identifier issuer"),
        captured: Vec::new(),
    }
}

impl ContainedTaskRuntime for RunDevice {
    type Error = &'static str;

    fn capture(&mut self) -> Result<ObservedFrame, Self::Error> {
        let mut observed = self.script.capture()?;
        let frame_id = *self
            .ids
            .mint_frame_id()
            .map_err(|_| "a frame id")?
            .transport();
        let reference = InputFrameReference {
            frame_id,
            width: observed.frame.width,
            height: observed.frame.height,
        };
        observed.input_reference = Some(reference);
        self.captured.push(reference);
        Ok(observed)
    }

    fn committed_input_frame(
        &mut self,
        reference: InputFrameReference,
    ) -> Result<Option<InputFrameContext>, Self::Error> {
        Ok(self
            .captured
            .contains(&reference)
            .then(|| InputFrameContext::for_test(reference)))
    }

    fn selection_state(
        &mut self,
        request: SelectionStateRequest,
    ) -> Result<SelectionState, Self::Error> {
        Ok(SelectionState::Snapshot {
            snapshot: InstanceFactSnapshot {
                context: InstanceFactContext {
                    instance_id: INSTANCE.to_owned(),
                    server_id: request.server,
                    game_id: request.game,
                },
                records: self.records.clone(),
                ..snapshot()
            },
            now_unix_ms: NOW,
        })
    }

    fn input(
        &mut self,
        action: InputAction,
        frame: Option<InputFrameContext>,
    ) -> Result<(), Self::Error> {
        self.script.input(action, frame)
    }

    fn record(&mut self, trace: ContainedTaskTrace) -> Result<(), Self::Error> {
        self.script.record(trace)
    }

    fn sampling_supported(&self) -> bool {
        self.script.sampling_supported()
    }

    fn step_pacing(&mut self) -> Result<StepPacing, Self::Error> {
        self.script.step_pacing()
    }

    fn step_action_gap(&mut self) -> Result<Duration, Self::Error> {
        self.script.step_action_gap()
    }

    fn is_bookkeeping_failure(error: &Self::Error) -> bool {
        <ScriptedRuntime as ContainedTaskRuntime>::is_bookkeeping_failure(error)
    }

    fn monotonic_now(&mut self) -> Instant {
        self.script.monotonic_now()
    }

    fn pause(&mut self, duration: Duration) {
        self.script.pause(duration);
    }

    fn run_time_left(&mut self) -> Option<Duration> {
        self.script.run_time_left()
    }
}

// The scan's projection a select over a scan records.
fn projection(record: &TaskSelectionRecord) -> &ScanCandidateProjection {
    match &record.projection {
        TaskSelectionProjection::V2(projection) => projection,
        TaskSelectionProjection::V1(_) => panic!("a select over a scan records the v2 projection"),
    }
}

// Whether the tap at `point` lies in `[x, y, width, height]`.
fn inside((x, y): (i32, i32), [left, top, width, height]: [i32; 4]) -> bool {
    (left..left + width).contains(&x) && (top..top + height).contains(&y)
}

// Test 9 (the slice's run in a step plan, from the first screen to the tap), the value from the
// rule: a rule-dispatched run of the package whose `stage` only a rule gives, the rule handing
// `stage_2a`, on a device that shows page 0 first. The scan taps `rect` twice, each tap showing the
// next page, reads page 2, selects `stage_2a` (`layout/stages#00`, its first slot), confirms it on a
// fresh frame and taps it; the run ends Completed on the detail page after its one step. Its inputs
// are those three taps; its one decision record holds the v2 projection with the values a scan
// writes: coverage `early_stopped` with the start evidence `rewind_check`, two rewind viewports and
// no return, one coverage viewport at offset 0, and the member `stage_2a`.
#[test]
fn seek_a_linear_run_taps_from_its_first_screen_to_the_sought_page_and_presses_its_stage() {
    let task = admitted(
        "a stage only a rule gives",
        &control(rule_variable()),
        &pick_task(seek_scan()),
    );
    let parameters = task
        .dispatched_run_parameters(Vec::new(), NOW - 1_000)
        .with_variables(task.dispatched_variable_values(&given("stage_2a")));
    let mut device = run_device(
        &[
            Screen::Page(0),
            Screen::Page(1),
            Screen::Page(2),
            Screen::Detail,
        ],
        overlaid(&parameters),
    );
    let outcome = task
        .run(&mut device)
        .unwrap_or_else(|error| panic!("the run ends normally, got {error:?}"));
    assert_eq!(
        outcome,
        ContainedTaskOutcome {
            outcome: TaskOutcome::Success,
            final_page: Some(DETAIL_PAGE.to_owned()),
            executed_steps: 1,
            selected_scheduling_outcome: None,
            designated_effect_caps: Vec::new(),
        }
    );
    let taps = device
        .script
        .inputs()
        .iter()
        .map(|input| match input {
            InputAction::Tap { x, y } => (*x, *y),
            other => panic!("a tap, got {other:?}"),
        })
        .collect::<Vec<_>>();
    assert_eq!(taps.len(), 3, "{taps:?}");
    assert!(inside(taps[0], TAP_NEXT), "{taps:?}");
    assert!(inside(taps[1], TAP_NEXT), "{taps:?}");
    assert!(inside(taps[2], FIRST_SLOT_CLICK), "{taps:?}");

    let records = device
        .script
        .traces()
        .iter()
        .filter_map(|trace| match trace {
            ContainedTaskTrace::SelectionEvaluated { selection, .. } => Some(selection.as_ref()),
            _ => None,
        })
        .collect::<Vec<_>>();
    let [record] = records.as_slice() else {
        panic!("one decision record, got {}", records.len());
    };
    assert_eq!(record.selected, ["layout/stages#00"]);
    assert!(
        matches!(
            &record.confirmation,
            TaskSelectionConfirmation::IdentityMatched { candidate_id, .. }
                if candidate_id == "layout/stages#00"
        ),
        "{:?}",
        record.confirmation
    );
    let recorded = projection(record);
    let coverage = recorded.coverage();
    assert_eq!(coverage.state, ScanCoverageState::EarlyStopped);
    assert_eq!(coverage.start, Some(ScanStartEvidence::RewindCheck));
    assert_eq!(coverage.end, None);
    assert_eq!(recorded.reposition().rewind_viewports, 2);
    assert_eq!(recorded.reposition().return_viewports, 0);
    assert_eq!(
        recorded
            .viewports()
            .iter()
            .map(|viewport| (viewport.motion, viewport.content_offset_px))
            .collect::<Vec<_>>(),
        [(ScanViewportMotion::Start, 0)]
    );
    let members = recorded
        .candidates()
        .iter()
        .map(|candidate| match candidate.features.get("member") {
            Some(CandidateFeature::Identity { value, .. }) => value.as_str(),
            other => panic!("a stage, got {other:?}"),
        })
        .collect::<Vec<_>>();
    assert_eq!(members, ["stage_2a"]);
}

// Test 10, the value's three sources off a run, on saved frames (each frame settling on two equal
// captures). The default: the select's dry run with the package's defaults seeks `stage_1b` from
// page 0, one tap, and chooses it. The replay's `--variable`: the scan replay given `stage_0a` seeks
// it from page 2, two taps back, its one member `stage_0a`. The rule: the dry run of the package
// whose `stage` only a rule gives, with the rule's `stage_2b` as a dispatch hands it, reads page 2
// at once and chooses it; without a value it is refused before the scan's first tap,
// `contained_task_variable_value_missing` with the package and the variable.
#[test]
fn seek_the_value_comes_from_the_default_the_replays_variable_or_the_rule() {
    let task = admitted(
        "a stage with its default",
        &control(stage_variable(|_| {})),
        &pick_task(seek_scan()),
    );
    let decided = dry_run_scan_decide(
        &task,
        "pick",
        settled(&[Screen::Page(0), Screen::Page(1)]),
        (&snapshot(), NOW),
        &task.default_run_values(),
        None,
    )
    .unwrap_or_else(|error| panic!("the default's decision, got {error}"));
    assert_eq!(decided.scan.coverage, ScanCoverageState::EarlyStopped);
    assert_eq!(decided.scan.rewind_viewports, 1);
    assert_eq!(decided.scan.start, Some(ScanStartEvidence::RewindCheck));
    assert!(
        matches!(
            decided.decision.outcome,
            SelectionOutcome::Selected { count: 1 }
        ),
        "{:?}",
        decided.decision.outcome
    );
    let chosen = decided.chosen.expect("the default's stage");
    assert_eq!(chosen.identity, "stage_1b");

    let given_values = task
        .given_variable_values(&given("stage_0a"))
        .unwrap_or_else(|refusal| panic!("the given value, refused: {refusal:?}"));
    let replayed = replay_scan(
        &task,
        "pick",
        &ScanDeclaration::for_test(seek_scan()),
        settled(&[Screen::Page(2), Screen::Page(1), Screen::Page(0)]),
        &crate::OfflineReplayFacts::Empty { now_unix_ms: NOW },
        &task.default_run_parameters().with_variables(given_values),
    )
    .unwrap_or_else(|error| panic!("the replay, got {error}"));
    assert_eq!(replayed.coverage, ScanCoverageState::EarlyStopped);
    assert_eq!(replayed.rewind_viewports, 2);
    assert_eq!(
        replayed
            .members
            .iter()
            .map(|member| member.identity.as_str())
            .collect::<Vec<_>>(),
        ["stage_0a"]
    );

    let rule = admitted(
        "a stage only a rule gives",
        &control(rule_variable()),
        &pick_task(seek_scan()),
    );
    let dispatched = rule
        .dispatched_run_parameters(Vec::new(), NOW - 1_000)
        .with_variables(rule.dispatched_variable_values(&given("stage_2b")));
    let decided = dry_run_scan_decide(
        &rule,
        "pick",
        settled(&[Screen::Page(2)]),
        (&snapshot(), NOW),
        &dispatched,
        None,
    )
    .unwrap_or_else(|error| panic!("the rule's decision, got {error}"));
    assert_eq!(decided.scan.rewind_viewports, 0);
    assert_eq!(decided.scan.start, Some(ScanStartEvidence::StartCheck));
    let chosen = decided.chosen.expect("the rule's stage");
    assert_eq!(chosen.identity, "stage_2b");

    let error = dry_run_scan_decide(
        &rule,
        "pick",
        settled(&[Screen::Page(2)]),
        (&snapshot(), NOW),
        &rule.default_run_values(),
        None,
    )
    .expect_err("no value of a stage only a rule gives");
    assert_eq!(error.code().as_str(), VALUE_MISSING, "{error}");
    assert_eq!(error.detail(), Some("variable_name=stage"));
    assert_eq!(value(&error, "package_id"), PACKAGE_ID);
    assert_eq!(value(&error, "variable_name"), STAGE);
}
