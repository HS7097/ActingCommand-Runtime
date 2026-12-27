// SPDX-License-Identifier: AGPL-3.0-only

// #517 TAKEOVER (0.12.170; the coordinator's work order of 12-16; contracts/lab-two-entries.md
// §9.3, "Taking an application over"): the rows `takeover` and `handback`, served by the CLI
// module's code (`lab_ops::core_ops`) on the runtime client's scripted Runtime (loopback, a
// temporary state root). Each scripted status carries the moment the Runtime's clock sampled it,
// as the Runtime's status does: a later status is the clock moved on. The facts read answers each
// application's own `config.parameters.instance.<instance id>` (Workflow #515 INSTANCE-FACTS) with
// the device group row of the configuration in effect. The
// Runtime's own lift of a hold at its deadline is PAUSE-EXPIRY's and tested there (runtime-host,
// `gate_pause_expiry`); here the requests carry the deadline, and a status sampled at it shows the
// holds gone. Every request frame of every connection is written down in order. No device, no
// clock read, no sleep; made-up aliases. Fix round 1: every takeover has its own takeover id,
// `lab-takeover-<deadline>`, the reason of its pauses, which its answer gives and `handback
// --takeover` takes.
// - t1: two members of one device, neither paused, beside an application of another device:
//   `takeover` (no `minutes`: 30) reads the status and the facts, then holds each member, the
//   one named first, with its takeover id, `quiet_or_lift`, the 300000 ms drain and one deadline
//   30 minutes after the status's sample, and answers the id; the other device is not touched. A
//   `handback` with the id whose status is sampled at the deadline finds no hold and answers both
//   `already_gone`, sending no resume.
// - t2: a person's pause on the second member is borrowed (nothing sent for it, its reason
//   answered); the hand-back resumes the first member's hold by the epoch and the revision the
//   status shows, and leaves the person's pause as it is.
// - t3: another party's hold with a deadline on the second member refuses the whole takeover
//   (`scheduling_pause_held_until_deadline`, its reason, its deadline and the member), after the
//   status and facts reads only.
// - t4: the second member's hold is denied: the call fails with that refusal, names the takeover
//   id and resumes the first member's hold it made, by the pause the status shows; the second,
//   denied, is not asked; `released` names the first.
// - t5: a second `takeover --minutes 60` of a device the takeover still holds is refused as any
//   hold with a deadline is, its own takeover id the refusal's reason, nothing sent (no renewal);
//   a `handback` after a person's pause took the second member's place resumes the first only,
//   and never the takeover's hold of another device.
// - t6: a `handback` of an application alone on its device (no group row) after its hold ended at
//   the deadline, after a person's pause took its place, and with its resume denied because the
//   pause changed after the read (a status read after the denial shows it gone): `already_gone`
//   each time, exit 0.
// - t7: `minutes` 1 and 241 are out of range (2 to 240), "thirty" and -5 are no whole number, each
//   refused before the Runtime is reached (none listens); 2, 240 and the default 30 each give the
//   deadline that many minutes after the status's sample, and the takeover id of that deadline.
// - t8: two takeover ids are their own: a second agent's takeover of a device the first holds is
//   refused, naming the first's id, and its hand-back with an id of its own making releases
//   nothing of the first's.
// - t9: after the first takeover ended at its deadline a second one holds the device; the first's
//   late hand-back answers `already_gone` and sends nothing, and the second's then releases both
//   its holds.
// - t10: the undo after a hold that failed in a stage (its pause may still stand) releases that
//   member too; a release refused there is `kept`, and the failure names the takeover id.
// - t11: a pause whose reason merely begins with `lab-takeover-`, without a deadline, is borrowed:
//   a hand-back given that reason as a takeover id releases nothing (its deadline is no deadline),
//   and the takeover's own hand-back leaves it.
// - t12: `handback` without `--takeover`, or with text that is no takeover id, is refused before
//   the Runtime is reached (none listens).
// - t13 (Workflow #513 hot slice 5, since 0.12.198): an application a running Runtime removed during
//   the takeover is handed back as gone, no failure: named, removed before the first read, its device
//   told by the takeover's holds and the others released; another member removed between the reads and
//   its resume, which the Runtime then does not know; named with nothing held any more. Only where the
//   id's holds are on two devices is the unknown name refused, nothing sent.

use super::*;
use crate::cli_module::{self, words};
use actingcommand_contract::outcome::Code;
use actingcommand_contract::{
    ConfigParameterSource, FactScalar, FactValue, InstancePauseStage, InstancePauseState,
    OriginModule, OwnerEpoch, RUNTIME_FACT_SCHEMA_VERSION, RuntimeControlPlaneStatus,
    RuntimeErrorCode, RuntimeErrorProjection, RuntimeFactRecord, RuntimeFactScope,
    RuntimeFactSnapshot, RuntimeInstanceStatus, RuntimeOperation, RuntimeReceiptState,
    RuntimeRequest, RuntimeResult, RuntimeStateSource, SchedulingDrainSummary,
    SchedulingPauseExpectation, SchedulingPauseMode, SchedulingPauseReason, SchedulingPauseScope,
    SchedulingResumeCaptureCheck, SchedulingResumeSelfCheck, SchedulingResumeTouchCheck,
    config_instance_parameters_fact_key,
};
use actingcommand_lab_ops::core_ops::{self, Caller};
use actingcommand_lab_ops::front::{Connection, Front};
use actingcommand_lab_ops::initiator::Initiator;
use actingcommand_lab_ops::table::Operation;
use actingcommand_runtime_client::test_support::{
    ScriptedAnswer, ScriptedConnection, ScriptedConnectionRecord, ScriptedRuntime,
};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// Two applications of one device, and one of another.
const A: &str = "neutral.a";
const B: &str = "neutral.b";
const ELSEWHERE: &str = "neutral.c";
const GROUP: &str = "device.one";
const OTHER_GROUP: &str = "device.two";
/// The beginning of every takeover id, a person's pause's reason and another party's hold with a
/// deadline.
const TAKEOVER_PREFIX: &str = "lab-takeover-";
const PERSON: &str = "operator";
const AGENT_HOLD: &str = "agent.hold";
/// The Runtime's clock when it sampled the first status.
const NOW: u64 = 1_700_000_000_000;
const MINUTE: u64 = 60_000;
/// The `pause` row's drain, a recording's hold's and a takeover's.
const DRAIN_MS: u64 = 300_000;
/// The requests of every connection's handshake.
const HANDSHAKE: [&str; 2] = ["health", "bind_channel"];
const STATUS: &str = "status";
const FACTS: &str = "runtime_fact_snapshot";
const PAUSE: &str = "pause_scheduling";
const RESUME: &str = "resume_scheduling";

/// One tool's hold a connection asked for: its application, reason, drain, mode and deadline.
type HoldAsked = (String, String, u64, SchedulingPauseMode, Option<u64>);

