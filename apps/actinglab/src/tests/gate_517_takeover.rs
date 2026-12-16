// SPDX-License-Identifier: AGPL-3.0-only

// #517 TAKEOVER (0.12.170; the coordinator's work order of 12-16; contracts/lab-two-entries.md
// §9.3, "Taking an application over"): the rows `takeover` and `handback`, served by the CLI
// module's code (`lab_ops::core_ops`) on the runtime client's scripted Runtime (loopback, a
// temporary state root). Each scripted status carries the moment the Runtime's clock sampled it,
// as the Runtime's status does: a later status is the clock moved on. The facts read answers
// `config.parameters.instance` with the device group rows of the configuration in effect. The
// Runtime's own lift of a hold at its deadline is PAUSE-EXPIRY's and tested there (runtime-host,
// `gate_pause_expiry`); here the requests carry the deadline, and a status sampled at it shows the
// holds gone. Every request frame of every connection is written down in order. No device, no
// clock read, no sleep; made-up aliases.
// - t1: two members of one device, neither paused, beside an application of another device:
//   `takeover` (no `minutes`: 30) reads the status and the facts, then holds each member, the
//   one named first, with the reason `lab-takeover`, `quiet_or_lift`, the 300000 ms drain and one
//   deadline 30 minutes after the status's sample; the other device is not touched. A `handback`
//   whose status is sampled at the deadline finds no hold and answers both `already_gone`,
//   sending no resume.
// - t2: a person's pause on the second member is borrowed (nothing sent for it, its reason
//   answered); the hand-back resumes the first member's hold by the epoch and the revision the
//   status shows, and leaves the person's pause as it is.
// - t3: another party's hold with a deadline on the second member refuses the whole takeover
//   (`scheduling_pause_held_until_deadline`, its reason, its deadline and the member), after the
//   status and facts reads only.
// - t4: the second member's hold is denied: the call fails with that refusal and resumes the
//   first member's hold it made, by the pause the status shows; the second, denied, is not
//   asked; `released` names the first.
// - t5: a second `takeover --minutes 60` of a device the takeover holds sends nothing and answers
//   the holds' own deadline; a `handback` after a person's pause took the second member's place
//   resumes the first only, and never the takeover's hold of another device.
// - t6: a `handback` of an application alone on its device (no group row) after its hold ended at
//   the deadline, after a person's pause took its place, and with its resume refused because the
//   pause changed after the read: `already_gone` each time, exit 0.
// - t7: `minutes` 1 and 241 are out of range (2 to 240), "thirty" and -5 are no whole number, each
//   refused before the Runtime is reached (none listens); 2, 240 and the default 30 each give the
//   deadline that many minutes after the status's sample.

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
    config_parameters_fact_key,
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
/// The takeover's reason, a person's pause's and another party's hold with a deadline.
const TAKEOVER: &str = "lab-takeover";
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

/// A takeover's hold at `revision`, released, until `deadline`.
fn takeover_hold(revision: u64, deadline: u64) -> Option<InstancePauseState> {
    Some(InstancePauseState {
        revision,
        pause_reason: reason(TAKEOVER),
        since_unix_ms: NOW,
        stage: InstancePauseStage::Released,
        pause_mode: Some(SchedulingPauseMode::QuietOrLift),
        in_the_way: Vec::new(),
        expires_at_unix_ms: Some(deadline),
    })
}

