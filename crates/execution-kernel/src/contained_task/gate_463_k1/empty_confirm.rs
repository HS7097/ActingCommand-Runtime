// SPDX-License-Identifier: AGPL-3.0-only

// EMPTY-CONFIRM (`contracts/selection-graph.md`, "Confirming a one-frame end";
// `contracts/linear-steps.md`, "Select steps"): a single-frame select step whose decision on its
// one frame ends the run (`on_empty`), ends it on a passed-over key or leaves a loop confirms that
// end on a further frame before it ends. On K1's base package and its scripted device (the parent
// gate's `path(chooser, after_pick)`), `pick` decides on the first frame of the list and its
// confirmation frame is a later frame the device shows. K1's cards declare no consensus, so `pick`
// takes that frame at once and, while the cards' slots changed by more than the frame-change
// default since the frame before (the default of an input recheck's `still_frames`), waits one
// capture interval (50 ms) and takes another, for 1 000 ms at most and never longer than the
// step's time leaves beside what that frame needs (the cards' two OCR reads, 1 000 ms each; the
// pages and the guard are colours, which need nothing). The frames of that wait are compared by
// their slots alone: only the frame it ends on is recognized. The same end on that frame ends the
// run there, recorded twice; a card selected there is tapped after its own confirmation; another
// page there fails `selection_page_changed`, a failed guard there the guard's refusal; with too
// little of the step's time left, before that frame or on it, the end stands on its one frame,
// recorded once. A whole replay of the package reads that frame too, from its saved sequence. A
// layout with consensus (the sampled card) takes that frame at once, with no wait.

use super::*;
use crate::{OfflineReplayEnd, OfflineReplayFacts, replay_contained_task};
use std::convert::Infallible;

// The capture interval of K1's control, which the wait for still slots pauses by.
const INTERVAL: Duration = Duration::from_millis(50);

// The list with both cards closed and both read: `pick` decides `empty` with nothing unknown.
fn closed() -> ScriptedFrame {
    list((ALPHA, false), (BRAVO, false))
}

// The list with both cards closed and read alike, the name pixels' other channels in one of two
// variants: the scripted provider reads a name from its pixel's red level alone, so every variant
// reads the same names, while from one variant to the other both slots change by far more than the
// frame-change default.
fn shimmering(variant: usize) -> ScriptedFrame {
    let name = |code: u8| {
        if variant.is_multiple_of(2) {
            [code, 255, 0]
        } else {
            [code, 0, 255]
        }
    };
    ScriptedFrame::rgb(
        WIDTH,
        1,
        &[LIST, GREEN, name(ALPHA), BLACK, name(BRAVO), BLACK],
    )
}

// The empty end's record as K1's step that declares `on_empty` writes it: the decision `empty`,
// nothing unknown, no confirmation attempted.
fn assert_empty_end(case: &str, record: &TaskSelectionRecord) {
    assert_eq!(
        record.selection_result,
        TaskSelectionOutcome::Empty,
        "{case}"
    );
    assert_eq!(record.outcome_key, "card_empty", "{case}");
    assert_eq!(
        record.unknown_check,
        Some(TaskSelectionUnknownCheck {
            unknown_instances: 0,
            blocking: TaskSelectionBlocking::None,
            upper_bound: TaskSelectionUpperBound::NoneUnknown,
        }),
        "{case}"
    );
    assert_eq!(
        record.confirmation,
        TaskSelectionConfirmation::NotAttempted,
        "{case}"
    );
}

// Test `[empty, empty]`: both cards are closed on the frame the list arrived on and on the next.
// The slots did not change, so the next frame is the confirmation frame at once, with no pause; it
// decides the same end, so the run is Completed on the list with `task_not_found` after two steps,
// nothing tapped. The end is recorded on each frame: two records of `pick`, the second the
// confirmation frame's own decision, both `empty` with nothing unknown and `not_attempted`, as
// every decision that chose nobody records. Two frames of the list were captured.
#[test]
fn empty_confirm_an_empty_end_that_holds_on_the_next_frame_ends_with_a_record_of_each() {
    let task = base_package();
    let mut device = Device::new(path(vec![closed(), closed()], vec![plain(DETAIL)]));

    let outcome = task
        .run(&mut device)
        .unwrap_or_else(|error| panic!("expected the run to end normally, got {error:?}"));

    assert_eq!(outcome, completed(LIST_PAGE, 2, Some(NOT_FOUND)));
    let records = device.records();
    let [(1, first), (1, confirming)] = records.as_slice() else {
        panic!("two decision records of step 1: {:?}", device.kinds());
    };
    assert_empty_end("the step's frame", first);
    assert_empty_end("the confirmation frame", confirming);
    assert_eq!(
        device.finished(),
        [(0, "open", LIST_PAGE), (1, "pick", LIST_PAGE)]
    );
    assert_no_pick_input("a confirmed empty end", &device);
    assert_eq!(device.script.captures_after(1), 2);
    assert!(
        device.script.pauses().is_empty(),
        "{:?}",
        device.script.pauses()
    );
}