/// One application of the scripted Runtime: its alias, its registry id and the device group its
/// configuration row names (none: no row).
#[derive(Clone, Copy)]
struct App {
    alias: &'static str,
    id: InstanceId,
    group: Option<&'static str>,
}

impl App {
    fn new(alias: &'static str, group: Option<&'static str>) -> Self {
        let id = *IdentifierIssuer::new()
            .expect("identifier issuer")
            .mint_instance_id()
            .expect("instance id")
            .transport();
        Self { alias, id, group }
    }

    /// Its registry id as its configuration keys name it.
    fn id_text(&self) -> String {
        match json!(self.id) {
            Value::String(text) => text,
            other => panic!("an instance id is a string: {other}"),
        }
    }

    /// Its status, holding `pause` when given.
    fn status(&self, pause: Option<InstancePauseState>) -> RuntimeInstanceStatus {
        RuntimeInstanceStatus::new(self.alias, self.id, false, 0, false, false, false)
            .expect("instance status")
            .with_pause(pause)
            .expect("a paused instance's status")
    }
}

fn reason(text: &str) -> SchedulingPauseReason {
    SchedulingPauseReason::new(text).expect("a pause reason")
}

/// The takeover id of the takeover whose deadline is `deadline`.
fn id_of(deadline: u64) -> String {
    format!("{TAKEOVER_PREFIX}{deadline}")
}

/// A takeover's hold at `revision` in `stage`, until `deadline`, under that deadline's takeover id.
fn takeover_hold_in(
    revision: u64,
    deadline: u64,
    stage: InstancePauseStage,
) -> Option<InstancePauseState> {
    Some(InstancePauseState {
        revision,
        pause_reason: reason(&id_of(deadline)),
        since_unix_ms: NOW,
        stage,
        pause_mode: Some(SchedulingPauseMode::QuietOrLift),
        in_the_way: Vec::new(),
        expires_at_unix_ms: Some(deadline),
    })
}

/// A takeover's hold at `revision`, released, until `deadline`.
fn takeover_hold(revision: u64, deadline: u64) -> Option<InstancePauseState> {
    takeover_hold_in(revision, deadline, InstancePauseStage::Released)
}

/// A pause without a deadline at `revision`, its reason `text`: a person's.
fn standing_pause(revision: u64, text: &str) -> Option<InstancePauseState> {
    Some(InstancePauseState {
        revision,
        pause_reason: reason(text),
        since_unix_ms: NOW,
        stage: InstancePauseStage::Released,
        pause_mode: Some(SchedulingPauseMode::Stand),
        in_the_way: Vec::new(),
        expires_at_unix_ms: None,
    })
}

/// A person's pause at `revision`, which has no deadline.
fn persons_pause(revision: u64) -> Option<InstancePauseState> {
    standing_pause(revision, PERSON)
}

/// Another party's hold at `revision` that ends by itself at `deadline`.
fn agents_hold(revision: u64, deadline: u64) -> Option<InstancePauseState> {
    Some(InstancePauseState {
        revision,
        pause_reason: reason(AGENT_HOLD),
        since_unix_ms: NOW,
        stage: InstancePauseStage::Released,
        pause_mode: Some(SchedulingPauseMode::QuietOrLift),
        in_the_way: Vec::new(),
        expires_at_unix_ms: Some(deadline),
    })
}

/// The answer to a `Status`: `instances` in `owner_epoch`, sampled by the Runtime's clock at `at`.
fn status_at(
    owner_epoch: OwnerEpoch,
    at: u64,
    instances: Vec<RuntimeInstanceStatus>,
) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    move |request| {
        let status = RuntimeControlPlaneStatus::new(owner_epoch, instances)
            .expect("scripted status")
            .with_source(RuntimeStateSource {
                instance_facts: None,
                runtime_facts: None,
                ledger_committed_head: 1,
                sampled_started_at_unix_ms: at,
                sampled_completed_at_unix_ms: at,
            })
            .expect("the status's sample");
        ScriptedAnswer::completed(request, RuntimeResult::Status { status })
    }
}

/// The answer to a read of the Runtime's facts: for each of `apps` its own
/// `config.parameters.instance.<instance id>` (Workflow #515 INSTANCE-FACTS), holding its
/// `instance.<instance id>.device_group` row when it names a group and no row otherwise, by prefix
/// or whole as asked.
fn configuration(
    apps: Vec<App>,
) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    move |request| {
        let RuntimeOperation::RuntimeFactSnapshot { key_prefixes } = request.operation() else {
            panic!("a read of the Runtime's facts: {:?}", request.operation());
        };
        let records = apps
            .iter()
            .map(|app| {
                let rows = app
                    .group
                    .map(|group| {
                        BTreeMap::from([
                            (
                                "key".to_owned(),
                                FactScalar::String(format!(
                                    "instance.{}.device_group",
                                    app.id_text()
                                )),
                            ),
                            ("value".to_owned(), FactScalar::String(group.to_owned())),
                            (
                                "source".to_owned(),
                                FactScalar::String(
                                    ConfigParameterSource::Explicit.as_str().to_owned(),
                                ),
                            ),
                            ("settable".to_owned(), FactScalar::Boolean(false)),
                        ])
                    })
                    .into_iter()
                    .collect();
                RuntimeFactRecord {
                    scope: RuntimeFactScope::Runtime,
                    key: config_instance_parameters_fact_key(&app.id_text()),
                    value: FactValue::RecordList(rows),
                    observed_at_unix_ms: 1,
                    source: OriginModule::Runtime,
                    ttl_ms: None,
                }
            })
            .collect::<Vec<_>>();
        let total = u32::try_from(records.len()).expect("a few records");
        let snapshot = RuntimeFactSnapshot {
            schema_version: RUNTIME_FACT_SCHEMA_VERSION.to_owned(),
            ledger_position: 9,
            taken_at_unix_ms: 1,
            snapshot_id: 9,
            part: 1,
            parts: 1,
            records,
        };
        ScriptedAnswer::completed(
            request,
            RuntimeResult::RuntimeFactSnapshot {
                snapshot,
                config_version: Some(4),
                records_total: key_prefixes.as_ref().map(|_| total),
            },
        )
    }
}

/// The answer to a tool's hold: held at `revision`, nothing drained, quiet.
fn paused_at(revision: u64) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    move |request| {
        let RuntimeOperation::PauseScheduling { scope, .. } = request.operation() else {
            panic!("a pause: {:?}", request.operation());
        };
        ScriptedAnswer::completed(
            request,
            RuntimeResult::SchedulingPaused {
                scope: scope.clone(),
                revision,
                drained: Some(SchedulingDrainSummary {
                    finished: 0,
                    cancelled: 0,
                }),
            },
        )
    }
}