/// A person's pause at `revision`, which has no deadline.
fn persons_pause(revision: u64) -> Option<InstancePauseState> {
    Some(InstancePauseState {
        revision,
        pause_reason: reason(PERSON),
        since_unix_ms: NOW,
        stage: InstancePauseStage::Released,
        pause_mode: Some(SchedulingPauseMode::Stand),
        in_the_way: Vec::new(),
        expires_at_unix_ms: None,
    })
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

/// The answer to a read of the Runtime's facts: `config.parameters.instance` with one
/// `instance.<instance id>.device_group` row for each of `apps` that names a group, by prefix or
/// whole as asked.
fn configuration(
    apps: Vec<App>,
) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    move |request| {
        let RuntimeOperation::RuntimeFactSnapshot { key_prefixes } = request.operation() else {
            panic!("a read of the Runtime's facts: {:?}", request.operation());
        };
        let rows = apps
            .iter()
            .filter_map(|app| {
                app.group.map(|group| {
                    BTreeMap::from([
                        (
                            "key".to_owned(),
                            FactScalar::String(format!("instance.{}.device_group", app.id_text())),
                        ),
                        ("value".to_owned(), FactScalar::String(group.to_owned())),
                        (
                            "source".to_owned(),
                            FactScalar::String(ConfigParameterSource::Explicit.as_str().to_owned()),
                        ),
                        ("settable".to_owned(), FactScalar::Boolean(false)),
                    ])
                })
            })
            .collect();
        let snapshot = RuntimeFactSnapshot {
            schema_version: RUNTIME_FACT_SCHEMA_VERSION.to_owned(),
            ledger_position: 9,
            taken_at_unix_ms: 1,
            snapshot_id: 9,
            part: 1,
            parts: 1,
            records: vec![RuntimeFactRecord {
                scope: RuntimeFactScope::Runtime,
                key: config_parameters_fact_key("instance"),
                value: FactValue::RecordList(rows),
                observed_at_unix_ms: 1,
                source: OriginModule::Runtime,
                ttl_ms: None,
            }],
        };
        ScriptedAnswer::completed(
            request,
            RuntimeResult::RuntimeFactSnapshot {
                snapshot,
                config_version: Some(4),
                records_total: key_prefixes.as_ref().map(|_| 1),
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

/// The takeover's hold of `alias` until `deadline`, as a connection asks for it.
fn hold_of(alias: &str, deadline: u64) -> HoldAsked {
    (
        alias.to_owned(),
        TAKEOVER.to_owned(),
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

/// A temporary state root the CLI module's code reaches, and the guard of its variable.
fn state_root() -> (TempDir, PathBuf, RuntimeStateEnvGuard) {
    let temp = TempDir::new().expect("tempdir");
    let state = temp.path().join("state");
    fs::create_dir_all(&state).expect("the state root");
    let guard = use_runtime_state_root(&state);
    (temp, state, guard)
}

/// A takeover's row in the answer: held now or before, at `revision`, until `deadline`.
fn held(alias: &str, hold: &str, revision: u64, deadline: u64) -> Value {
    json!({"alias": alias, "hold": hold, "revision": revision, "expires_at_unix_ms": deadline})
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
    let (handed_code, handed) = answered(&["handback", A]);
    let record = runtime.finish();

    assert_eq!(code, 0, "{taken}");
    assert_eq!(
        taken["outcome"]["code"], "lab_operation_completed",
        "{taken}"
    );
    assert_eq!(taken["instance"], A, "{taken}");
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
    let (handed_code, handed) = answered(&["handback", A]);
    let record = runtime.finish();

    assert_eq!(code, 0, "{taken}");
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
    assert_eq!(handed["members"][1]["alias"], B, "{handed}");
    assert_eq!(handed["members"][1]["release"], "already_gone", "{handed}");
    assert_eq!(handed["members"][1]["pause_reason"], PERSON, "{handed}");
    assert_eq!(
        operations(handback),
        wire(&[STATUS, FACTS, STATUS, RESUME, STATUS])
    );
    assert_eq!(
        resumes_asked(handback),
        [(
            instance_scope(A),
            Some(SchedulingPauseExpectation {
                owner_epoch: epoch,
                revision: 3
            })
        )],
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
    let outcome = &refused["outcome"];
    assert_eq!(
        outcome["code"], "scheduling_pause_held_until_deadline",
        "{refused}"
    );
    assert_eq!(outcome["values"]["pause_reason"], AGENT_HOLD, "{refused}");
    assert_eq!(
        outcome["values"]["due_at_unix_ms"],
        json!(theirs),
        "{refused}"
    );
    assert_eq!(outcome["values"]["alias"], B, "{refused}");
    assert_eq!(
        refused.as_object().map(|members| members.len()),
        Some(1),
        "the refusal alone: nothing was held: {refused}"
    );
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
        [(
            instance_scope(A),
            Some(SchedulingPauseExpectation {
                owner_epoch: epoch,
                revision: 3
            })
        )],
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
    let (handed_code, handed) = answered(&["handback", A]);
    let record = runtime.finish();

    assert_eq!(code, 0, "{again}");
    assert_eq!(
        again["expires_at_unix_ms"],
        json!(earlier),
        "no renewal: {again}"
    );
    assert_eq!(
        again["members"],
        json!([
            held(A, "already_taken", 5, earlier),
            held(B, "already_taken", 6, earlier)
        ]),
        "{again}"
    );
    assert!(record.unscripted.is_empty(), "a connection beyond the two");
    let [takeover, handback] = &record.connections[..] else {
        panic!("two connections");
    };
    assert_eq!(operations(takeover), wire(&[STATUS, FACTS]), "nothing sent");

    assert_eq!(handed_code, 0, "{handed}");
    assert_eq!(handed["members"][0]["release"], "resumed", "{handed}");
    assert_eq!(handed["members"][1]["alias"], B, "{handed}");
    assert_eq!(handed["members"][1]["release"], "already_gone", "{handed}");
    assert_eq!(handed["members"][1]["pause_reason"], PERSON, "{handed}");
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
        [(
            instance_scope(A),
            Some(SchedulingPauseExpectation {
                owner_epoch: epoch,
                revision: 5
            })
        )],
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
            // It ended after the read, before the resume reached the Runtime.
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
                .request(denied("scheduling_pause_revision_mismatch")),
        ]
    });

    let lines = [
        answered(&["handback", A]),
        answered(&["handback", A]),
        answered(&["handback", A]),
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
    assert!(
        record.unscripted.is_empty(),
        "a connection beyond the three"
    );
    let [ended, displaced, changed] = &record.connections[..] else {
        panic!("three connections");
    };
    assert_eq!(operations(ended), wire(&[STATUS, FACTS, STATUS]));
    assert_eq!(operations(displaced), wire(&[STATUS, FACTS, STATUS]));
    assert_eq!(operations(changed), wire(&[STATUS, FACTS, STATUS, RESUME]));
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
