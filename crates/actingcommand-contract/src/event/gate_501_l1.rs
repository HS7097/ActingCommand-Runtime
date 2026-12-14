// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #501 L-1, ledger revision 14 (the coordinator's rulings of 12-14 on external execution,
// LD1, LD2, LD4, LD5 and H5; contracts/component-interfaces.md, the ledger row of revision 14):
// the optional members of an external step, shapes only, so no writer makes them. Every stored
// record is built from the contract's types, or is a record an existing writer makes with the new
// member added, and every spelling is the row's:
// - t1: a record a revision-13 writer writes (a native step's start and effect, a frame request,
//   an application intent) is spelled as revision 13 spelled it and reads back to the same bytes;
// - t2: each new member round-trips, spelled as the row names it, to the same bytes;
// - t3: a word outside `device_access`'s, `hash_check`'s or the probe `level`'s vocabulary, or an
//   unknown member of a new shape, does not decode;
// - t4: a runner not of the configuration's form, a handshake text out of its bounds or not
//   printable ASCII, and a probe summary that disagrees with itself are refused by the reader
//   (`invalid_task_semantic_payload`);
// - t5: `source_step_action_id` on any record other than a frame request or an application intent
//   is refused (`invalid_sanitized_payload`);
// - t6: the public projection keeps a step's tag and carries no program's result, its probe
//   summary with it.
// The probe summary (`external_result.probe`) is the coordinator's addition of 12-14: what an
// external step's information probe kept, absent on a native step and when the probe was off.

use super::sh1::{ids, read_back, refused, with, written};
use super::*;
use crate::codes::SanitizationCode;
use crate::{
    ExternalDeviceAccess, ExternalHandshake, ExternalHashCheck, ExternalProbeLevel,
    ExternalProbeSummary, ExternalProxyCounts, ExternalRunnerTag, ExternalStepOutput,
    ExternalStepResult,
};
use serde_json::{Value, json};

const STEP: u32 = 3;
const OPERATION: &str = "run_external";
const PAGE: &str = "neutral/map";

fn tag(runner: &str, device_access: ExternalDeviceAccess) -> ExternalRunnerTag {
    ExternalRunnerTag {
        runner: runner.to_owned(),
        device_access,
    }
}

fn step_started(external: Option<ExternalRunnerTag>) -> TaskSemanticFact {
    TaskSemanticFact::StepStarted {
        step_index: STEP,
        operation_label: OPERATION.to_owned(),
        from_page: PAGE.to_owned(),
        phase: None,
        external,
    }
}

fn effect_completed(external_result: Option<ExternalStepResult>) -> TaskSemanticFact {
    TaskSemanticFact::EffectCompleted {
        step_index: STEP,
        operation_label: OPERATION.to_owned(),
        external_result: external_result.map(Box::new),
    }
}

fn handshake() -> ExternalHandshake {
    ExternalHandshake {
        adapter_name: "neutral-adapter".to_owned(),
        adapter_version: "1.2.0".to_owned(),
        engine_version: "engine v5.4.0 (build 7)".to_owned(),
    }
}

fn result(
    output: Option<ExternalStepOutput>,
    proxy: Option<ExternalProxyCounts>,
) -> ExternalStepResult {
    ExternalStepResult {
        exit_code: 0,
        duration_ms: 152_000,
        output,
        handshake: handshake(),
        hash_check: ExternalHashCheck::Checked,
        proxy,
        probe: None,
    }
}

/// A probe at `level` that kept everything it received, with or without its events' attachment.
fn probe(
    level: ExternalProbeLevel,
    events_artifact_id: Option<crate::ArtifactId>,
) -> ExternalProbeSummary {
    ExternalProbeSummary {
        level,
        events: 240,
        event_bytes: 61_440,
        frames: 12,
        frame_bytes: 11_059_200,
        complete: true,
        dropped: 0,
        events_artifact_id,
    }
}

fn semantic(fact: TaskSemanticFact) -> Value {
    written(TaskPayloadDraft::semantic(fact, AuditInput::new()).into())
}

fn fact_of(stored: &Value) -> &Value {
    stored
        .pointer("/payload/data/fact")
        .expect("a semantic record's fact")
}

/// `stored` with the member at `pointer` (below the record) set to `value`.
fn set(mut stored: Value, pointer: &str, value: Value) -> Value {
    *stored
        .pointer_mut(pointer)
        .unwrap_or_else(|| panic!("the record holds {pointer}")) = value;
    stored
}

