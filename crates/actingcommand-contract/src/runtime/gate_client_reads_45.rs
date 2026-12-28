// SPDX-License-Identifier: AGPL-3.0-only

// Four reads of a client (since 0.12.198, `runtime-client` 45; contracts/component-interfaces.md, the
// row of revision 45), on the wire: the request members `DisplayRuleView.frame_id` and
// `ScheduleExplanation.with_paused_tasks`, the answer members `frame_rotation` and `paused_tasks`,
// and `until_unix_ms` of a live view under `following_work`, a member of revision 34.
// - k1: a request that does not ask is byte for byte the one of revision 44; one that asks carries its
//   member and reads back; a rule view that states a rotation beside the frame it would be read from
//   is refused.
// - k2: an answer to a request that did not ask is read by a reader of revision 44, which refuses
//   unknown members; one with the new member is not, so it goes only to a client that asked. A live
//   view's status needs no asking: the entry that says a run's deadline is one a reader of 34 on takes.
// - k3: the paused tasks hold together in order, each pair once, with no more rows than the bound and
//   a total that is greater than the rows only where the bound cut them.
// Every value is made up; no Runtime, no clock.

use super::*;
use crate::{CaptureRotation, CaptureRotationObservation, CaptureRotationSource, DisplayMapKind};
use serde_json::{Value, json};

const ALIAS: &str = "neutral.instance";
const FRAME: &str = "frame_0000000000000001000000000000002a";

/// `ScheduleExplanation`'s answer as revision 44 declared it.
#[derive(Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct ExplanationOf44 {
    #[serde(default)]
    evaluated_at_unix_ms: Option<u64>,
    #[serde(default)]
    catalog_hash: Option<String>,
    instances: Vec<Value>,
}

/// `DisplayRuleView`'s answer as revision 44 declared it.
#[derive(Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct RuleViewOf44 {
    rule_source: String,
    #[serde(default)]
    map_kind: Option<String>,
    #[serde(default)]
    unresolved: Option<Value>,
}

fn turned() -> CaptureRotationObservation {
    CaptureRotationObservation::Observed {
        rotation: CaptureRotation::R90,
        source: CaptureRotationSource::DumpsysDisplayOrientation,
    }
}

fn rule_view(
    rotation: Option<CaptureRotationObservation>,
    frame_id: Option<FrameId>,
) -> RuntimeOperation {
    RuntimeOperation::DisplayRuleView {
        instance_alias: ALIAS.to_owned(),
        game: "neutral".to_owned(),
        frame_width: 1600,
        frame_height: 720,
        base_width: None,
        base_height: None,
        rotation,
        frame_id,
    }
}

fn explanation(with_paused_tasks: bool) -> RuntimeOperation {
    RuntimeOperation::ScheduleExplanation {
        instance: None,
        candidates: true,
        with_paused_tasks,
    }
}

fn paused(instance_alias: &str, task_id: &str) -> SchedulePausedTask {
    SchedulePausedTask {
        instance_alias: instance_alias.to_owned(),
        task_id: task_id.to_owned(),
        in_catalog: false,
        decision_id: "decision-1".to_owned(),
        pause_cause: Some("repeated_failure".to_owned()),
        failure_code: None,
        since_unix_ms: Some(10),
    }
}

fn answer(paused_tasks: Option<SchedulePausedTasks>) -> RuntimeScheduleExplanation {
    RuntimeScheduleExplanation {
        evaluated_at_unix_ms: None,
        catalog_hash: None,
        instances: Vec::new(),
        paused_tasks,
    }
}

#[test]
fn client_reads_k1_a_request_that_does_not_ask_is_revision_44s_and_one_that_does_reads_back() {
    let frame_id = FrameId::from_text(FRAME).expect("a frame's identity");
    for (operation, bytes) in [
        (
            explanation(false),
            r#"{"operation":"schedule_explanation","candidates":true}"#,
        ),
        (
            rule_view(None, None),
            r#"{"operation":"display_rule_view","instance_alias":"neutral.instance","game":"neutral","frame_width":1600,"frame_height":720}"#,
        ),
    ] {
        let wire = serde_json::to_string(&operation).expect("the request's text");
        assert_eq!(wire, bytes);
        let read: RuntimeOperation = serde_json::from_str(bytes).expect("revision 44's request");
        assert!(read == operation, "{bytes}");
    }
    for (operation, member, value) in [
        (explanation(true), "with_paused_tasks", json!(true)),
        (rule_view(None, Some(frame_id)), "frame_id", json!(FRAME)),
    ] {
        operation.validate().expect("a request that asks");
        let wire = serde_json::to_value(&operation).expect("JSON");
        assert_eq!(wire.get(member), Some(&value), "{wire}");
        let read: RuntimeOperation = serde_json::from_value(wire).expect("it reads back");
        assert!(read == operation, "{member}");
    }

    rule_view(Some(turned()), None)
        .validate()
        .expect("a stated rotation");
    assert!(
        rule_view(Some(turned()), Some(frame_id))
            .validate()
            .is_err(),
        "a rotation beside the frame it would be read from"
    );
}