// Test `[empty (not settled), selected]`: on the frame the list arrived on both cards are closed,
// and on every later frame the first is open. The empty end is recorded, then the next frame is
// taken at once: the first slot changed (its open mark), so `pick` waits one capture interval and
// takes another, on which the slots held still. That frame selects the first card: it is taken up
// as the step's frame, its candidate is confirmed on one more frame as every selected candidate is
// (`matched`) and tapped inside its click box (x 2 or 3), and the run goes on to done. Two records
// of `pick`: the step's frame's `empty`, then the taken frame's `selected` with its confirmation.
// Four frames of the list: the arrival, the changed one, the still one, the selected card's own
// confirmation frame.
#[test]
fn empty_confirm_a_card_open_on_the_confirmation_frame_is_tapped_after_its_own_confirmation() {
    let task = base_package();
    let mut device = Device::new(path(
        vec![closed(), list((ALPHA, true), (BRAVO, false))],
        vec![plain(DETAIL)],
    ));

    let outcome = task
        .run(&mut device)
        .unwrap_or_else(|error| panic!("expected the run to end normally, got {error:?}"));

    assert_eq!(outcome, completed(DONE_PAGE, 3, None));
    let records = device.records();
    let [(1, first), (1, taken)] = records.as_slice() else {
        panic!("two decision records of step 1: {:?}", device.kinds());
    };
    assert_empty_end("the step's frame", first);
    assert_eq!(
        taken.selection_result,
        TaskSelectionOutcome::Selected { count: 1 }
    );
    assert_eq!(taken.selected, ["layout/cards#00"]);
    assert!(
        matches!(
            taken.confirmation,
            TaskSelectionConfirmation::Matched { .. }
        ),
        "{:?}",
        taken.confirmation
    );
    assert_eq!(device.inputs().len(), 3, "{:?}", device.inputs());
    assert!(
        matches!(device.inputs()[1], InputAction::Tap { x: 2..=3, y: 0 }),
        "{:?}",
        device.inputs()[1]
    );
    assert_eq!(
        device
            .intents()
            .iter()
            .map(|(step, operation, _)| (*step, *operation))
            .collect::<Vec<_>>(),
        [(0, "open"), (1, "pick"), (2, "close")]
    );
    assert_eq!(device.script.captures_after(1), 4);
    assert_eq!(device.script.pauses(), [INTERVAL]);
}

// Test `[empty, another page]`: the list arrives with both cards closed and the next frame shows the
// detail page; the slots read alike on both, so that frame is the confirmation frame at once. It is
// not `pick`'s page: the run fails `selection_page_changed`, naming the page it saw, as a selected
// candidate's confirmation frame of another page does. The step's frame's `empty` is the one
// record, and nothing is tapped.
#[test]
fn empty_confirm_a_confirmation_frame_of_another_page_fails_selection_page_changed() {
    let task = base_package();
    let mut device = Device::new(path(vec![closed(), plain(DETAIL)], vec![plain(DETAIL)]));

    let error = failed("another page", task.run(&mut device));

    assert_eq!(
        error.code().as_str(),
        ExecutionKernelCode::SelectionPageChanged.as_str(),
        "{error}"
    );
    assert_eq!(
        error.detail(),
        Some("operation=pick from=list observed_page=neutral/detail")
    );
    let records = device.records();
    let [(1, record)] = records.as_slice() else {
        panic!("one decision record of step 1: {:?}", device.kinds());
    };
    assert_empty_end("the step's frame", record);
    assert_no_pick_input("another page", &device);
    assert_eq!(device.script.captures_after(1), 2);
}