/// The answer to a resume: resumed, its self-check passed.
fn resumed(request: &RuntimeRequest) -> ScriptedAnswer {
    let RuntimeOperation::ResumeScheduling { scope, .. } = request.operation() else {
        panic!("a resume: {:?}", request.operation());
    };
    ScriptedAnswer::completed(
        request,
        RuntimeResult::SchedulingResumed {
            scope: scope.clone(),
            revision: 9,
            selfcheck: Some(SchedulingResumeSelfCheck {
                capture: SchedulingResumeCaptureCheck {
                    ok: true,
                    width: Some(16),
                    height: Some(9),
                    capture_backend: Some("adb_screencap".to_owned()),
                },
                touch: SchedulingResumeTouchCheck {
                    ok: true,
                    backend: Some("adb_shell_input".to_owned()),
                    max_x: Some(16),
                    max_y: Some(9),
                    invasive: false,
                },
                failure_code: None,
            }),
        },
    )
}

/// The Runtime's refusal of a request with its own `code` (Denied, `invalid_request`).
fn denied(code: &'static str) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    move |request| {
        ScriptedAnswer::failed(
            request,
            RuntimeReceiptState::Denied,
            RuntimeErrorProjection::new(RuntimeErrorCode::InvalidRequest, false)
                .receipt_outcome(Some(Code::relayed(code).expect("a registered code")), None),
        )
    }
}

/// A failure of a stage of a pause, as the Runtime answers one: `Failed`, its own `code` on top,
/// `runtime_unavailable` the receipt's Runtime error code. Whether the pause stands the status
/// tells.
fn failed_in_a_stage(
    code: &'static str,
) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    move |request| {
        ScriptedAnswer::failed(
            request,
            RuntimeReceiptState::Failed,
            RuntimeErrorProjection::new(RuntimeErrorCode::RuntimeUnavailable, false)
                .receipt_outcome(Some(Code::relayed(code).expect("a registered code")), None),
        )
    }
}

/// The line `row` answers for `params`, served as the CLI module serves it on a connection of its
/// own, and its exit code.
fn served(operation: &Operation, params: &Map<String, Value>) -> (u8, Value) {
    let exit = core_ops::answer(
        operation,
        params,
        &Caller {
            connection: Connection::Connect(Front::Actinglab(Initiator::LabCli)),
            ..cli_module::core_ops::caller()
        },
    );
    let line = exit.line.expect("the row's line");
    (exit.code, line)
}

/// The line the command line `words` answers, and its exit code.
fn answered(line_words: &[&str]) -> (u8, Value) {
    let table = cli_module::table().expect("the operation table");
    let line = line_words
        .iter()
        .map(|word| (*word).to_owned())
        .collect::<Vec<_>>();
    let call = words::parse(table, &line)
        .unwrap_or_else(|outcome| panic!("{line:?} is read: {outcome:?}"));
    let operation = table.operation(&call.name).expect("the call's row");
    served(operation, &call.params)
}

/// The line `handback <alias> --takeover <id>` answers, and its exit code.
fn handed_back(alias: &str, id: &str) -> (u8, Value) {
    answered(&["handback", alias, "--takeover", id])
}

/// The operation of each request a connection received, as the wire spells it.
fn operations(record: &ScriptedConnectionRecord) -> Vec<String> {
    record
        .requests
        .iter()
        .map(|request| {
            json!(request.operation())["operation"]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        })
        .collect()
}

/// The handshake, then `then`.
fn wire(then: &[&str]) -> Vec<String> {
    HANDSHAKE
        .iter()
        .chain(then)
        .map(|operation| (*operation).to_owned())
        .collect()
}

/// Every tool's hold a connection asked for, in order.
fn holds_asked(record: &ScriptedConnectionRecord) -> Vec<HoldAsked> {
    record
        .requests
        .iter()
        .filter_map(|request| match request.operation() {
            RuntimeOperation::PauseScheduling {
                scope: SchedulingPauseScope::Instance { instance_alias },
                pause_reason,
                drain_timeout_ms,
                pause_mode,
                expires_at_unix_ms,
                ..
            } => Some((
                instance_alias.clone(),
                pause_reason.as_str().to_owned(),
                *drain_timeout_ms,
                *pause_mode,
                *expires_at_unix_ms,
            )),
            _ => None,
        })
        .collect()
}

/// The takeover's hold of `alias` until `deadline`, as a connection asks for it: that deadline's
/// takeover id its reason.
fn hold_of(alias: &str, deadline: u64) -> HoldAsked {
    (
        alias.to_owned(),
        id_of(deadline),
        DRAIN_MS,
        SchedulingPauseMode::QuietOrLift,
        Some(deadline),
    )
}

/// Every resume a connection asked for: its application and the pause it expected.
fn resumes_asked(
    record: &ScriptedConnectionRecord,
) -> Vec<(SchedulingPauseScope, Option<SchedulingPauseExpectation>)> {
    record
        .requests
        .iter()
        .filter_map(|request| match request.operation() {
            RuntimeOperation::ResumeScheduling {
                scope, expected, ..
            } => Some((scope.clone(), *expected)),
            _ => None,
        })
        .collect()
}

fn instance_scope(alias: &str) -> SchedulingPauseScope {
    SchedulingPauseScope::Instance {
        instance_alias: alias.to_owned(),
    }
}

/// The resume of `alias` expecting the pause at `revision` in `owner_epoch`.
fn resume_of(
    alias: &str,
    owner_epoch: OwnerEpoch,
    revision: u64,
) -> (SchedulingPauseScope, Option<SchedulingPauseExpectation>) {
    (
        instance_scope(alias),
        Some(SchedulingPauseExpectation {
            owner_epoch,
            revision,
        }),
    )
}

/// A temporary state root the CLI module's code reaches, and the guard of its variable.
fn state_root() -> (TempDir, PathBuf, RuntimeStateEnvGuard) {
    let temp = TempDir::new().expect("tempdir");
    let state = temp.path().join("state");
    fs::create_dir_all(&state).expect("the state root");
    let guard = use_runtime_state_root(&state);
    (temp, state, guard)
}

/// A takeover's row in the answer: held now, at `revision`, until `deadline`.
fn held(alias: &str, hold: &str, revision: u64, deadline: u64) -> Value {
    json!({"alias": alias, "hold": hold, "revision": revision, "expires_at_unix_ms": deadline})
}

/// A hand-back's row of a member it released nothing of, another pause `shown` standing there.
fn gone(alias: &str, shown: &str) -> Value {
    json!({"alias": alias, "release": "already_gone", "pause_reason": shown})
}

/// The refusal a hold with a deadline gives a takeover: `pause_reason` its reason, `due_at_unix_ms`
/// its deadline, `alias` the member; nothing beside the outcome.
fn assert_held_until(refused: &Value, shown: &str, deadline: u64, alias: &str) {
    let outcome = &refused["outcome"];
    assert_eq!(
        outcome["code"], "scheduling_pause_held_until_deadline",
        "{refused}"
    );
    assert_eq!(outcome["values"]["pause_reason"], shown, "{refused}");
    assert_eq!(
        outcome["values"]["due_at_unix_ms"],
        json!(deadline),
        "{refused}"
    );
    assert_eq!(outcome["values"]["alias"], alias, "{refused}");
    assert_eq!(
        refused.as_object().map(|members| members.len()),
        Some(1),
        "the refusal alone: nothing was held: {refused}"
    );
}

