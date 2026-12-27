// SPDX-License-Identifier: AGPL-3.0-only

//! The hand-back of a realtime takeover through this server (since 0.12.197;
//! `contracts/lab-two-entries.md` §9.3, "Taking an application over"; `apps/actinglab-mcp/MANUAL.md`):
//! the result of a call of `ac_handback`, whose row this process serves (`lab_ops::core_ops`) on a
//! connection of the call's own, on the runtime client's scripted Runtime (loopback, a temporary
//! state root) from a made-up install root. No child process, no device, no clock; the era 2025-11-25,
//! with `structuredContent`.
//!
//! - `hand_back_m1_ac_handback_answers_what_runs_out_and_the_ways_on`: a battle still on: no error,
//!   `structuredContent` with the member's `release` `running_out`, `run_out` and the Runtime's
//!   warning, the text the same line; a hand-over refused `package_changed`: an error whose
//!   `structuredContent` holds `note` and `next`, since the developer line goes to stderr alone; the
//!   instructions and the manual name `run_out` and how long a held device is asked again.

use crate::calls;
use crate::protocol::{Era, LegacyVersion};
use crate::tools::{self, Serving};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    ArtifactKind, ArtifactProducer, ArtifactRedactionState, FactScalar, FactValue,
    IdentifierIssuer, InstanceId, InstancePauseStage, InstancePauseState, LabOperationFrame,
    OriginModule, OwnerEpoch, ProjectedArtifactReference, REALTIME_HOLDS_FACT_KEY,
    RUNTIME_FACT_SCHEMA_VERSION, ReadonlyObservation, RealtimeControlAnswer, RealtimeFrame,
    RealtimeJudgement, RealtimeMode, RealtimePress, RealtimeProblem, RealtimeRunOut,
    RealtimeShortfall, RecognitionVerdict, RetentionClass, RuntimeCaptureBackend,
    RuntimeControlPlaneStatus, RuntimeErrorCode, RuntimeErrorProjection, RuntimeFactRecord,
    RuntimeFactScope, RuntimeFactSnapshot, RuntimeInstanceStatus, RuntimeOperation, RuntimeReceipt,
    RuntimeReceiptState, RuntimeRequest, RuntimeResult, SchedulingPauseMode, SchedulingPauseReason,
    TAKEOVER_RUNNING_OUT_PAUSE_REASON, TerminalEvent, config_instance_parameters_fact_key,
};
use actingcommand_lab_ops::core_ops::{self, Caller, Place};
use actingcommand_lab_ops::events::CursorBinding;
use actingcommand_lab_ops::front::{self, Connection, Front};
use actingcommand_lab_ops::table;
use actingcommand_runtime_client::RuntimeClient;
use actingcommand_runtime_client::test_support::{
    ScriptedAnswer, ScriptedConnection, ScriptedRuntime,
};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

/// The era these calls are answered in: 2025-11-25, with `structuredContent`.
const ERA: Era = Era::Legacy(LegacyVersion::V20251125);
/// The manual, as the repository holds it beside this program.
const MANUAL: &str = include_str!("../MANUAL.md");
const APPLICATION: &str = "neutral.a";
/// The Runtime's clock, the takeover's deadline and id, and the deadline the battle runs out by.
const NOW: u64 = 1_700_000_000_000;
const DEADLINE: u64 = 1_700_001_800_000;
const TAKEOVER: &str = "lab-takeover-1700001800000";
const RUN_OUT_UNTIL: u64 = 1_700_003_000_000;

fn reason(text: &str) -> SchedulingPauseReason {
    SchedulingPauseReason::new(text).expect("a pause reason")
}

/// The application under the takeover's hold, alone on its device.
fn taken_over(
    epoch: OwnerEpoch,
    id: InstanceId,
) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    move |request| {
        let instance = RuntimeInstanceStatus::new(APPLICATION, id, false, 0, false, false, false)
            .expect("instance status")
            .with_pause(Some(InstancePauseState {
                revision: 3,
                pause_reason: reason(TAKEOVER),
                since_unix_ms: NOW,
                stage: InstancePauseStage::Released,
                pause_mode: Some(SchedulingPauseMode::QuietOrLift),
                in_the_way: Vec::new(),
                expires_at_unix_ms: Some(DEADLINE),
            }))
            .expect("a paused instance's status");
        let status = RuntimeControlPlaneStatus::new(epoch, vec![instance]).expect("a status");
        ScriptedAnswer::completed(request, RuntimeResult::Status { status })
    }
}