/// The record's text decodes, validates and encodes to the same text.
#[track_caller]
fn same_bytes(label: &str, stored: &Value) -> EventPayload {
    let text = serde_json::to_string(stored).expect("the record encodes");
    let payload: EventPayload = serde_json::from_str(&text)
        .unwrap_or_else(|error| panic!("{label}: the record decodes: {error}"));
    payload
        .validate()
        .unwrap_or_else(|error| panic!("{label}: the record validates: {error}"));
    assert_eq!(
        serde_json::to_string(&payload).expect("the record encodes again"),
        text,
        "{label}: the same bytes"
    );
    payload
}

/// A frame request and an application intent, as their writers write them.
fn step_scoped_records() -> [(&'static str, Value); 2] {
    [
        (
            "a frame request",
            written(
                CapturePayloadDraft::requested(EventAction::CaptureObserve, AuditInput::new())
                    .into(),
            ),
        ),
        (
            "an application intent",
            written(
                ApplicationPayloadDraft::intent(EventAction::ApplicationLaunch, AuditInput::new())
                    .into(),
            ),
        ),
    ]
}

/// The step a frame request's or an application intent's record names.
fn source_step(payload: &EventPayload) -> Option<crate::ActionId> {
    match payload {
        EventPayload::Capture(CapturePayload::Requested(observation))
        | EventPayload::Application(ApplicationPayload::Intent(observation)) => {
            observation.source_step_action_id()
        }
        other => panic!("not a frame request or an application intent: {other:?}"),
    }
}

// t1: what a revision-13 writer writes is spelled as revision 13 spelled it, holds no new member
// and reads back to the same bytes.
#[test]
fn l1_t1_a_revision_13_record_reads_back_to_the_same_bytes() {
    let started = semantic(step_started(None));
    assert_eq!(
        fact_of(&started),
        &json!({
            "kind": "step_started",
            "step_index": STEP,
            "operation_label": OPERATION,
            "from_page": PAGE,
        }),
        "a native step's start"
    );
    same_bytes("a native step's start", &started);
    let completed = semantic(effect_completed(None));
    assert_eq!(
        fact_of(&completed),
        &json!({
            "kind": "effect_completed",
            "step_index": STEP,
            "operation_label": OPERATION,
        }),
        "a native step's effect"
    );
    same_bytes("a native step's effect", &completed);
    for (label, stored) in step_scoped_records() {
        assert!(
            stored
                .pointer("/payload/data/source_step_action_id")
                .is_none(),
            "{label}: no step named"
        );
        let payload = same_bytes(label, &stored);
        assert_eq!(source_step(&payload), None, "{label}");
    }
}

// t2: each new member is spelled as the row names it, decodes to itself and reads back to the
// same bytes.
#[test]
fn l1_t2_each_new_member_round_trips_as_the_row_spells_it() {
    let ids = ids();
    for (label, external, expected) in [
        (
            "a lent step's tag",
            tag("runner_a", ExternalDeviceAccess::Lent),
            json!({"runner": "runner_a", "device_access": "lent"}),
        ),
        (
            "a proxied step's tag",
            tag("runner_9", ExternalDeviceAccess::Proxy),
            json!({"runner": "runner_9", "device_access": "proxy"}),
        ),
    ] {
        let stored = semantic(step_started(Some(external.clone())));
        assert_eq!(fact_of(&stored).get("external"), Some(&expected), "{label}");
        let payload = same_bytes(label, &stored);
        assert_eq!(payload.event_type(), EventType::TaskStepStarted, "{label}");
        let EventPayload::Task(TaskPayload::Semantic(read)) = &payload else {
            panic!("{label}: a semantic record");
        };
        assert!(
            matches!(
                read.fact(),
                TaskSemanticFact::StepStarted { external: Some(found), .. } if *found == external
            ),
            "{label}: {:?}",
            read.fact()
        );
    }

    let artifact_id = *ids.mint_artifact_id().expect("artifact id").transport();
    let whole = result(
        Some(ExternalStepOutput {
            artifact_id,
            truncated: true,
        }),
        Some(ExternalProxyCounts {
            captures: 412,
            inputs: 37,
        }),
    );
    let bare = ExternalStepResult {
        exit_code: 1,
        hash_check: ExternalHashCheck::Unchecked,
        ..result(None, None)
    };
    let events_artifact_id = *ids.mint_artifact_id().expect("artifact id").transport();
    let probed = ExternalStepResult {
        probe: Some(probe(ExternalProbeLevel::Frames, Some(events_artifact_id))),
        ..result(None, None)
    };
    let dropping = ExternalStepResult {
        probe: Some(ExternalProbeSummary {
            complete: false,
            dropped: 5,
            ..probe(ExternalProbeLevel::Events, None)
        }),
        ..result(None, None)
    };
    let spelled_handshake = json!({
        "adapter_name": "neutral-adapter",
        "adapter_version": "1.2.0",
        "engine_version": "engine v5.4.0 (build 7)",
    });
    for (label, external_result, expected) in [
        (
            "a result with a probe that kept everything",
            probed,
            json!({
                "exit_code": 0,
                "duration_ms": 152_000,
                "handshake": spelled_handshake.clone(),
                "hash_check": "checked",
                "probe": {
                    "level": "frames",
                    "events": 240,
                    "event_bytes": 61_440,
                    "frames": 12,
                    "frame_bytes": 11_059_200,
                    "complete": true,
                    "dropped": 0,
                    "events_artifact_id": events_artifact_id,
                },
            }),
        ),
        (
            "a result with a probe that dropped some, without its attachment",
            dropping,
            json!({
                "exit_code": 0,
                "duration_ms": 152_000,
                "handshake": spelled_handshake.clone(),
                "hash_check": "checked",
                "probe": {
                    "level": "events",
                    "events": 240,
                    "event_bytes": 61_440,
                    "frames": 12,
                    "frame_bytes": 11_059_200,
                    "complete": false,
                    "dropped": 5,
                },
            }),
        ),
        (
            "a whole result",
            whole,
            json!({
                "exit_code": 0,
                "duration_ms": 152_000,
                "output": {"artifact_id": artifact_id, "truncated": true},
                "handshake": spelled_handshake.clone(),
                "hash_check": "checked",
                "proxy": {"captures": 412, "inputs": 37},
            }),
        ),
        (
            "a result without output or proxy counts",
            bare,
            json!({
                "exit_code": 1,
                "duration_ms": 152_000,
                "handshake": spelled_handshake,
                "hash_check": "unchecked",
            }),
        ),
    ] {
        let stored = semantic(effect_completed(Some(external_result.clone())));
        assert_eq!(
            fact_of(&stored).get("external_result"),
            Some(&expected),
            "{label}"
        );
        let payload = same_bytes(label, &stored);
        assert_eq!(
            payload.event_type(),
            EventType::TaskEffectCompleted,
            "{label}"
        );
        let EventPayload::Task(TaskPayload::Semantic(read)) = &payload else {
            panic!("{label}: a semantic record");
        };
        assert!(
            matches!(
                read.fact(),
                TaskSemanticFact::EffectCompleted { external_result: Some(found), .. }
                    if **found == external_result
            ),
            "{label}: {:?}",
            read.fact()
        );
    }

    let step = *ids.mint_action_id().expect("action id").transport();
    for (label, stored) in step_scoped_records() {
        let stored = with(stored, "source_step_action_id", json!(step));
        let payload = read_back(&stored);
        assert_eq!(source_step(&payload), Some(step), "{label}");
        let encoded = serde_json::to_value(&payload).expect("the record encodes");
        assert_eq!(
            encoded.pointer("/payload/data/source_step_action_id"),
            Some(&json!(step)),
            "{label}"
        );
        same_bytes(label, &encoded);
    }
}

// t3: the closed vocabularies take no other word, and the new shapes no other member.
#[test]
fn l1_t3_a_word_or_member_outside_the_shapes_does_not_decode() {
    let started = semantic(step_started(Some(tag(
        "runner_a",
        ExternalDeviceAccess::Lent,
    ))));
    for word in ["remote", "Lent", "", "lent "] {
        let stored = set(
            started.clone(),
            "/payload/data/fact/external/device_access",
            json!(word),
        );
        assert!(
            serde_json::from_value::<EventPayload>(stored).is_err(),
            "device_access {word:?}"
        );
    }
    let mut extra = started;
    extra
        .pointer_mut("/payload/data/fact/external")
        .and_then(Value::as_object_mut)
        .expect("the tag")
        .insert("program".to_owned(), json!("neutral"));
    assert!(serde_json::from_value::<EventPayload>(extra).is_err());

    let completed = semantic(effect_completed(Some(result(None, None))));
    for word in ["verified", "Checked", "partial"] {
        let stored = set(
            completed.clone(),
            "/payload/data/fact/external_result/hash_check",
            json!(word),
        );
        assert!(
            serde_json::from_value::<EventPayload>(stored).is_err(),
            "hash_check {word:?}"
        );
    }
    let stored = set(
        completed,
        "/payload/data/fact/external_result/handshake",
        json!({
            "adapter_name": "neutral-adapter",
            "adapter_version": "1.2.0",
            "engine_version": "engine",
            "path": "neutral",
        }),
    );
    assert!(serde_json::from_value::<EventPayload>(stored).is_err());

    let probed = semantic(effect_completed(Some(ExternalStepResult {
        probe: Some(probe(ExternalProbeLevel::Events, None)),
        ..result(None, None)
    })));
    for word in ["all", "Events", "on"] {
        let stored = set(
            probed.clone(),
            "/payload/data/fact/external_result/probe/level",
            json!(word),
        );
        assert!(
            serde_json::from_value::<EventPayload>(stored).is_err(),
            "probe level {word:?}"
        );
    }
    let mut extra = probed;
    extra
        .pointer_mut("/payload/data/fact/external_result/probe")
        .and_then(Value::as_object_mut)
        .expect("the probe")
        .insert("frames_artifact_id".to_owned(), json!("neutral"));
    assert!(serde_json::from_value::<EventPayload>(extra).is_err());
}

// t4: the reader refuses a runner not of the configuration's form, a handshake text out of its
// bounds or not printable ASCII and a probe summary that disagrees with itself, and takes each
// bound itself.
#[test]
fn l1_t4_a_malformed_runner_handshake_text_or_probe_summary_is_refused() {
    let semantic_refusal = (
        SanitizationCode::InvalidTaskSemanticPayload.code(),
        "task_semantic_fact",
    );
    let started = semantic(step_started(Some(tag(
        "runner_a",
        ExternalDeviceAccess::Lent,
    ))));
    let long_runner = "a".repeat(33);
    for runner in [
        "",
        "Runner_a",
        "runner-a",
        "runner a",
        "runner.a",
        "r\u{fc}nner",
        long_runner.as_str(),
    ] {
        let error = refused(set(
            started.clone(),
            "/payload/data/fact/external/runner",
            json!(runner),
        ));
        assert_eq!(
            (error.code(), error.field()),
            semantic_refusal,
            "{runner:?}"
        );
        let error = tag(runner, ExternalDeviceAccess::Lent)
            .validate()
            .expect_err("the tag refuses its runner");
        assert_eq!(
            (error.code(), error.field()),
            (
                SanitizationCode::InvalidTaskSemanticPayload.code(),
                "external"
            ),
            "{runner:?}"
        );
    }
    for runner in ["a".repeat(32), "0".to_owned(), "runner_0_9".to_owned()] {
        read_back(&semantic(step_started(Some(tag(
            &runner,
            ExternalDeviceAccess::Proxy,
        )))));
    }

    let completed = semantic(effect_completed(Some(result(None, None))));
    let long_name = "n".repeat(65);
    let long_engine = "e".repeat(129);
    for (member, text) in [
        ("adapter_name", ""),
        ("adapter_name", long_name.as_str()),
        ("adapter_name", "adapter\tname"),
        ("adapter_version", "1.2\u{2011}0"),
        ("adapter_version", long_name.as_str()),
        ("engine_version", ""),
        ("engine_version", "engine\n"),
        ("engine_version", long_engine.as_str()),
    ] {
        let error = refused(set(
            completed.clone(),
            &format!("/payload/data/fact/external_result/handshake/{member}"),
            json!(text),
        ));
        assert_eq!(
            (error.code(), error.field()),
            semantic_refusal,
            "{member} {text:?}"
        );
    }
    let mut widest = result(None, None);
    widest.handshake = ExternalHandshake {
        adapter_name: "n".repeat(64),
        adapter_version: " ~".repeat(32),
        engine_version: "e".repeat(128),
    };
    read_back(&semantic(effect_completed(Some(widest))));
    let error = ExternalStepResult {
        handshake: ExternalHandshake {
            engine_version: String::new(),
            ..handshake()
        },
        ..result(None, None)
    }
    .validate()
    .expect_err("the result refuses an empty engine version");
    assert_eq!(
        (error.code(), error.field()),
        (
            SanitizationCode::InvalidTaskSemanticPayload.code(),
            "external_result"
        )
    );

    // The probe summary: complete exactly when nothing was dropped, and no more dropped than
    // received; `off` and a probe that dropped everything it received are taken.
    let probed = semantic(effect_completed(Some(ExternalStepResult {
        probe: Some(probe(ExternalProbeLevel::Frames, None)),
        ..result(None, None)
    })));
    for (label, complete, dropped) in [
        ("complete with drops", true, 3),
        ("incomplete without drops", false, 0),
        ("more dropped than received", false, 253),
    ] {
        let stored = set(
            probed.clone(),
            "/payload/data/fact/external_result/probe/complete",
            json!(complete),
        );
        let error = refused(set(
            stored,
            "/payload/data/fact/external_result/probe/dropped",
            json!(dropped),
        ));
        assert_eq!((error.code(), error.field()), semantic_refusal, "{label}");
    }
    for summary in [
        probe(ExternalProbeLevel::Off, None),
        ExternalProbeSummary {
            complete: false,
            dropped: 252,
            ..probe(ExternalProbeLevel::Frames, None)
        },
    ] {
        read_back(&semantic(effect_completed(Some(ExternalStepResult {
            probe: Some(summary),
            ..result(None, None)
        }))));
    }
    let error = ExternalStepResult {
        probe: Some(ExternalProbeSummary {
            dropped: 1,
            ..probe(ExternalProbeLevel::Events, None)
        }),
        ..result(None, None)
    }
    .validate()
    .expect_err("the result refuses a complete probe that dropped one");
    assert_eq!(
        (error.code(), error.field()),
        (
            SanitizationCode::InvalidTaskSemanticPayload.code(),
            "external_result"
        )
    );
}

// t5: only a frame request and an application intent name the step they were made for.
#[test]
fn l1_t5_a_source_step_on_any_other_record_is_refused() {
    let step = *ids().mint_action_id().expect("action id").transport();
    let others: [(&str, EventPayloadDraft); 3] = [
        (
            "a recognition request",
            RecognitionPayloadDraft::requested(EventAction::RecognitionObserve, AuditInput::new())
                .into(),
        ),
        (
            "an input's completion",
            InputPayloadDraft::completed(EventAction::RuntimeAction, AuditInput::new()).into(),
        ),
        (
            "a step's observation",
            TaskPayloadDraft::step_started(EventAction::RuntimeAction, AuditInput::new()).into(),
        ),
    ];
    for (label, draft) in others {
        let error = refused(with(written(draft), "source_step_action_id", json!(step)));
        assert_eq!(
            (error.code(), error.field()),
            (
                SanitizationCode::InvalidSanitizedPayload.code(),
                "source_step_action_id"
            ),
            "{label}"
        );
    }
}

// t6: a public page shows which runner did a step, and nothing of what its program left: an
// effect's projection with a result is byte for byte the projection without one.
#[test]
fn l1_t6_the_public_projection_keeps_the_tag_and_carries_no_result() {
    let started = read_back(&semantic(step_started(Some(tag(
        "runner_a",
        ExternalDeviceAccess::Lent,
    )))));
    let projected =
        serde_json::to_value(started.public_projection()).expect("the projection encodes");
    assert_eq!(
        projected.pointer("/payload/task_semantic_fact/external"),
        Some(&json!({"runner": "runner_a", "device_access": "lent"})),
        "{projected}"
    );
    let with_result = read_back(&semantic(effect_completed(Some(ExternalStepResult {
        probe: Some(probe(ExternalProbeLevel::Frames, None)),
        ..result(None, None)
    }))));
    let native = read_back(&semantic(effect_completed(None)));
    let projected =
        serde_json::to_string(&with_result.public_projection()).expect("the projection encodes");
    assert_eq!(
        projected,
        serde_json::to_string(&native.public_projection()).expect("the projection encodes")
    );
    assert!(!projected.contains("external_result"), "{projected}");
    assert!(!projected.contains("probe"), "{projected}");
}