#[test]
fn client_reads_k2_a_reader_of_44_takes_every_answer_it_did_not_ask_more_of() {
    let view = DisplayRuleView {
        rule_source: DisplayRuleSource::Instance,
        map_kind: Some(DisplayMapKind::Scale),
        unresolved: None,
        frame_rotation: None,
    };
    let wire = serde_json::to_value(&view).expect("JSON");
    let read: RuleViewOf44 = serde_json::from_value(wire).expect("revision 44 reads it");
    assert_eq!(read.map_kind.as_deref(), Some("scale"));
    let asked = DisplayRuleView {
        frame_rotation: Some(turned()),
        ..view
    };
    assert!(asked.is_well_formed());
    let wire = serde_json::to_value(&asked).expect("JSON");
    assert!(serde_json::from_value::<RuleViewOf44>(wire.clone()).is_err());
    let read: DisplayRuleView = serde_json::from_value(wire).expect("it reads back");
    assert_eq!(read, asked);

    let wire = serde_json::to_value(answer(None)).expect("JSON");
    let read: ExplanationOf44 = serde_json::from_value(wire).expect("revision 44 reads it");
    assert!(read.instances.is_empty());
    let asked = answer(Some(SchedulePausedTasks {
        tasks: vec![paused(ALIAS, "daily")],
        tasks_total: 1,
    }));
    asked.validate().expect("it holds together");
    let wire = serde_json::to_value(&asked).expect("JSON");
    assert_eq!(
        wire.get("paused_tasks"),
        Some(&json!({
            "tasks": [{
                "instance_alias": ALIAS,
                "task_id": "daily",
                "in_catalog": false,
                "decision_id": "decision-1",
                "pause_cause": "repeated_failure",
                "since_unix_ms": 10
            }],
            "tasks_total": 1
        })),
        "a row says `in_catalog` when it is false too"
    );
    let mut unsaid = wire["paused_tasks"]["tasks"][0].clone();
    unsaid
        .as_object_mut()
        .expect("a row")
        .remove("in_catalog")
        .expect("the member");
    assert!(
        serde_json::from_value::<SchedulePausedTask>(unsaid).is_err(),
        "a row that does not say it"
    );
    assert!(serde_json::from_value::<ExplanationOf44>(wire.clone()).is_err());
    let read: RuntimeScheduleExplanation = serde_json::from_value(wire).expect("it reads back");
    assert_eq!(read, asked);

    let entry = json!({
        "view_id": 7,
        "instance_alias": ALIAS,
        "state": "following_work",
        "until_unix_ms": 60_000,
        "fps_cap": 1,
        "fps_cap_reason": "work_cadence",
        "frames_delivered": 3,
        "frames_dropped": 0
    });
    let read: LiveViewStatusEntry = serde_json::from_value(entry).expect("a view's entry");
    assert!(read.is_well_formed(), "{read:?}");
    assert_eq!(read.until_unix_ms, Some(60_000));
}

#[test]
fn client_reads_k3_the_paused_tasks_are_in_order_and_cut_by_their_bound_alone() {
    let bound = MAX_SCHEDULE_EXPLANATION_PAUSED_TASKS;
    let many = |count: usize| {
        (0..count)
            .map(|index| paused(ALIAS, &format!("task_{index:04}")))
            .collect::<Vec<_>>()
    };
    let total = |count: usize| u32::try_from(count).expect("a count");
    for (case, tasks, tasks_total, holds) in [
        ("none", Vec::new(), 0, true),
        (
            "two applications",
            vec![paused("neutral.a", "weekly"), paused("neutral.b", "daily")],
            2,
            true,
        ),
        ("cut at the bound", many(bound), total(bound) + 9, true),
        (
            "out of order",
            vec![paused("neutral.b", "daily"), paused("neutral.a", "weekly")],
            2,
            false,
        ),
        (
            "a pair twice",
            vec![paused(ALIAS, "daily"), paused(ALIAS, "daily")],
            2,
            false,
        ),
        ("fewer counted than listed", many(2), 1, false),
        ("cut below the bound", many(2), 3, false),
        (
            "more than the bound",
            many(bound + 1),
            total(bound + 1),
            false,
        ),
    ] {
        let answered = answer(Some(SchedulePausedTasks { tasks, tasks_total }));
        assert_eq!(answered.validate().is_ok(), holds, "{case}");
    }
}