// Test of the slots that never hold still: the list arrives with both cards closed, and every
// later frame changes both slots (`shimmering`) while still reading two closed cards. `pick` takes
// a frame, pauses one capture interval and takes another, for as long as the wait's 1 000 ms last:
// twenty pauses of 50 ms, the clock exactly at the bound, and the frame taken there (the
// twenty-first after the arrival) confirms the end as usual: Completed on the list with
// `task_not_found`, two records, nothing tapped. Fix round 1: the twenty frames the wait passed
// over are captured (each its `CaptureCompleted`) but never recognized; between the two records
// the one page recognition is the confirmation frame's.
#[test]
fn empty_confirm_slots_that_never_hold_still_are_confirmed_on_the_frame_at_the_bound() {
    let task = base_package();
    let chooser = (0..24).map(shimmering).collect::<Vec<_>>();
    let mut device = Device::new(path(chooser, vec![plain(DETAIL)]));

    let outcome = task
        .run(&mut device)
        .unwrap_or_else(|error| panic!("expected the run to end normally, got {error:?}"));

    assert_eq!(outcome, completed(LIST_PAGE, 2, Some(NOT_FOUND)));
    let records = device.records();
    let [(1, first), (1, confirming)] = records.as_slice() else {
        panic!("two decision records of step 1: {:?}", device.kinds());
    };
    assert_empty_end("the step's frame", first);
    assert_empty_end("the frame at the bound", confirming);
    let pauses = device.script.pauses();
    assert_eq!(pauses, [INTERVAL; 20], "{pauses:?}");
    assert_eq!(
        pauses.iter().sum::<Duration>(),
        Duration::from_millis(1_000)
    );
    assert_eq!(device.script.captures_after(1), 22);
    assert_eq!(captures_and_recognitions_between_records(&device), (21, 1));
    assert_no_pick_input("slots that never hold still", &device);
}

// Fix round 1: the captures and the page recognitions (`CaptureCompleted`, `RecognitionStarted`)
// between `pick`'s first two decision records, the frames of the wait and of the confirmation.
fn captures_and_recognitions_between_records(device: &Device) -> (usize, usize) {
    let traces = device.traces();
    let decided = traces
        .iter()
        .enumerate()
        .filter(|(_, trace)| matches!(trace, ContainedTaskTrace::SelectionEvaluated { .. }))
        .map(|(at, _)| at)
        .collect::<Vec<_>>();
    let [first, second, ..] = decided.as_slice() else {
        panic!("two decision records: {:?}", device.kinds());
    };
    let between = &traces[first + 1..*second];
    let captures = between
        .iter()
        .filter(|trace| matches!(trace, ContainedTaskTrace::CaptureCompleted { .. }))
        .count();
    let recognitions = between
        .iter()
        .filter(|trace| matches!(trace, ContainedTaskTrace::RecognitionStarted { .. }))
        .count();
    (captures, recognitions)
}

// Test of too little time: the step's record of its empty end moves the clock 4 000 ms on, so 1 000
// ms of the step's 5 000 are left, less than the confirmation frame needs (the cards' two OCR
// reads, 1 000 ms each). The end stands on the step's own frame, as it did before it was
// confirmed: Completed on the list with `task_not_found`, its one record, no further frame
// captured and nothing tapped; the time never fails a step that ended.
#[test]
fn empty_confirm_too_little_of_the_steps_time_left_ends_on_the_steps_frame_unconfirmed() {
    let task = base_package();
    let mut device = Device {
        jump: Some(Duration::from_millis(4_000)),
        ..Device::new(path(vec![closed()], vec![plain(DETAIL)]))
    };

    let outcome = task
        .run(&mut device)
        .unwrap_or_else(|error| panic!("expected the run to end normally, got {error:?}"));

    assert_eq!(outcome, completed(LIST_PAGE, 2, Some(NOT_FOUND)));
    let records = device.records();
    let [(1, record)] = records.as_slice() else {
        panic!("one decision record of step 1: {:?}", device.kinds());
    };
    assert_empty_end("the step's frame", record);
    assert_eq!(device.script.captures_after(1), 1);
    assert_no_pick_input("too little time", &device);
}

