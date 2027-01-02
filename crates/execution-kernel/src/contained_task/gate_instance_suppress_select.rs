// SPDX-License-Identifier: AGPL-3.0-only

// What the offline tools say of the suppression of a layout's instance rectangles in a single-frame
// select (since 0.12.206; contracts/candidate-projection.md, "Generation"; contracts/selection-graph.md,
// "Offline"): a whole replay's step gives, beside its decision record, how many anchor matches the
// layout's `instance_suppress_iou_milli` left out of the frame that record was decided on, and the
// kernel's dry run of the step gives it beside its projection, 0 among them; over a layout that does
// not declare the member neither answer has it.
//
// Every expected value comes from those lines and the fixture. The package is `gate_404_fs3`'s: one
// select step from `home` to `terminal` over its markers, confirmed by its candidate set, its
// instances 40 px wide here. `home` shows the marker at (10, 30) and once more at (28, 30): the two
// instances share 22 of 58 columns, 379 thousandths. The policy chooses the first of equals. The gate
// reads no clock.

use super::*;
use crate::{OfflineReplayEnd, OfflineReplayFacts, OfflineReplayResult, replay_contained_task};
use std::convert::Infallible;

const NOW: u64 = 1_000_000;

/// The step over the markers, each instance 40 px wide, declaring the member when given.
fn wide_task(instance_suppress: Option<u16>) -> PreparedContainedTask {
    let mut layout = marker_layout();
    layout["instance_rect"]["width"] = json!(40);
    if let Some(milli) = instance_suppress {
        layout["instance_suppress_iou_milli"] = json!(milli);
    }
    let select = json!({"layout_id": LAYOUT, "policy": {"path": "policies/select.json"}});
    admit(&task(layout, select), &policy(LAYOUT))
        .unwrap_or_else(|error| panic!("the step is refused: {error}"))
}

/// The home page with the marker twice, 18 px apart.
fn doubled() -> Frame {
    pixels(WIDTH, HEIGHT, |x, y| match (x, y) {
        (0, 0) => RED,
        (1, 0) => GREEN,
        _ => [10_u32, 28]
            .into_iter()
            .find(|left| (*left..left + 8).contains(&x) && (30..36).contains(&y))
            .map_or(BACKGROUND, |left| noise(x - left, y - 30)),
    })
}

/// The whole replay of the step: `home`, its confirmation frame and `terminal`.
fn replayed(task: &PreparedContainedTask) -> OfflineReplayResult {
    let frames = [doubled(), doubled(), frame(TERMINAL)];
    replay_contained_task(
        task,
        frames.into_iter().map(Ok::<_, Infallible>),
        OfflineReplayFacts::Empty { now_unix_ms: NOW },
    )
    .expect("the replay gives a result")
}

// The repeated marker left out at 300, kept at 500 and kept without the member: the replay of the
// select and the dry run of its step answer 1, 0 and no such member, each beside one, two and two
// candidates; the run completes each time.
#[test]
fn instance_suppress_a_single_frame_select_says_offline_how_many_matches_were_left_out() {
    let snapshot = InstanceFactSnapshot {
        snapshot_id: "snapshot:test:empty".to_owned(),
        ledger_position: 1,
        context: InstanceFactContext {
            instance_id: "neutral.instance".to_owned(),
            server_id: "test".to_owned(),
            game_id: "neutral".to_owned(),
        },
        records: Vec::new(),
    };
    for (member, candidates, left_out) in [
        (Some(300), 1, Some(1)),
        (Some(500), 2, Some(0)),
        (None, 2, None),
    ] {
        let task = wide_task(member);
        let expected = left_out.map(|count: usize| json!(count));

        let replay = replayed(&task);
        assert!(
            matches!(&replay.end, OfflineReplayEnd::Completed { final_page, .. }
                if final_page.as_deref() == Some("neutral/terminal")),
            "{member:?}: {:?}",
            replay.end
        );
        let [step] = replay.steps.as_slice() else {
            panic!("{member:?}: one step: {:?}", replay.steps);
        };
        let record = step.selection.as_deref().expect("the decision record");
        assert_eq!(record.selected, [CHOICE], "{member:?}");
        let answer = serde_json::to_value(step).expect("the step's JSON");
        assert_eq!(
            answer["selection"]["projection"]["candidates"]
                .as_array()
                .map(Vec::len),
            Some(candidates),
            "{member:?}: {answer}"
        );
        assert_eq!(
            answer.get("suppressed_instances"),
            expected.as_ref(),
            "{member:?}: {answer}"
        );

        let dry = dry_run_select(
            &task,
            "pick",
            &doubled(),
            (&snapshot, NOW),
            &task.default_run_values(),
            None,
        )
        .unwrap_or_else(|error| panic!("{member:?}: the dry run answers: {error}"));
        assert_eq!(dry.candidate_projection.candidates().len(), candidates);
        let answer = serde_json::to_value(&dry).expect("the dry run's JSON");
        assert_eq!(
            answer.get("suppressed_instances"),
            expected.as_ref(),
            "{member:?}: {answer}"
        );
    }
}