#[test]
fn takeover_517_t1_every_free_member_is_held_until_one_deadline_and_gone_after_it() {
    let _guard = env_lock();
    let (_temp, state, _state_root) = state_root();
    let (a, b, c) = (
        App::new(A, Some(GROUP)),
        App::new(B, Some(GROUP)),
        App::new(ELSEWHERE, Some(OTHER_GROUP)),
    );
    let deadline = NOW + 30 * MINUTE;
    let runtime = ScriptedRuntime::start(&state, move |epoch| {
        let free = || vec![a.status(None), b.status(None), c.status(None)];
        vec![
            ScriptedConnection::new()
                .request(status_at(epoch, NOW, free()))
                .request(configuration(vec![a, b, c]))
                .request(paused_at(3))
                .request(paused_at(4)),
            // The clock at the deadline: the Runtime lifted both holds by itself.
            ScriptedConnection::new()
                .request(status_at(epoch, deadline, free()))
                .request(configuration(vec![a, b, c]))
                .request(status_at(epoch, deadline, free()))
                .request(status_at(epoch, deadline, free())),
        ]
    });

    let (code, taken) = answered(&["takeover", A]);
    let (handed_code, handed) = handed_back(A, &id_of(deadline));
    let record = runtime.finish();

    assert_eq!(code, 0, "{taken}");
    assert_eq!(
        taken["outcome"]["code"], "lab_operation_completed",
        "{taken}"
    );
    assert_eq!(taken["instance"], A, "{taken}");
    assert_eq!(taken["takeover"], id_of(deadline), "{taken}");
    assert_eq!(taken["expires_at_unix_ms"], json!(deadline), "{taken}");
    assert_eq!(
        taken["members"],
        json!([held(A, "taken", 3, deadline), held(B, "taken", 4, deadline)]),
        "{taken}"
    );
    assert!(record.unscripted.is_empty(), "a connection beyond the two");
    let [takeover, handback] = &record.connections[..] else {
        panic!("two connections");
    };
    assert_eq!(operations(takeover), wire(&[STATUS, FACTS, PAUSE, PAUSE]));
    assert_eq!(
        holds_asked(takeover),
        [hold_of(A, deadline), hold_of(B, deadline)],
        "each member, the one named first, until one deadline; the other device untouched"
    );

    assert_eq!(handed_code, 0, "{handed}");
    assert_eq!(handed["outcome"]["code"], "lab_operation_completed");
    assert_eq!(
        handed["members"],
        json!([
            {"alias": A, "release": "already_gone"},
            {"alias": B, "release": "already_gone"}
        ]),
        "{handed}"
    );
    assert_eq!(operations(handback), wire(&[STATUS, FACTS, STATUS, STATUS]));
}

#[test]
fn takeover_517_t2_a_persons_pause_is_borrowed_and_stays_through_the_handback() {
    let _guard = env_lock();
    let (_temp, state, _state_root) = state_root();
    let (a, b) = (App::new(A, Some(GROUP)), App::new(B, Some(GROUP)));
    let deadline = NOW + 30 * MINUTE;
    let runtime = ScriptedRuntime::start(&state, move |epoch| {
        let holding = || {
            vec![
                a.status(takeover_hold(3, deadline)),
                b.status(persons_pause(2)),
            ]
        };
        vec![
            ScriptedConnection::new()
                .request(status_at(
                    epoch,
                    NOW,
                    vec![a.status(None), b.status(persons_pause(2))],
                ))
                .request(configuration(vec![a, b]))
                .request(paused_at(3)),
            ScriptedConnection::new()
                .request(status_at(epoch, NOW + MINUTE, holding()))
                .request(configuration(vec![a, b]))
                .request(status_at(epoch, NOW + MINUTE, holding()))
                .request(resumed)
                .request(status_at(epoch, NOW + MINUTE, holding())),
        ]
    });
    let epoch = runtime.owner_epoch();

    let (code, taken) = answered(&["takeover", A]);
    let (handed_code, handed) = handed_back(A, &id_of(deadline));
    let record = runtime.finish();

    assert_eq!(code, 0, "{taken}");
    assert_eq!(taken["takeover"], id_of(deadline), "{taken}");
    assert_eq!(taken["expires_at_unix_ms"], json!(deadline), "{taken}");
    assert_eq!(
        taken["members"][0],
        held(A, "taken", 3, deadline),
        "{taken}"
    );
    assert_eq!(taken["members"][1]["alias"], B, "{taken}");
    assert_eq!(taken["members"][1]["hold"], "borrowed", "{taken}");
    assert_eq!(taken["members"][1]["pause_reason"], PERSON, "{taken}");
    assert!(record.unscripted.is_empty(), "a connection beyond the two");
    let [takeover, handback] = &record.connections[..] else {
        panic!("two connections");
    };
    assert_eq!(operations(takeover), wire(&[STATUS, FACTS, PAUSE]));
    assert_eq!(
        holds_asked(takeover),
        [hold_of(A, deadline)],
        "B is borrowed"
    );

    assert_eq!(handed_code, 0, "{handed}");
    assert_eq!(handed["members"][0]["alias"], A, "{handed}");
    assert_eq!(handed["members"][0]["release"], "resumed", "{handed}");
    assert_eq!(
        handed["members"][0]["resumed"]["kind"], "scheduling_resumed",
        "{handed}"
    );
    assert_eq!(handed["members"][1], gone(B, PERSON), "{handed}");
    assert_eq!(
        operations(handback),
        wire(&[STATUS, FACTS, STATUS, RESUME, STATUS])
    );
    assert_eq!(
        resumes_asked(handback),
        [resume_of(A, epoch, 3)],
        "the takeover's hold alone, by the pause the status shows; the person's pause stays"
    );
}

#[test]
fn takeover_517_t3_another_partys_hold_with_a_deadline_refuses_the_whole_takeover() {
    let _guard = env_lock();
    let (_temp, state, _state_root) = state_root();
    let (a, b) = (App::new(A, Some(GROUP)), App::new(B, Some(GROUP)));
    let theirs = NOW + 10 * MINUTE;
    let runtime = ScriptedRuntime::start(&state, move |epoch| {
        vec![
            ScriptedConnection::new()
                .request(status_at(
                    epoch,
                    NOW,
                    vec![a.status(None), b.status(agents_hold(4, theirs))],
                ))
                .request(configuration(vec![a, b])),
        ]
    });

    let (code, refused) = answered(&["takeover", A]);
    let record = runtime.finish();

    assert_eq!(code, 1, "{refused}");
    assert_held_until(&refused, AGENT_HOLD, theirs, B);
    assert!(record.unscripted.is_empty(), "a connection beyond the one");
    let [takeover] = &record.connections[..] else {
        panic!("one connection");
    };
    assert_eq!(
        operations(takeover),
        wire(&[STATUS, FACTS]),
        "no pause sent"
    );
}

