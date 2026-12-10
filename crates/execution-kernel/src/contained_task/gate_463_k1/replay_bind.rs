// SPDX-License-Identifier: AGPL-3.0-only

// REPLAY-BIND (`contracts/selection-graph.md`, "Offline"; tests 1 to 3 and 6 of the slice): the
// kernel's dry run and whole replay bind every frame they capture, as a Runtime binds the frame it
// committed, the run's `n`-th capture to the offline frame identity `frame_`, sixteen zeros and
// `n` in sixteen hexadecimal digits. A select over a scan, whose decision record names a frame for
// each coverage viewport and for its confirmation, now goes on past its decision offline; before
// the binding it was refused there (`selection_evaluation_failed`, a viewport without its frame).
// A whole replay's refused end carries the kernel's detail text of its failure beside its outcome.
//
// The package is K1's card list package (the parent gate's `card_list_package`): a `linear_steps`
// task whose one select step `pick` scans the list of six cards, which fits one screen, keeps
// `WANTED` alone and taps it into the detail page. Its saved frames are K1's card screens, the
// list and then the detail page, read in order: every capture takes the next one.

use super::*;
use crate::{
    OfflineDecision, OfflineReplayEnd, OfflineReplayFacts, OfflineReplayResult,
    replay_contained_task, simulate_contained_task_at,
};
use actingcommand_contract::{FrameId, OfflineFrameIssuer, TaskSelectionProjection};
use std::convert::Infallible;

// The instant a select step evaluates the empty snapshot at, as K1's devices answer it.
const NOW_UNIX_MS: u64 = 1_000_000;
// The saved list frames: more than `pick` captures before its tap (its dispatched frame, the frame
// its scan settles on and the two its confirmation settles on); the wait for the detail page after
// the tap passes over the rest. Then the saved frames of the detail page.
const LISTS: usize = 5;
const DETAILS: usize = 4;
// The detail of `pick`'s failure when its confirmation captures the detail page.
const PAGE_CHANGED_DETAIL: &str = "operation=pick from=list observed_page=neutral/detail";