/// The two facts the hand-back reads: the application's own configuration, which names no group, and
/// the row that declares its takeover realtime.
fn facts(id: InstanceId) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    move |request| {
        let RuntimeOperation::RuntimeFactSnapshot { key_prefixes } = request.operation() else {
            panic!("a read of the Runtime's facts: {:?}", request.operation());
        };
        let id_text = match json!(id) {
            Value::String(text) => text,
            other => panic!("an instance id is a string: {other}"),
        };
        let text = |value: &str| FactScalar::String(value.to_owned());
        let row = BTreeMap::from([
            ("instance_alias".to_owned(), text(APPLICATION)),
            ("hold_reason".to_owned(), text(TAKEOVER)),
            (
                "hold_due_unix_ms".to_owned(),
                FactScalar::TimestampMs(DEADLINE),
            ),
            ("mode".to_owned(), text("realtime")),
        ]);
        let record = |key: String, rows| RuntimeFactRecord {
            scope: RuntimeFactScope::Runtime,
            key,
            value: FactValue::RecordList(rows),
            observed_at_unix_ms: 1,
            source: OriginModule::Runtime,
            ttl_ms: None,
        };
        let snapshot = RuntimeFactSnapshot {
            schema_version: RUNTIME_FACT_SCHEMA_VERSION.to_owned(),
            ledger_position: 9,
            taken_at_unix_ms: 1,
            snapshot_id: 9,
            part: 1,
            parts: 1,
            records: vec![
                record(config_instance_parameters_fact_key(&id_text), Vec::new()),
                record(REALTIME_HOLDS_FACT_KEY.to_owned(), vec![row]),
            ],
        };
        ScriptedAnswer::completed(
            request,
            RuntimeResult::RuntimeFactSnapshot {
                snapshot,
                config_version: Some(4),
                records_total: key_prefixes.as_ref().map(|_| 2),
            },
        )
    }
}

/// One judged frame that showed no page.
fn frame() -> RealtimeFrame {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let artifact_id = *ids.mint_artifact_id().expect("artifact id").transport();
    let artifact_text = match json!(artifact_id) {
        Value::String(text) => text,
        other => panic!("an artifact id is a string: {other}"),
    };
    let sha256 = format!("sha256:{}", "0".repeat(64));
    let artifact = ProjectedArtifactReference {
        artifact_id,
        kind: ArtifactKind::CaptureFrame,
        run_id: None,
        frame_id: Some(*ids.mint_frame_id().expect("frame id").transport()),
        correlation_id: None,
        object_key: Some(format!("artifacts/{}/{artifact_text}.png", &sha256[7..9])),
        media_type: ArtifactKind::CaptureFrame.media_type(),
        byte_count: 13,
        sha256,
        created_at_unix_ms: NOW,
        producer: ArtifactProducer::CaptureStore,
        retention_class: RetentionClass::DebugFull,
        redaction_state: ArtifactRedactionState::NotRequired,
    };
    RealtimeFrame {
        frame: LabOperationFrame {
            observation: ReadonlyObservation::new(
                16,
                9,
                RecognitionVerdict::FrameDecoded,
                RuntimeCaptureBackend::NemuIpc,
                artifact,
            )
            .expect("a frame"),
            verified: TerminalEvent {
                sequence: 7,
                event_id: *ids.mint_event_id().expect("event id").transport(),
            },
            lease_valid_after_capture: true,
        },
        complete: true,
        pages: Vec::new(),
        at_ms: 0,
    }
}

/// A hand-over whose resume was pressed and not confirmed: completed, with the Runtime's warning.
fn handed_over(request: &RuntimeRequest) -> ScriptedAnswer {
    let answer = RealtimeControlAnswer {
        instance_alias: APPLICATION.to_owned(),
        mode: RealtimeMode::Realtime,
        declaration: None,
        judgement: Some(Box::new(RealtimeJudgement {
            press: RealtimePress::Resume,
            verdict: None,
            shortfall: Some(RealtimeShortfall::Unconfirmed { limit: None }),
            set_id: Some("field".to_owned()),
            operable_while_paused: Some(true),
            presses: 1,
            waited_ms: 300,
            captures: 1,
            frames: vec![frame()],
        })),
        resumed: None,
        ran_ms: None,
        agent_press: None,
        run_out: Some(RealtimeRunOut {
            pause_reason: reason(TAKEOVER_RUNNING_OUT_PAUSE_REASON),
            expires_at_unix_ms: RUN_OUT_UNTIL,
            instance_aliases: vec![APPLICATION.to_owned()],
            watched: true,
        }),
    };
    let warning = Outcome::relayed("realtime_hand_over_unresumed")
        .alias(APPLICATION)
        .due_at_unix_ms(RUN_OUT_UNTIL);
    let receipt =
        RuntimeReceipt::realtime_controlled(request, None, Box::new(answer), Some(warning))
            .expect("a completed receipt with its warning");
    ScriptedAnswer::Receipt(Box::new(receipt))
}