#[test]
fn takeover_517_t4_a_second_member_not_held_releases_the_first() {
    let _guard = env_lock();
    let (_temp, state, _state_root) = state_root();
    let (a, b) = (App::new(A, Some(GROUP)), App::new(B, Some(GROUP)));
    let deadline = NOW + 30 * MINUTE;
    let runtime = ScriptedRuntime::start(&state, move |epoch| {
        vec![
            ScriptedConnection::new()
                .request(status_at(epoch, NOW, vec![a.status(None), b.status(None)]))
                .request(configuration(vec![a, b]))
                .request(paused_at(3))
                // A person paused B between the status read and the takeover's pause of it.
                .request(denied("scheduling_already_paused"))
                .request(status_at(
                    epoch,
                    NOW,
                    vec![
                        a.status(takeover_hold(3, deadline)),
                        b.status(persons_pause(1)),
                    ],
                ))
                .request(resumed),
        ]
    });
    let epoch = runtime.owner_epoch();

    let (code, refused) = answered(&["takeover", A]);
    let record = runtime.finish();

    assert_eq!(code, 1, "{refused}");
    assert_eq!(
        refused["outcome"]["code"], "scheduling_already_paused",
        "{refused}"
    );
    assert_eq!(refused["instance"], A, "{refused}");
    assert_eq!(refused["takeover"], id_of(deadline), "{refused}");
    assert_eq!(refused["member"], B, "{refused}");
    assert_eq!(refused["expires_at_unix_ms"], json!(deadline), "{refused}");
    assert_eq!(refused["released"], json!([A]), "{refused}");
    assert_eq!(refused["kept"], json!([]), "{refused}");
    assert!(record.unscripted.is_empty(), "a connection beyond the one");
    let [takeover] = &record.connections[..] else {
        panic!("one connection");
    };
    assert_eq!(
        operations(takeover),
        wire(&[STATUS, FACTS, PAUSE, PAUSE, STATUS, RESUME])
    );
    assert_eq!(
        holds_asked(takeover),
        [hold_of(A, deadline), hold_of(B, deadline)]
    );
    assert_eq!(
        resumes_asked(takeover),
        [resume_of(A, epoch, 3)],
        "the first member's hold is released; the denied second is not asked"
    );
}

#[test]
fn takeover_517_t5_a_second_takeover_keeps_its_deadline_and_a_handback_releases_only_its_own() {
    let _guard = env_lock();
    let (_temp, state, _state_root) = state_root();
    let (a, b, c) = (
        App::new(A, Some(GROUP)),
        App::new(B, Some(GROUP)),
        App::new(ELSEWHERE, Some(OTHER_GROUP)),
    );
    let earlier = NOW + 20 * MINUTE;
    let elsewhere = NOW + 5 * MINUTE;
    let runtime = ScriptedRuntime::start(&state, move |epoch| {
        let displaced = || {
            vec![
                a.status(takeover_hold(5, earlier)),
                b.status(persons_pause(8)),
                c.status(takeover_hold(7, elsewhere)),
            ]
        };
        vec![
            ScriptedConnection::new()
                .request(status_at(
                    epoch,
                    NOW,
                    vec![
                        a.status(takeover_hold(5, earlier)),
                        b.status(takeover_hold(6, earlier)),
                        c.status(takeover_hold(7, elsewhere)),
                    ],
                ))
                .request(configuration(vec![a, b, c])),
            // A person's pause took the takeover's place on B.
            ScriptedConnection::new()
                .request(status_at(epoch, NOW + MINUTE, displaced()))
                .request(configuration(vec![a, b, c]))
                .request(status_at(epoch, NOW + MINUTE, displaced()))
                .request(resumed)
                .request(status_at(epoch, NOW + MINUTE, displaced())),
        ]
    });
    let epoch = runtime.owner_epoch();

    let (code, again) = answered(&["takeover", A, "--minutes", "60"]);
    let (handed_code, handed) = handed_back(A, &id_of(earlier));
    let record = runtime.finish();

    // No renewal: the takeover still running is a hold with a deadline like any other, its own
    // takeover id the refusal's reason.
    assert_eq!(code, 1, "{again}");
    assert_held_until(&again, &id_of(earlier), earlier, A);
    assert!(record.unscripted.is_empty(), "a connection beyond the two");
    let [takeover, handback] = &record.connections[..] else {
        panic!("two connections");
    };
    assert_eq!(operations(takeover), wire(&[STATUS, FACTS]), "nothing sent");

    assert_eq!(handed_code, 0, "{handed}");
    assert_eq!(handed["members"][0]["release"], "resumed", "{handed}");
    assert_eq!(handed["members"][1], gone(B, PERSON), "{handed}");
    assert_eq!(
        handed["members"].as_array().map(Vec::len),
        Some(2),
        "the device's members alone: {handed}"
    );
    assert_eq!(
        operations(handback),
        wire(&[STATUS, FACTS, STATUS, RESUME, STATUS])
    );
    assert_eq!(
        resumes_asked(handback),
        [resume_of(A, epoch, 5)],
        "its own hold alone: not the person's pause, not the other device's takeover"
    );
}

#[test]
fn takeover_517_t6_a_handback_after_the_deadline_or_a_displacement_answers_already_gone() {
    let _guard = env_lock();
    let (_temp, state, _state_root) = state_root();
    // Alone on its device: its configuration names no group.
    let a = App::new(A, None);
    let deadline = NOW + 30 * MINUTE;
    let runtime = ScriptedRuntime::start(&state, move |epoch| {
        vec![
            // The hold ended at its deadline.
            ScriptedConnection::new()
                .request(status_at(epoch, deadline, vec![a.status(None)]))
                .request(configuration(vec![a]))
                .request(status_at(epoch, deadline, vec![a.status(None)])),
            // A person's pause took its place.
            ScriptedConnection::new()
                .request(status_at(epoch, NOW, vec![a.status(persons_pause(4))]))
                .request(configuration(vec![a]))
                .request(status_at(epoch, NOW, vec![a.status(persons_pause(4))])),
            // It ended after the read, before the resume reached the Runtime: the denial is read
            // again, and the status shows it gone.
            ScriptedConnection::new()
                .request(status_at(
                    epoch,
                    deadline - 1,
                    vec![a.status(takeover_hold(3, deadline))],
                ))
                .request(configuration(vec![a]))
                .request(status_at(
                    epoch,
                    deadline - 1,
                    vec![a.status(takeover_hold(3, deadline))],
                ))
                .request(denied("scheduling_pause_revision_mismatch"))
                .request(status_at(epoch, deadline, vec![a.status(None)])),
        ]
    });

    let id = id_of(deadline);
    let lines = [
        handed_back(A, &id),
        handed_back(A, &id),
        handed_back(A, &id),
    ];
    let record = runtime.finish();

    for (code, line) in &lines {
        assert_eq!(*code, 0, "{line}");
        assert_eq!(line["outcome"]["code"], "lab_operation_completed", "{line}");
        assert_eq!(line["members"][0]["alias"], A, "{line}");
        assert_eq!(line["members"][0]["release"], "already_gone", "{line}");
        assert_eq!(
            line["members"].as_array().map(Vec::len),
            Some(1),
            "alone on its device: {line}"
        );
    }
    assert!(lines[0].1["members"][0].get("pause_reason").is_none());
    assert_eq!(lines[1].1["members"][0]["pause_reason"], PERSON);
    assert!(lines[2].1["members"][0].get("pause_reason").is_none());
    assert!(
        record.unscripted.is_empty(),
        "a connection beyond the three"
    );
    let [ended, displaced, changed] = &record.connections[..] else {
        panic!("three connections");
    };
    assert_eq!(operations(ended), wire(&[STATUS, FACTS, STATUS]));
    assert_eq!(operations(displaced), wire(&[STATUS, FACTS, STATUS]));
    assert_eq!(
        operations(changed),
        wire(&[STATUS, FACTS, STATUS, RESUME, STATUS])
    );
}