// K1's card list (`list`) or its detail page as a saved frame.
fn saved(list: bool) -> Frame {
    let pixels = (0..CARD_HEIGHT)
        .flat_map(|y| (0..CARD_WIDTH).flat_map(move |x| card_pixel(list, x, y)))
        .collect::<Vec<u8>>();
    Frame::from_pixels(
        CARD_WIDTH,
        CARD_HEIGHT,
        pixels,
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("a saved frame")
}

// `lists` saved frames of the card list, then `details` of the detail page.
fn saved_path(lists: usize, details: usize) -> Vec<Frame> {
    std::iter::repeat_with(|| saved(true))
        .take(lists)
        .chain(std::iter::repeat_with(|| saved(false)).take(details))
        .collect()
}

// K1's card list package, admitted with its card reader.
fn card_task() -> PreparedContainedTask {
    PreparedContainedTask::load_with_vision_provider(
        "neutral.instance",
        &card_list_package(),
        Arc::new(CardNames),
    )
    .unwrap_or_else(|error| panic!("the card list package: refused: {error}"))
}

// The whole replay of `task` over `frames`, a select step evaluating the empty snapshot.
fn replayed(task: &PreparedContainedTask, frames: Vec<Frame>) -> OfflineReplayResult {
    replay_contained_task(
        task,
        frames.into_iter().map(Ok::<_, Infallible>),
        OfflineReplayFacts::Empty {
            now_unix_ms: NOW_UNIX_MS,
        },
    )
    .expect("the replay gives a result")
}

// The position, from 1, of the capture whose offline frame identity is `frame_id` among a run's
// first `read` captures; the identity is spelled `frame_` and the position in 32 hexadecimal
// digits.
fn position(frame_id: FrameId, read: usize) -> usize {
    let mut issuer = OfflineFrameIssuer::default();
    let at = (1..=read)
        .find(|_| issuer.mint_frame_id().expect("an offline identity") == frame_id)
        .unwrap_or_else(|| panic!("the offline identity of one of the run's {read} captures"));
    assert_eq!(
        serde_json::to_value(frame_id).expect("the identity's spelling"),
        json!(format!("frame_{at:032x}"))
    );
    at
}

// Test 1: the whole replay of the card list package goes through `pick`'s scan. It builds the
// step's decision record, `selected` with its key, each coverage viewport naming the offline
// identity of a list frame and the identity confirmed on a later list frame, taps the wanted card
// (its anchor at (4, 34), the click box 2 px right of it and 1 px down, 4 x 4 px) once, and is
// Completed on the detail page after the one step.
#[test]
fn replay_bind_t1_a_replayed_scan_select_records_its_bound_viewports_and_goes_on() {
    let result = replayed(&card_task(), saved_path(LISTS, DETAILS));

    assert_eq!(
        result.end,
        OfflineReplayEnd::Completed {
            final_page: Some(DETAIL_PAGE.to_owned()),
            executed_steps: 1,
            scheduling_outcome_key: None,
        }
    );
    let [step] = result.steps.as_slice() else {
        panic!("one step: {:?}", result.steps);
    };
    assert_eq!(step.operation_label, "pick");
    assert_eq!(step.reached_page.as_deref(), Some(DETAIL_PAGE));
    let [effect] = step.effects.as_slice() else {
        panic!("one input: {:?}", step.effects);
    };
    assert!(
        matches!(
            effect.action,
            InputAction::Tap {
                x: 6..=9,
                y: 35..=38
            }
        ),
        "{:?}",
        effect.action
    );
    let record = step
        .selection
        .as_deref()
        .expect("the step's decision record");
    assert_eq!(
        record.selection_result,
        TaskSelectionOutcome::Selected { count: 1 }
    );
    assert_eq!(record.outcome_key, "card_selected");
    let TaskSelectionProjection::V2(scan) = &record.projection else {
        panic!("a scan's projection: {:?}", record.projection);
    };
    let viewports = scan
        .viewports()
        .iter()
        .map(|viewport| position(viewport.frame_id, result.frames_read))
        .collect::<Vec<_>>();
    assert!(!viewports.is_empty(), "{:?}", scan.viewports());
    let TaskSelectionConfirmation::IdentityMatched { frame_id, .. } = &record.confirmation else {
        panic!(
            "the identity confirmed on a bound frame: {:?}",
            record.confirmation
        );
    };
    let confirmed = position(*frame_id, result.frames_read);
    assert!(
        viewports.iter().all(|viewport| *viewport < confirmed),
        "viewports {viewports:?}, confirmed {confirmed}"
    );
    assert!(confirmed <= LISTS, "confirmed {confirmed}");
}

// Test 2: the dry run of the same package over the saved list frames decides `pick` on its first
// screen and confirms it on its bound frames: its first effect, where it stops, is the tap inside
// the wanted card's click box, at the instant the dry run was given.
#[test]
fn replay_bind_t2_a_dry_run_of_a_scan_select_on_its_first_screen_would_tap_the_wanted_card() {
    let simulated = simulate_contained_task_at(&card_task(), saved_path(LISTS, 0), NOW_UNIX_MS)
        .expect("a dry run");

    let OfflineDecision::WouldClick {
        operation_label,
        action,
        ..
    } = &simulated.decision
    else {
        panic!("a tap, got {:?}", simulated.decision);
    };
    assert_eq!(operation_label, "pick");
    assert!(
        matches!(
            action,
            InputAction::Tap {
                x: 6..=9,
                y: 35..=38
            }
        ),
        "{action:?}"
    );
    assert_eq!(simulated.selection_now_unix_ms, Some(NOW_UNIX_MS));
}

// Test 3: the same input replayed twice answers the same bytes, the offline frame identities of
// its decision record included.
#[test]
fn replay_bind_t3_the_same_input_replays_to_the_same_bytes() {
    let task = card_task();
    let first = serde_json::to_vec(&replayed(&task, saved_path(LISTS, DETAILS)))
        .expect("the answer's JSON");
    let second = serde_json::to_vec(&replayed(&task, saved_path(LISTS, DETAILS)))
        .expect("the answer's JSON");

    assert_eq!(first, second);
    let text = String::from_utf8(first).expect("UTF-8 JSON");
    assert!(
        text.contains("\"frame_0000000000000000"),
        "an offline frame identity in {text}"
    );
}

// Test 6: a whole replay that ends refused in a step carries the kernel's detail text in its end.
// The card list shows on two frames only, so `pick`'s confirmation captures the detail page and
// the step fails `selection_page_changed`: the end carries that outcome and the detail naming the
// operation, its page and the page observed, in the answer's `end.detail`. The dry run's refused
// decision over the same screens carries the same detail.
#[test]
fn replay_bind_t6_a_refused_step_s_end_carries_the_kernel_s_detail() {
    let task = card_task();
    let run = replayed(&task, saved_path(2, 3));

    let OfflineReplayEnd::Refused { outcome, detail } = &run.end else {
        panic!("a refused end, got {:?}", run.end);
    };
    assert_eq!(
        outcome.code().as_str(),
        ExecutionKernelCode::SelectionPageChanged.as_str()
    );
    assert_eq!(detail.as_deref(), Some(PAGE_CHANGED_DETAIL));
    let answer = serde_json::to_value(&run).expect("the answer's JSON");
    assert_eq!(
        answer["end"]["outcome"]["code"],
        json!(ExecutionKernelCode::SelectionPageChanged.as_str()),
        "{answer}"
    );
    assert_eq!(
        answer["end"]["detail"],
        json!(PAGE_CHANGED_DETAIL),
        "{answer}"
    );

    let simulated =
        simulate_contained_task_at(&task, saved_path(2, 2), NOW_UNIX_MS).expect("a dry run");
    let OfflineDecision::Refused { code, detail } = &simulated.decision else {
        panic!("a refused dry run, got {:?}", simulated.decision);
    };
    assert_eq!(
        code.as_str(),
        ExecutionKernelCode::SelectionPageChanged.as_str()
    );
    assert_eq!(detail.as_deref(), Some(PAGE_CHANGED_DETAIL));
}