// Fix round 1, the wait cut short by the step's time: the step's record of its empty end moves the
// clock 2 500 ms on (the device's one pause of that length), so 2 500 ms of the step's 5 000 are
// left, and the confirmation frame needs 2 000 of them (the cards' two OCR reads; its page
// recognition and guard, colours, nothing). The wait may take the 500 ms between, less than its
// 1 000: on slots that never hold still it pauses ten times 50 ms and takes the frame at that
// bound (the eleventh after the arrival), which still has its 2 000 ms and confirms the end:
// Completed on the list with `task_not_found`, two records, nothing tapped.
#[test]
fn empty_confirm_the_wait_is_cut_to_what_the_steps_time_leaves_beside_the_frame() {
    const JUMP: Duration = Duration::from_millis(2_500);
    let task = base_package();
    let chooser = (0..24).map(shimmering).collect::<Vec<_>>();
    let mut device = Device {
        jump: Some(JUMP),
        ..Device::new(path(chooser, vec![plain(DETAIL)]))
    };

    let outcome = task
        .run(&mut device)
        .unwrap_or_else(|error| panic!("expected the run to end normally, got {error:?}"));

    assert_eq!(outcome, completed(LIST_PAGE, 2, Some(NOT_FOUND)));
    let records = device.records();
    let [(1, first), (1, confirming)] = records.as_slice() else {
        panic!("two decision records of step 1: {:?}", device.kinds());
    };
    assert_empty_end("the step's frame", first);
    assert_empty_end("the frame at the cut bound", confirming);
    let pauses = device.script.pauses();
    assert_eq!(pauses.first(), Some(&JUMP), "{pauses:?}");
    assert_eq!(pauses[1..], [INTERVAL; 10], "{pauses:?}");
    assert_eq!(device.script.captures_after(1), 12);
    assert_eq!(captures_and_recognitions_between_records(&device), (11, 1));
    assert_no_pick_input("a wait cut short", &device);
}

// Fix round 1, a check of the step's time refusing the confirmation frame: the frame after the
// arrival shows the same closed cards, so it is the confirmation frame at once, but it takes 4 000
// ms to deliver. It is recognized and its guard passes; then 1 000 ms of the step's 5 000 are left,
// less than its projection needs (the cards' two OCR reads, 1 000 ms each), and the projection's
// check refuses it (`candidate_sample_budget_insufficient`). The end stands on the step's own frame
// as it did before it was confirmed: Completed on the list with `task_not_found`, its one record,
// nothing tapped; the time never fails a step that ended.
#[test]
fn empty_confirm_a_confirmation_frame_refused_for_time_leaves_the_end_unconfirmed() {
    let task = base_package();
    let mut device = Device::new(path(
        vec![
            closed(),
            closed().delivered_after(Duration::from_millis(4_000)),
        ],
        vec![plain(DETAIL)],
    ));

    let outcome = task
        .run(&mut device)
        .unwrap_or_else(|error| panic!("expected the run to end normally, got {error:?}"));

    assert_eq!(outcome, completed(LIST_PAGE, 2, Some(NOT_FOUND)));
    let records = device.records();
    let [(1, record)] = records.as_slice() else {
        panic!("one decision record of step 1: {:?}", device.kinds());
    };
    assert_empty_end("the step's frame", record);
    assert_eq!(device.script.captures_after(1), 2);
    assert!(
        device.script.pauses().is_empty(),
        "{:?}",
        device.script.pauses()
    );
    assert_no_pick_input("a confirmation frame refused for time", &device);
}

// Fix round 1, the guard on the confirmation frame: the frame after the arrival shows the same
// closed cards on the list, so it is the confirmation frame at once, but the guard's mark is off.
// The step's guard fails there: the run fails with the guard's refusal
// (`contained_task_guard_refused`), the step's frame's `empty` its one record, nothing tapped.
#[test]
fn empty_confirm_a_guard_that_fails_on_the_confirmation_frame_fails_the_step() {
    let task = base_package();
    let unguarded = ScriptedFrame::rgb(
        WIDTH,
        1,
        &[LIST, BLACK, [ALPHA, 0, 0], BLACK, [BRAVO, 0, 0], BLACK],
    );
    let mut device = Device::new(path(vec![closed(), unguarded], vec![plain(DETAIL)]));

    let error = failed("a failed guard", task.run(&mut device));

    assert_eq!(
        error.code().as_str(),
        ExecutionKernelCode::ContainedTaskGuardRefused.as_str(),
        "{error}"
    );
    let records = device.records();
    let [(1, record)] = records.as_slice() else {
        panic!("one decision record of step 1: {:?}", device.kinds());
    };
    assert_empty_end("the step's frame", record);
    assert_no_pick_input("a failed guard", &device);
    assert_eq!(device.script.captures_after(1), 2);
}

// The one-step task over the sampled card, `pick` declaring `on_empty`, its key mapped to the list
// beside the usual ending on the detail page.
fn sampled_on_empty_task() -> Value {
    let mut task = sampled_task();
    task["operations"] = json!([pick("layout/sampled", true)]);
    task["scheduling_outcome"] =
        json!({"mappings": [mapping(DONE_KEY, "detail"), mapping(NOT_FOUND, "list")]});
    task
}