#[test]
fn takeover_517_t7_minutes_default_bounds_and_wrong_values() {
    let _guard = env_lock();
    let (_temp, state, _state_root) = state_root();
    let table = cli_module::table().expect("the operation table");
    let row = table.operation("takeover").expect("the row takeover");

    // Refused before the Runtime is reached: none listens at the state root.
    for (minutes, problem) in [
        (json!(1), "out_of_range"),
        (json!(241), "out_of_range"),
        (json!("thirty"), "wrong_type"),
        (json!(-5), "wrong_type"),
    ] {
        let mut params = Map::new();
        params.insert("instance".to_owned(), json!(A));
        params.insert("minutes".to_owned(), minutes.clone());
        let (code, refused) = served(row, &params);
        assert_eq!(code, 1, "{minutes}: {refused}");
        let outcome = &refused["outcome"];
        assert_eq!(
            outcome["code"], "actingctl_usage_invalid",
            "{minutes}: {refused}"
        );
        assert_eq!(outcome["values"]["argument"], "--minutes", "{refused}");
        assert_eq!(
            outcome["values"]["argument_problem"], problem,
            "{minutes}: {refused}"
        );
        if problem == "out_of_range" {
            assert_eq!(outcome["values"]["range_min"], json!(2), "{refused}");
            assert_eq!(outcome["values"]["range_max"], json!(240), "{refused}");
        }
    }

    // Both bounds and the default are taken.
    let a = App::new(A, None);
    let runtime = ScriptedRuntime::start(&state, move |epoch| {
        (0..3)
            .map(|_| {
                ScriptedConnection::new()
                    .request(status_at(epoch, NOW, vec![a.status(None)]))
                    .request(configuration(vec![a]))
                    .request(paused_at(3))
            })
            .collect()
    });
    let lines = [
        answered(&["takeover", A, "--minutes", "2"]),
        answered(&["takeover", A, "--minutes", "240"]),
        answered(&["takeover", A]),
    ];
    let record = runtime.finish();

    let deadlines = [NOW + 2 * MINUTE, NOW + 240 * MINUTE, NOW + 30 * MINUTE];
    for ((code, line), deadline) in lines.iter().zip(deadlines) {
        assert_eq!(*code, 0, "{line}");
        assert_eq!(line["expires_at_unix_ms"], json!(deadline), "{line}");
        assert_eq!(line["takeover"], id_of(deadline), "{line}");
    }
    assert!(
        record.unscripted.is_empty(),
        "a connection beyond the three"
    );
    assert_eq!(record.connections.len(), 3);
    for (connection, deadline) in record.connections.iter().zip(deadlines) {
        assert_eq!(holds_asked(connection), [hold_of(A, deadline)]);
    }
}

#[test]
fn takeover_517_t8_two_takeover_ids_are_their_own() {
    let _guard = env_lock();
    let (_temp, state, _state_root) = state_root();
    let (a, b) = (App::new(A, Some(GROUP)), App::new(B, Some(GROUP)));
    // The first agent's takeover holds the device; the second's id is one of its own making.
    let first = NOW + 20 * MINUTE;
    let made_up = id_of(NOW + 45 * MINUTE);
    let runtime = ScriptedRuntime::start(&state, move |epoch| {
        let holding = || {
            vec![
                a.status(takeover_hold(5, first)),
                b.status(takeover_hold(6, first)),
            ]
        };
        vec![
            ScriptedConnection::new()
                .request(status_at(epoch, NOW, holding()))
                .request(configuration(vec![a, b])),
            ScriptedConnection::new()
                .request(status_at(epoch, NOW, holding()))
                .request(configuration(vec![a, b]))
                .request(status_at(epoch, NOW, holding()))
                .request(status_at(epoch, NOW, holding())),
        ]
    });

    let (code, refused) = answered(&["takeover", B]);
    let (handed_code, handed) = handed_back(B, &made_up);
    let record = runtime.finish();

    // The second agent's takeover: refused, the first's takeover id its reason, nothing sent.
    assert_eq!(code, 1, "{refused}");
    assert_held_until(&refused, &id_of(first), first, B);
    assert!(record.unscripted.is_empty(), "a connection beyond the two");
    let [takeover, handback] = &record.connections[..] else {
        panic!("two connections");
    };
    assert_eq!(operations(takeover), wire(&[STATUS, FACTS]), "nothing sent");

    // Its hand-back with its own id: the first's holds are another takeover's, left as they are.
    assert_eq!(handed_code, 0, "{handed}");
    assert_eq!(
        handed["members"],
        json!([gone(B, &id_of(first)), gone(A, &id_of(first))]),
        "{handed}"
    );
    assert_eq!(operations(handback), wire(&[STATUS, FACTS, STATUS, STATUS]));
    assert!(resumes_asked(handback).is_empty(), "no resume sent");
}