/// The refusal of a hand-over whose declaration's package changed.
fn package_changed(request: &RuntimeRequest) -> ScriptedAnswer {
    ScriptedAnswer::failed(
        request,
        RuntimeReceiptState::Denied,
        RuntimeErrorProjection::new(RuntimeErrorCode::PackageInvalid, false).with_receipt_values(
            Outcome::relayed("realtime_declaration_invalid")
                .realtime_problem(RealtimeProblem::PackageChanged),
        ),
    )
}

/// The `tools/call` result of `ac_handback` of the application and its takeover id, served as this
/// server serves it, from the install root `root` and the state root `state`.
fn called(root: &Path, state: &Path) -> Value {
    let table = table::operation_table().expect("the operation table this build embeds reads");
    let row = table.operation("handback").expect("the row handback");
    assert_eq!(tools::tool_name(row), "ac_handback");
    assert_eq!(tools::serving(row), Serving::Core, "served in this process");
    let mut params = Map::new();
    params.insert("instance".to_owned(), json!(APPLICATION));
    params.insert("takeover".to_owned(), json!(TAKEOVER));
    let client = RuntimeClient::connect(front::config(Front::Mcp, state)).expect("a connection");
    let place = || Place {
        state_root: Ok(state.to_path_buf()),
        root: Some(root.to_path_buf()),
    };
    let exit = core_ops::answer(
        row,
        &params,
        &Caller {
            place: &place,
            unlocated: "no state root",
            connection: Connection::Kept(&client),
            budget: None,
            cursor: CursorBinding::fresh(),
        },
    );
    calls::call_result(&exit, ERA)
}

#[test]
fn hand_back_m1_ac_handback_answers_what_runs_out_and_the_ways_on() {
    let folder = tempfile::tempdir().expect("tempdir");
    let (root, state) = (folder.path().join("install"), folder.path().join("state"));
    fs::create_dir_all(root.join("runtime")).expect("the runtime folder");
    fs::create_dir_all(&state).expect("the state root");
    let manifest = json!({
        "interfaces": {
            "schema_version": "actingcommand.component-interfaces.v1",
            "speaks": {"runtime-client": [18, 44]},
        },
    });
    fs::write(
        root.join("runtime").join("BUILD-MANIFEST.json"),
        manifest.to_string(),
    )
    .expect("a manifest");
    let id = *IdentifierIssuer::new()
        .expect("identifier issuer")
        .mint_instance_id()
        .expect("instance id")
        .transport();
    let runtime = ScriptedRuntime::start(&state, move |epoch| {
        let read = || {
            ScriptedConnection::new()
                .request(taken_over(epoch, id))
                .request(facts(id))
        };
        vec![
            read().request(handed_over),
            read().request(package_changed),
            // The status after the refusal: the takeover still holds the application.
            ScriptedConnection::new().request(taken_over(epoch, id)),
        ]
    });

    let runs_out = called(&root, &state);
    let refused = called(&root, &state);
    let record = runtime.finish();

    assert_eq!(runs_out["isError"], json!(false), "{runs_out}");
    let line = &runs_out["structuredContent"];
    assert_eq!(line["members"][0]["release"], "running_out", "{line}");
    assert_eq!(
        line["members"][0]["realtime"]["judgement"]["shortfall"]["kind"], "unconfirmed",
        "{line}"
    );
    assert_eq!(
        line["run_out"],
        json!({
            "pause_reason": "takeover.running_out",
            "expires_at_unix_ms": RUN_OUT_UNTIL,
            "instance_aliases": [APPLICATION],
            "watched": true,
        }),
        "{line}"
    );
    assert_eq!(
        line["warnings"][0]["outcome"]["code"], "realtime_hand_over_unresumed",
        "{line}"
    );
    let text = runs_out["content"][0]["text"]
        .as_str()
        .expect("a text beside it");
    assert_eq!(
        serde_json::from_str::<Value>(text).expect("the text is the line"),
        *line
    );

    assert_eq!(refused["isError"], json!(true), "{refused}");
    let line = &refused["structuredContent"];
    assert_eq!(
        line["outcome"]["code"], "realtime_declaration_invalid",
        "{line}"
    );
    assert_eq!(line["members"][0]["release"], "kept", "{line}");
    assert!(line["note"].is_string(), "{line}");
    let next = line["next"].as_object().expect("the ways on");
    assert_eq!(
        next.keys().map(String::as_str).collect::<Vec<_>>(),
        ["takeover_mode_realtime", "takeover_mode_normal", "handback"],
        "{line}"
    );

    assert!(
        record.unscripted.is_empty(),
        "a connection beyond the three"
    );
    for (text, what) in [
        (tools::INSTRUCTIONS, "the instructions"),
        (MANUAL, "the manual"),
    ] {
        assert!(text.contains("run_out"), "{what} name run_out");
        assert!(
            text.contains("asked again for up to 45 s"),
            "{what} say how long a hand-back may wait"
        );
        assert!(
            !text.contains("hand-back resumes nothing"),
            "{what} say what a hand-back does now"
        );
    }
}