// Fix round 1, a layout that declares consensus: the sampled card, whose open mark is read on two
// frames 1 ms apart, closed on every frame of the list. `pick` decides `empty` on the list's frame
// and the sample after it, and takes the confirmation frame at once, as a selected card's is taken:
// no wait for still slots, so no capture interval is paused, only the 1 ms between the samples of
// each of the two projections. That frame decides the same end: Completed on the list with
// `task_not_found` after its one step, two `empty` records, nothing tapped.
#[test]
fn empty_confirm_a_layout_with_consensus_takes_the_confirmation_frame_at_once() {
    const SAMPLE: Duration = Duration::from_millis(1);
    let task = admitted(
        "a sampled select step with on_empty",
        &control(1),
        &sampled_on_empty_task(),
        &policy(
            "layout/sampled",
            false,
            "none_allowed",
            json!([{"kind": "candidate_id", "direction": "lowest_first"}]),
        ),
    );
    let mut device = Device::new(vec![vec![closed()], vec![plain(DETAIL)]]);

    let outcome = task
        .run(&mut device)
        .unwrap_or_else(|error| panic!("expected the run to end normally, got {error:?}"));

    assert_eq!(outcome, completed(LIST_PAGE, 1, Some(NOT_FOUND)));
    let records = device.records();
    let [(0, first), (0, confirming)] = records.as_slice() else {
        panic!("two decision records of step 0: {:?}", device.kinds());
    };
    for record in [first, confirming] {
        assert_eq!(record.selection_result, TaskSelectionOutcome::Empty);
        assert_eq!(record.confirmation, TaskSelectionConfirmation::NotAttempted);
    }
    assert_eq!(device.script.pauses(), [SAMPLE, SAMPLE]);
    assert!(device.inputs().is_empty(), "{:?}", device.inputs());
}

// The base package's saved frames: home, then `lists` frames of the list with both cards closed,
// as `plain(HOME)` and `closed()` show them.
fn saved_frames(lists: usize) -> Vec<Frame> {
    let saved = |pixels: [[u8; 3]; 6]| {
        Frame::from_pixels(
            WIDTH,
            1,
            pixels.concat(),
            PixelFormat::Rgb8,
            CaptureBackendName::FixtureSimulation,
        )
        .expect("a saved frame")
    };
    let unread = [UNREAD, 0, 0];
    let mut frames = vec![saved([HOME, GREEN, unread, BLACK, unread, BLACK])];
    frames.extend(
        std::iter::repeat_with(|| saved([LIST, GREEN, [ALPHA, 0, 0], BLACK, [BRAVO, 0, 0], BLACK]))
            .take(lists),
    );
    frames
}

// Test of the whole replay: every capture reads the next saved frame, the confirmation frame of an
// end included. Given home and one frame of the list, `pick` decides `empty` on that frame (its
// record is the replay's) and its confirmation needs a frame after the last: the replay ends
// `offline_fixture_exhausted`, two frames read, strict as for any frame. Given one more frame of
// the list, the end is confirmed on it and the replay completes on the list with `task_not_found`
// after two steps, three frames read.
#[test]
fn empty_confirm_a_whole_replay_reads_the_confirmation_frame_of_an_end() {
    let task = base_package();
    let replayed = |lists: usize| {
        replay_contained_task(
            &task,
            saved_frames(lists).into_iter().map(Ok::<_, Infallible>),
            OfflineReplayFacts::Empty {
                now_unix_ms: 1_000_000,
            },
        )
        .expect("the replay gives a result")
    };

    let short = replayed(1);
    assert_eq!(short.frames_read, 2);
    match &short.end {
        OfflineReplayEnd::Refused { outcome, .. } => assert_eq!(
            outcome.code().as_str(),
            ExecutionKernelCode::OfflineFixtureExhausted.as_str()
        ),
        other => panic!("a refused replay, got {other:?}"),
    }
    let pick = short
        .steps
        .iter()
        .find(|step| step.operation_label == "pick")
        .expect("pick started");
    assert_eq!(
        pick.selection
            .as_ref()
            .map(|record| record.selection_result.clone()),
        Some(TaskSelectionOutcome::Empty)
    );

    let full = replayed(2);
    assert_eq!(full.frames_read, 3);
    assert_eq!(
        full.end,
        OfflineReplayEnd::Completed {
            final_page: Some(LIST_PAGE.to_owned()),
            executed_steps: 2,
            scheduling_outcome_key: Some(NOT_FOUND.to_owned()),
        }
    );
}