#[test]
fn takeover_517_t9_a_late_handback_leaves_the_takeover_after_it() {
    let _guard = env_lock();
    let (_temp, state, _state_root) = state_root();
    let (a, b) = (App::new(A, Some(GROUP)), App::new(B, Some(GROUP)));
    // The first takeover ended at its deadline; the second took the device over then.
    let first = NOW + 2 * MINUTE;
    let second = first + 30 * MINUTE;
    let runtime = ScriptedRuntime::start(&state, move |epoch| {
        let holding = || {
            vec![
                a.status(takeover_hold(5, second)),
                b.status(takeover_hold(6, second)),
            ]
        };
        vec![
            ScriptedConnection::new()
                .request(status_at(
                    epoch,
                    first,
                    vec![a.status(None), b.status(None)],
                ))
                .request(configuration(vec![a, b]))
                .request(paused_at(5))
                .request(paused_at(6)),
            // The first's late hand-back.
            ScriptedConnection::new()
                .request(status_at(epoch, first + MINUTE, holding()))
                .request(configuration(vec![a, b]))
                .request(status_at(epoch, first + MINUTE, holding()))
                .request(status_at(epoch, first + MINUTE, holding())),
            // The second's own hand-back: its holds are still there.
            ScriptedConnection::new()
                .request(status_at(epoch, first + 2 * MINUTE, holding()))
                .request(configuration(vec![a, b]))
                .request(status_at(epoch, first + 2 * MINUTE, holding()))
                .request(resumed)
                .request(status_at(
                    epoch,
                    first + 2 * MINUTE,
                    vec![a.status(None), b.status(takeover_hold(6, second))],
                ))
                .request(resumed),
        ]
    });
    let epoch = runtime.owner_epoch();

    let (code, taken) = answered(&["takeover", A]);
    let (late_code, late) = handed_back(A, &id_of(first));
    let (own_code, own) = handed_back(A, &id_of(second));
    let record = runtime.finish();

    assert_eq!(code, 0, "{taken}");
    assert_eq!(taken["takeover"], id_of(second), "{taken}");
    assert!(
        record.unscripted.is_empty(),
        "a connection beyond the three"
    );
    let [_, late_handback, own_handback] = &record.connections[..] else {
        panic!("three connections");
    };

    assert_eq!(late_code, 0, "{late}");
    assert_eq!(
        late["members"],
        json!([gone(A, &id_of(second)), gone(B, &id_of(second))]),
        "the second takeover's holds are not the first's: {late}"
    );
    assert_eq!(
        operations(late_handback),
        wire(&[STATUS, FACTS, STATUS, STATUS])
    );
    assert!(resumes_asked(late_handback).is_empty(), "no resume sent");

    assert_eq!(own_code, 0, "{own}");
    assert_eq!(own["members"][0]["release"], "resumed", "{own}");
    assert_eq!(own["members"][1]["release"], "resumed", "{own}");
    assert_eq!(
        resumes_asked(own_handback),
        [resume_of(A, epoch, 5), resume_of(B, epoch, 6)],
        "the second takeover's holds, both still there after the first's hand-back"
    );
}

#[test]
fn takeover_517_t10_an_undo_releases_the_failed_member_whose_pause_may_stand() {
    let _guard = env_lock();
    let (_temp, state, _state_root) = state_root();
    let (a, b) = (App::new(A, Some(GROUP)), App::new(B, Some(GROUP)));
    let deadline = NOW + 30 * MINUTE;
    let runtime = ScriptedRuntime::start(&state, move |epoch| {
        // B's pause failed in a stage, and its lift did not end it: it still stands, draining.
        let standing = || {
            vec![
                a.status(takeover_hold(3, deadline)),
                b.status(takeover_hold_in(4, deadline, InstancePauseStage::Draining)),
            ]
        };
        vec![
            ScriptedConnection::new()
                .request(status_at(epoch, NOW, vec![a.status(None), b.status(None)]))
                .request(configuration(vec![a, b]))
                .request(paused_at(3))
                .request(failed_in_a_stage("scheduling_pause_release_interrupted"))
                .request(status_at(epoch, NOW, standing()))
                .request(resumed)
                .request(status_at(
                    epoch,
                    NOW,
                    vec![
                        a.status(None),
                        b.status(takeover_hold_in(4, deadline, InstancePauseStage::Draining)),
                    ],
                ))
                .request(denied("scheduling_pause_draining")),
        ]
    });
    let epoch = runtime.owner_epoch();

    let (code, refused) = answered(&["takeover", A]);
    let record = runtime.finish();

    assert_eq!(code, 1, "{refused}");
    assert_eq!(
        refused["outcome"]["code"], "scheduling_pause_release_interrupted",
        "{refused}"
    );
    assert_eq!(refused["instance"], A, "{refused}");
    assert_eq!(
        refused["takeover"],
        id_of(deadline),
        "a member kept: the takeover id hands it back: {refused}"
    );
    assert_eq!(refused["member"], B, "{refused}");
    assert_eq!(refused["expires_at_unix_ms"], json!(deadline), "{refused}");
    assert_eq!(refused["released"], json!([A]), "{refused}");
    assert_eq!(refused["kept"][0]["alias"], B, "{refused}");
    assert_eq!(
        refused["kept"][0]["outcome"]["code"], "scheduling_pause_draining",
        "{refused}"
    );
    assert_eq!(
        refused["kept"].as_array().map(Vec::len),
        Some(1),
        "{refused}"
    );
    assert!(record.unscripted.is_empty(), "a connection beyond the one");
    let [takeover] = &record.connections[..] else {
        panic!("one connection");
    };
    assert_eq!(
        operations(takeover),
        wire(&[STATUS, FACTS, PAUSE, PAUSE, STATUS, RESUME, STATUS, RESUME])
    );
    assert_eq!(
        resumes_asked(takeover),
        [resume_of(A, epoch, 3), resume_of(B, epoch, 4)],
        "the member taken, then the failed member whose pause may stand"
    );
}

#[test]
fn takeover_517_t11_a_lookalike_reason_without_a_deadline_is_borrowed() {
    let _guard = env_lock();
    let (_temp, state, _state_root) = state_root();
    let (a, b) = (App::new(A, Some(GROUP)), App::new(B, Some(GROUP)));
    let deadline = NOW + 30 * MINUTE;
    // Someone paused B by hand with a reason that reads as a takeover id, and no deadline.
    let lookalike = id_of(NOW + 7 * MINUTE);
    let runtime = ScriptedRuntime::start(&state, {
        let lookalike = lookalike.clone();
        move |epoch| {
            let holding = || {
                vec![
                    a.status(takeover_hold(3, deadline)),
                    b.status(standing_pause(2, &lookalike)),
                ]
            };
            vec![
                ScriptedConnection::new()
                    .request(status_at(
                        epoch,
                        NOW,
                        vec![a.status(None), b.status(standing_pause(2, &lookalike))],
                    ))
                    .request(configuration(vec![a, b]))
                    .request(paused_at(3)),
                // A hand-back given the lookalike reason as a takeover id.
                ScriptedConnection::new()
                    .request(status_at(epoch, NOW + MINUTE, holding()))
                    .request(configuration(vec![a, b]))
                    .request(status_at(epoch, NOW + MINUTE, holding()))
                    .request(status_at(epoch, NOW + MINUTE, holding())),
                // The takeover's own hand-back.
                ScriptedConnection::new()
                    .request(status_at(epoch, NOW + MINUTE, holding()))
                    .request(configuration(vec![a, b]))
                    .request(status_at(epoch, NOW + MINUTE, holding()))
                    .request(resumed)
                    .request(status_at(epoch, NOW + MINUTE, holding())),
            ]
        }
    });
    let epoch = runtime.owner_epoch();

    let (code, taken) = answered(&["takeover", A]);
    let (wrong_code, wrong) = handed_back(A, &lookalike);
    let (own_code, own) = handed_back(A, &id_of(deadline));
    let record = runtime.finish();

    assert_eq!(code, 0, "{taken}");
    assert_eq!(
        taken["members"],
        json!([
            held(A, "taken", 3, deadline),
            {"alias": B, "hold": "borrowed", "pause_reason": lookalike}
        ]),
        "{taken}"
    );
    assert!(
        record.unscripted.is_empty(),
        "a connection beyond the three"
    );
    let [takeover, wrong_handback, own_handback] = &record.connections[..] else {
        panic!("three connections");
    };
    assert_eq!(
        holds_asked(takeover),
        [hold_of(A, deadline)],
        "B is borrowed"
    );

    // Its reason is the id given, but it has no deadline: no takeover's, nothing resumed.
    assert_eq!(wrong_code, 0, "{wrong}");
    assert_eq!(
        wrong["members"],
        json!([gone(A, &id_of(deadline)), gone(B, &lookalike)]),
        "{wrong}"
    );
    assert!(resumes_asked(wrong_handback).is_empty(), "no resume sent");

    assert_eq!(own_code, 0, "{own}");
    assert_eq!(own["members"][0]["release"], "resumed", "{own}");
    assert_eq!(own["members"][1], gone(B, &lookalike), "{own}");
    assert_eq!(
        resumes_asked(own_handback),
        [resume_of(A, epoch, 3)],
        "the takeover's own hold alone; the borrowed pause stays"
    );
}

#[test]
fn takeover_517_t13_an_application_removed_meanwhile_is_handed_back_as_gone() {
    let _guard = env_lock();
    let (_temp, state, _state_root) = state_root();
    let (a, b, c) = (
        App::new(A, Some(GROUP)),
        App::new(B, Some(GROUP)),
        App::new(ELSEWHERE, Some(OTHER_GROUP)),
    );
    let deadline = NOW + 30 * MINUTE;
    let runtime = ScriptedRuntime::start(&state, move |epoch| {
        let held_a = move || a.status(takeover_hold(5, deadline));
        let held_b = move || b.status(takeover_hold(6, deadline));
        let at = |instances| status_at(epoch, NOW + MINUTE, instances);
        vec![
            // The application named is gone before the hand-back's first read.
            ScriptedConnection::new()
                .request(at(vec![held_b(), c.status(None)]))
                .request(configuration(vec![b, c]))
                .request(at(vec![held_b(), c.status(None)]))
                .request(resumed),
            // The other one goes between the read of its pause and its resume.
            ScriptedConnection::new()
                .request(at(vec![held_a(), held_b()]))
                .request(configuration(vec![a, b]))
                .request(at(vec![held_a(), held_b()]))
                .request(resumed)
                .request(at(vec![a.status(None), held_b()]))
                .request(denied("instance_unknown"))
                .request(at(vec![a.status(None)])),
            // The application named is gone, and the takeover holds nothing any more.
            ScriptedConnection::new()
                .request(at(vec![b.status(None), c.status(None)]))
                .request(configuration(vec![b, c])),
            // It is gone, and two takeovers of two devices end at the same moment.
            ScriptedConnection::new()
                .request(at(vec![held_b(), c.status(takeover_hold(7, deadline))]))
                .request(configuration(vec![b, c])),
        ]
    });
    let epoch = runtime.owner_epoch();

    let lines = [(); 4].map(|()| handed_back(A, &id_of(deadline)));
    let record = runtime.finish();
    assert!(record.unscripted.is_empty(), "a connection beyond the four");
    let [
        (named, first),
        (other, second),
        (over, third),
        (two, fourth),
    ] = &lines;
    let [on_named, on_other, on_over, on_two] = &record.connections[..] else {
        panic!("four connections");
    };
    let removed = json!({"alias": A, "release": "already_gone", "registered": false});

    assert_eq!(*named, 0, "{first}");
    assert_eq!(first["instance"], A, "{first}");
    assert_eq!(first["members"][0], removed, "{first}");
    assert_eq!(first["members"][1]["alias"], B, "{first}");
    assert_eq!(first["members"][1]["release"], "resumed", "{first}");
    assert!(first["note"].is_string(), "{first}");
    assert_eq!(operations(on_named), wire(&[STATUS, FACTS, STATUS, RESUME]));
    assert_eq!(resumes_asked(on_named), [resume_of(B, epoch, 6)]);

    assert_eq!(*other, 0, "{second}");
    assert_eq!(second["members"][0]["release"], "resumed", "{second}");
    assert_eq!(
        second["members"][1],
        json!({"alias": B, "release": "already_gone"}),
        "{second}"
    );
    assert_eq!(
        operations(on_other),
        wire(&[STATUS, FACTS, STATUS, RESUME, STATUS, RESUME, STATUS])
    );

    assert_eq!(*over, 0, "{third}");
    assert_eq!(third["members"], json!([removed]), "{third}");
    assert_eq!(operations(on_over), wire(&[STATUS, FACTS]));

    assert_eq!(*two, 1, "{fourth}");
    assert_eq!(fourth["outcome"]["code"], "instance_unknown", "{fourth}");
    assert_eq!(operations(on_two), wire(&[STATUS, FACTS]), "nothing sent");
}

#[test]
fn takeover_517_t12_a_handback_without_its_takeover_id_is_refused_before_the_runtime() {
    let _guard = env_lock();
    // Refused before the Runtime is reached: none listens at the state root.
    let (_temp, _state, _state_root) = state_root();
    let table = cli_module::table().expect("the operation table");
    let row = table.operation("handback").expect("the row handback");

    let mut absent = Map::new();
    absent.insert("instance".to_owned(), json!(A));
    let mut cases = vec![(absent, "required")];
    for text in [
        "lab-takeover",
        "lab-takeover-",
        "lab-takeover-0123",
        "lab-takeover-+5",
        "lab-takeover-12x",
        "lab-takeover-18446744073709551616",
        "takeover-5",
    ] {
        let mut params = Map::new();
        params.insert("instance".to_owned(), json!(A));
        params.insert("takeover".to_owned(), json!(text));
        cases.push((params, "not_recognised"));
    }
    for (params, problem) in cases {
        let (code, refused) = served(row, &params);
        assert_eq!(code, 1, "{params:?}: {refused}");
        let outcome = &refused["outcome"];
        assert_eq!(
            outcome["code"], "actingctl_usage_invalid",
            "{params:?}: {refused}"
        );
        assert_eq!(outcome["values"]["argument"], "--takeover", "{refused}");
        assert_eq!(
            outcome["values"]["argument_problem"], problem,
            "{params:?}: {refused}"
        );
    }
    // The command line refuses the absent id as the row's required option.
    let line = ["handback", A].map(str::to_owned);
    assert!(words::parse(table, &line).is_err(), "{line:?}");
}
