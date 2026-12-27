// SPDX-License-Identifier: AGPL-3.0-only

// Realtime S4 (0.12.182; the coordinator's rulings of 12-20; contracts/lab-two-entries.md §9.3,
// "Taking an application over"): a takeover's mode, declared at the takeover (`takeover --mode`)
// and switched by `takeover mode`, served by the CLI module's code (`lab_ops::core_ops`) on the
// runtime client's scripted Runtime (loopback, a temporary state root), from a made-up install
// root whose `runtime\BUILD-MANIFEST.json` declares the Runtime's `runtime-client` revisions. Each
// scripted status carries the moment the Runtime's clock sampled it, as #517 TAKEOVER's gate
// scripts it; the Runtime's answers to `RealtimeControl` are made up as S3's Runtime gives them.
// Every request frame of every connection is written down in order. No device, no clock read, no
// sleep; made-up aliases and a neutral game.
// - r1: `takeover --mode realtime` of two free members holds both, then sends one
//   `RealtimeControl` declaring the application named realtime under the takeover id; a completed
//   receipt answers the takeover with `mode` and `realtime`, the declaration and its judgement.
// - r2: the declaration refused (a failed receipt without an answer): both holds are released as
//   the undo releases them, by the pause each status shows, and the call fails with the Runtime's
//   code, `released` naming both, no member named.
// - r3: a failed receipt that carries the Runtime's answer (`realtime_not_pressed`): the
//   declaration stands, the takeover succeeds (exit 0), `realtime` says what fell short, `warnings`
//   holds the receipt's outcome, and no hold is released.
// - r4: `takeover mode` switches to normal (not judged) and back to realtime (judged), one status
//   read and one `RealtimeControl` under the given takeover id each; a switch the Runtime refuses
//   fails with its code and sends nothing more.
// - r5: `takeover mode` without its takeover id, with text that is no takeover id, without its
//   mode, with another word or no text for it, and `takeover` with a mode of another word or no
//   text, are each refused before the Runtime is reached (no connection made); the row's tool is
//   `ac_takeover_mode`.
// - r6: from a root whose manifest declares `runtime-client` 34, one with no manifest, one whose
//   manifest is no JSON and no root at all, `takeover --mode realtime` and `takeover mode` are
//   refused `runtime_operation_unsupported` (`realtime_control`) before any connection.
// - r7: `takeover --mode realtime` of an application a person's pause holds, alone on its device
//   or beside a free member, is refused `lab_realtime_hold_borrowed` after the two reads, nothing
//   held and nothing declared.
// - r8: `takeover` without a mode and with `--mode normal`, from a root declaring 34, answer the
//   same line byte for byte: today's members in today's order and `mode` `normal`, no
//   `RealtimeControl` sent.

use super::*;
use crate::cli_module::{self, words};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    ArtifactKind, ArtifactProducer, ArtifactRedactionState, ConfigParameterSource, FactScalar,
    FactValue, InstancePauseStage, InstancePauseState, LabOperationFrame, OriginModule, OwnerEpoch,
    ProjectedArtifactReference, REALTIME_HOLDS_FACT_KEY, RUNTIME_FACT_SCHEMA_VERSION,
    ReadonlyObservation, RealtimeAction, RealtimeControlAnswer, RealtimeDeclarationView,
    RealtimeEvidence, RealtimeFrame, RealtimeJudgement, RealtimeLimit, RealtimeMode, RealtimePress,
    RealtimeSetView, RealtimeShortfall, RealtimeVerdict, RecognitionVerdict, RetentionClass,
    RuntimeCaptureBackend, RuntimeControlPlaneStatus, RuntimeErrorCode, RuntimeErrorProjection,
    RuntimeFactRecord, RuntimeFactScope, RuntimeFactSnapshot, RuntimeInstanceStatus,
    RuntimeOperation, RuntimeReceipt, RuntimeReceiptState, RuntimeRequest, RuntimeResult,
    RuntimeStateSource, SchedulingDrainSummary, SchedulingPauseExpectation, SchedulingPauseMode,
    SchedulingPauseReason, SchedulingPauseScope, SchedulingResumeCaptureCheck,
    SchedulingResumeSelfCheck, SchedulingResumeTouchCheck, TerminalEvent,
    config_instance_parameters_fact_key,
};
use actingcommand_lab_ops::core_ops::{self, Caller, Place};
use actingcommand_lab_ops::events::CursorBinding;
use actingcommand_lab_ops::front::{Connection, Front};
use actingcommand_lab_ops::initiator::Initiator;
use actingcommand_lab_ops::table::Operation;
use actingcommand_runtime_client::test_support::{
    ScriptedAnswer, ScriptedConnection, ScriptedConnectionRecord, ScriptedRuntime,
};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// Two applications of one device.
pub(super) const A: &str = "neutral.a";
pub(super) const B: &str = "neutral.b";
pub(super) const GROUP: &str = "device.one";
/// A person's pause's reason, and the beginning of every takeover id.
pub(super) const PERSON: &str = "operator";
const TAKEOVER_PREFIX: &str = "lab-takeover-";
/// The Runtime's clock when it sampled the first status.
pub(super) const NOW: u64 = 1_700_000_000_000;
pub(super) const MINUTE: u64 = 60_000;
/// The requests of every connection's handshake, and the others as the wire spells them.
const HANDSHAKE: [&str; 2] = ["health", "bind_channel"];
pub(super) const STATUS: &str = "status";
pub(super) const FACTS: &str = "runtime_fact_snapshot";
pub(super) const PAUSE: &str = "pause_scheduling";
pub(super) const RESUME: &str = "resume_scheduling";
pub(super) const REALTIME: &str = "realtime_control";
/// The schema of a component interface declaration.
const SCHEMA: &str = "actingcommand.component-interfaces.v1";
/// The realtime declaration the Runtime answers: a neutral game, its one set and its pages.
const GAME: &str = "neutral";
const SERVER: &str = "test";
const PACKAGE: &str = "neutral.test.realtime";
pub(super) const SET: &str = "field";
pub(super) const BATTLE_PAGE: &str = "battle_field";
pub(super) const PAUSED_PAGE: &str = "battle_paused";

/// One application of the scripted Runtime: its alias, its registry id and the device group its
/// configuration row names (none: no row).
#[derive(Clone, Copy)]
pub(super) struct App {
    alias: &'static str,
    id: InstanceId,
    group: Option<&'static str>,
}

impl App {
    pub(super) fn new(alias: &'static str, group: Option<&'static str>) -> Self {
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
    pub(super) fn status(&self, pause: Option<InstancePauseState>) -> RuntimeInstanceStatus {
        RuntimeInstanceStatus::new(self.alias, self.id, false, 0, false, false, false)
            .expect("instance status")
            .with_pause(pause)
            .expect("a paused instance's status")
    }
}

pub(super) fn reason(text: &str) -> SchedulingPauseReason {
    SchedulingPauseReason::new(text).expect("a pause reason")
}

/// The takeover id of the takeover whose deadline is `deadline`.
pub(super) fn id_of(deadline: u64) -> String {
    format!("{TAKEOVER_PREFIX}{deadline}")
}

/// A takeover's hold at `revision`, released, until `deadline`, under that deadline's takeover id.
pub(super) fn takeover_hold(revision: u64, deadline: u64) -> Option<InstancePauseState> {
    Some(InstancePauseState {
        revision,
        pause_reason: reason(&id_of(deadline)),
        since_unix_ms: NOW,
        stage: InstancePauseStage::Released,
        pause_mode: Some(SchedulingPauseMode::QuietOrLift),
        in_the_way: Vec::new(),
        expires_at_unix_ms: Some(deadline),
    })
}

/// A person's pause at `revision`, which has no deadline.
pub(super) fn persons_pause(revision: u64) -> Option<InstancePauseState> {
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

/// The answer to a `Status`: `instances` in `owner_epoch`, sampled by the Runtime's clock at `at`.
pub(super) fn status_at(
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
/// `config.parameters.instance.<instance id>`, holding its device group row when it names one,
/// by prefix or whole as asked.
pub(super) fn configuration(
    apps: Vec<App>,
) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    configuration_and_holds(apps, Vec::new())
}

/// [`configuration`], and after it, when there are any, the rows `holds` of `host.realtime_holds`.
pub(super) fn configuration_and_holds(
    apps: Vec<App>,
    holds: Vec<BTreeMap<String, FactScalar>>,
) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    move |request| {
        let RuntimeOperation::RuntimeFactSnapshot { key_prefixes } = request.operation() else {
            panic!("a read of the Runtime's facts: {:?}", request.operation());
        };
        let mut records = apps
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
        if !holds.is_empty() {
            records.push(RuntimeFactRecord {
                scope: RuntimeFactScope::Runtime,
                key: REALTIME_HOLDS_FACT_KEY.to_owned(),
                value: FactValue::RecordList(holds),
                observed_at_unix_ms: 1,
                source: OriginModule::Runtime,
                ttl_ms: None,
            });
        }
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
pub(super) fn paused_at(
    revision: u64,
) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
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
pub(super) fn resumed(request: &RuntimeRequest) -> ScriptedAnswer {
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

/// The Runtime's refusal of a request with its own `code` (Denied, `invalid_request`), no answer
/// on the receipt. The code is relayed by its spelling, as the Runtime's receipt carries it: its
/// values are the Runtime's to give, and none is made up here.
pub(super) fn denied(
    code: &'static str,
) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    move |request| {
        ScriptedAnswer::failed(
            request,
            RuntimeReceiptState::Denied,
            RuntimeErrorProjection::new(RuntimeErrorCode::InvalidRequest, false)
                .with_receipt_values(Outcome::relayed(code)),
        )
    }
}

/// One frame a judgement read, captured `at_ms` after it began and showing `pages`.
pub(super) fn frame(pages: &[&str], at_ms: u64) -> RealtimeFrame {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let artifact_id = *ids.mint_artifact_id().expect("artifact id").transport();
    let artifact_text = serde_json::to_value(artifact_id)
        .expect("an artifact id as JSON")
        .as_str()
        .expect("an artifact id's text")
        .to_owned();
    // A frame's reference as a receipt carries it, written out: only the store issues one, and
    // this gate holds no store. Its object key is the one its digest and id give.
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
        pages: pages.iter().map(|page| (*page).to_owned()).collect(),
        at_ms,
    }
}

/// A judgement that found the battle paused already: nothing pressed.
pub(super) fn already_paused() -> RealtimeJudgement {
    RealtimeJudgement {
        press: RealtimePress::Pause,
        verdict: Some(RealtimeVerdict::AlreadyPaused),
        shortfall: None,
        set_id: Some(SET.to_owned()),
        operable_while_paused: Some(true),
        presses: 0,
        waited_ms: 40,
        captures: 1,
        frames: vec![frame(&[PAUSED_PAGE], 0)],
    }
}

/// A judgement that pressed the pause once and saw the paused page.
fn paused_once() -> RealtimeJudgement {
    RealtimeJudgement {
        press: RealtimePress::Pause,
        verdict: Some(RealtimeVerdict::Paused),
        shortfall: None,
        set_id: Some(SET.to_owned()),
        operable_while_paused: Some(true),
        presses: 1,
        waited_ms: 320,
        captures: 2,
        frames: vec![frame(&[BATTLE_PAGE], 0), frame(&[PAUSED_PAGE], 300)],
    }
}

/// A judgement that recognised no page until its settle time: nothing pressed.
fn not_pressed() -> RealtimeJudgement {
    RealtimeJudgement {
        press: RealtimePress::Pause,
        verdict: None,
        shortfall: Some(RealtimeShortfall::NotPressed {
            evidence: RealtimeEvidence::Unrecognized,
            limit: Some(RealtimeLimit::Settle),
        }),
        set_id: None,
        operable_while_paused: None,
        presses: 0,
        waited_ms: 2_000,
        captures: 3,
        frames: vec![frame(&[], 1_900)],
    }
}

/// The Runtime's answer to a realtime declaration of `alias` judged as `judgement`.
pub(super) fn realtime_answer(alias: &str, judgement: RealtimeJudgement) -> RealtimeControlAnswer {
    RealtimeControlAnswer {
        instance_alias: alias.to_owned(),
        mode: RealtimeMode::Realtime,
        declaration: Some(RealtimeDeclarationView {
            game: GAME.to_owned(),
            server: SERVER.to_owned(),
            package_id: PACKAGE.to_owned(),
            sets: vec![RealtimeSetView {
                id: SET.to_owned(),
                operable_while_paused: true,
                resume_lead_ms: 0,
            }],
        }),
        judgement: Some(Box::new(judgement)),
        resumed: None,
        ran_ms: None,
        agent_press: None,
        run_out: None,
    }
}

/// The Runtime's answer to a normal declaration of `alias`.
pub(super) fn normal_answer(alias: &str) -> RealtimeControlAnswer {
    RealtimeControlAnswer {
        instance_alias: alias.to_owned(),
        mode: RealtimeMode::Normal,
        declaration: None,
        judgement: None,
        resumed: None,
        ran_ms: None,
        agent_press: None,
        run_out: None,
    }
}

/// A completed `RealtimeControl` answered `answer`.
pub(super) fn realtime_completed(
    answer: RealtimeControlAnswer,
) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    move |request| {
        assert!(
            matches!(
                request.operation(),
                RuntimeOperation::RealtimeControl { .. }
            ),
            "a RealtimeControl: {:?}",
            request.operation()
        );
        ScriptedAnswer::completed(
            request,
            RuntimeResult::RealtimeControlled {
                answer: Box::new(answer),
            },
        )
    }
}

/// A failed `RealtimeControl` whose judgement fell short (`code`), `answer` on its receipt, as S3's
/// Runtime fails it (`recognition_failed` the Runtime error code).
fn realtime_fell_short(
    answer: RealtimeControlAnswer,
    code: &'static str,
) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    move |request| {
        let outcome = RuntimeErrorProjection::new(RuntimeErrorCode::RecognitionFailed, false)
            .with_receipt_values(Outcome::relayed(code));
        let receipt =
            RuntimeReceipt::realtime_controlled(request, None, Box::new(answer), Some(outcome))
                .expect("a failed receipt with the Runtime's answer");
        ScriptedAnswer::Receipt(Box::new(receipt))
    }
}

/// A program root below `base` whose `runtime\BUILD-MANIFEST.json` is `manifest` (none when
/// `None`).
pub(super) fn program_root(base: &Path, name: &str, manifest: Option<&[u8]>) -> PathBuf {
    let root = base.join(name);
    fs::create_dir_all(root.join("runtime")).expect("the runtime folder");
    if let Some(bytes) = manifest {
        fs::write(root.join("runtime").join("BUILD-MANIFEST.json"), bytes).expect("a manifest");
    }
    root
}

/// A manifest that declares `runtime-client` [18, `max`].
pub(super) fn declaring(max: u64) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "interfaces": {
            "schema_version": SCHEMA,
            "speaks": {"runtime-client": [18, max]},
        },
    }))
    .expect("a manifest")
}

/// A temporary state root the CLI module's code reaches, and the guard of its variable.
pub(super) fn state_root() -> (TempDir, PathBuf, RuntimeStateEnvGuard) {
    let temp = TempDir::new().expect("tempdir");
    let state = temp.path().join("state");
    fs::create_dir_all(&state).expect("the state root");
    let guard = use_runtime_state_root(&state);
    (temp, state, guard)
}

/// The line the row `operation` answers for `params`, served as the CLI module serves it on a
/// connection of its own, from the install root `root` (none: the program runs from none) and the
/// state root `state`; and its exit code.
fn served_from(
    root: Option<&Path>,
    state: &Path,
    operation: &Operation,
    params: &Map<String, Value>,
) -> (u8, Value) {
    let place = || Place {
        state_root: Ok(state.to_path_buf()),
        root: root.map(Path::to_path_buf),
    };
    let exit = core_ops::answer(
        operation,
        params,
        &Caller {
            place: &place,
            unlocated: "no state root",
            connection: Connection::Connect(Front::Actinglab(Initiator::LabCli)),
            budget: None,
            cursor: CursorBinding::fresh(),
        },
    );
    let line = exit.line.expect("the row's line");
    (exit.code, line)
}

/// The line the command line `line_words` answers from `root` and `state`, and its exit code.
pub(super) fn answered_from(root: Option<&Path>, state: &Path, line_words: &[&str]) -> (u8, Value) {
    let table = cli_module::table().expect("the operation table");
    let line = line_words
        .iter()
        .map(|word| (*word).to_owned())
        .collect::<Vec<_>>();
    let call = words::parse(table, &line)
        .unwrap_or_else(|outcome| panic!("{line:?} is read: {outcome:?}"));
    let operation = table.operation(&call.name).expect("the call's row");
    served_from(root, state, operation, &call.params)
}

/// The row `name` of the operation table.
fn row(name: &str) -> &'static Operation {
    cli_module::table()
        .expect("the operation table")
        .operation(name)
        .unwrap_or_else(|| panic!("the row {name}"))
}

/// The operation of each request a connection received, as the wire spells it.
pub(super) fn operations(record: &ScriptedConnectionRecord) -> Vec<String> {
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
pub(super) fn wire(then: &[&str]) -> Vec<String> {
    HANDSHAKE
        .iter()
        .chain(then)
        .map(|operation| (*operation).to_owned())
        .collect()
}

/// Every `RealtimeControl` a connection received: its application, its hold's reason and its
/// action.
pub(super) fn realtime_asked(
    record: &ScriptedConnectionRecord,
) -> Vec<(String, String, RealtimeAction)> {
    record
        .requests
        .iter()
        .filter_map(|request| match request.operation() {
            RuntimeOperation::RealtimeControl {
                instance_alias,
                hold_reason,
                action,
                ..
            } => Some((
                instance_alias.clone(),
                hold_reason.as_str().to_owned(),
                action.clone(),
            )),
            _ => None,
        })
        .collect()
}

/// A declaration of `mode` of `alias` under the takeover whose deadline is `deadline`.
pub(super) fn declaration_of(
    alias: &str,
    deadline: u64,
    mode: RealtimeMode,
) -> (String, String, RealtimeAction) {
    (
        alias.to_owned(),
        id_of(deadline),
        RealtimeAction::Declare { mode },
    )
}

/// Every resume a connection asked for: its application and the pause it expected.
pub(super) fn resumes_asked(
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

/// The resume of `alias` expecting the pause at `revision` in `owner_epoch`.
pub(super) fn resume_of(
    alias: &str,
    owner_epoch: OwnerEpoch,
    revision: u64,
) -> (SchedulingPauseScope, Option<SchedulingPauseExpectation>) {
    (
        SchedulingPauseScope::Instance {
            instance_alias: alias.to_owned(),
        },
        Some(SchedulingPauseExpectation {
            owner_epoch,
            revision,
        }),
    )
}

/// A takeover's row in the answer: held now, at `revision`, until `deadline`.
pub(super) fn held(alias: &str, revision: u64, deadline: u64) -> Value {
    json!({"alias": alias, "hold": "taken", "revision": revision, "expires_at_unix_ms": deadline})
}

/// The `realtime` member a takeover answers for [`realtime_answer`] judged as `judgement`.
fn realtime_member(judgement: Value) -> Value {
    json!({
        "game": GAME,
        "server": SERVER,
        "package_id": PACKAGE,
        "sets": [{"id": SET, "operable_while_paused": true, "resume_lead_ms": 0}],
        "judgement": judgement,
    })
}

/// The members of a line, in its order.
pub(super) fn members_of(line: &Value) -> Vec<String> {
    line.as_object()
        .expect("a line is an object")
        .keys()
        .cloned()
        .collect()
}

#[test]
fn realtime_s4_r1_a_realtime_takeover_declares_once_every_member_is_held() {
    let _guard = env_lock();
    let (temp, state, _state_root) = state_root();
    let root = program_root(temp.path(), "install", Some(&declaring(35)));
    let (a, b) = (App::new(A, Some(GROUP)), App::new(B, Some(GROUP)));
    let deadline = NOW + 30 * MINUTE;
    let runtime = ScriptedRuntime::start(&state, move |epoch| {
        vec![
            ScriptedConnection::new()
                .request(status_at(epoch, NOW, vec![a.status(None), b.status(None)]))
                .request(configuration(vec![a, b]))
                .request(paused_at(3))
                .request(paused_at(4))
                .request(realtime_completed(realtime_answer(A, already_paused()))),
        ]
    });

    let (code, taken) = answered_from(Some(&root), &state, &["takeover", A, "--mode", "realtime"]);
    let record = runtime.finish();

    assert_eq!(code, 0, "{taken}");
    assert_eq!(
        taken["outcome"]["code"], "lab_operation_completed",
        "{taken}"
    );
    assert_eq!(taken["takeover"], id_of(deadline), "{taken}");
    assert_eq!(
        taken["members"],
        json!([held(A, 3, deadline), held(B, 4, deadline)]),
        "{taken}"
    );
    assert_eq!(taken["mode"], "realtime", "{taken}");
    assert_eq!(
        taken["realtime"],
        realtime_member(json!({
            "press": "pause",
            "verdict": "already_paused",
            "set_id": SET,
            "operable_while_paused": true,
            "presses": 0,
            "waited_ms": 40,
            "captures": 1,
            "pages": [PAUSED_PAGE],
        })),
        "{taken}"
    );
    assert!(taken.get("warnings").is_none(), "{taken}");
    assert!(record.unscripted.is_empty(), "a connection beyond the one");
    let [takeover] = &record.connections[..] else {
        panic!("one connection");
    };
    assert_eq!(
        operations(takeover),
        wire(&[STATUS, FACTS, PAUSE, PAUSE, REALTIME]),
        "every member held before the declaration"
    );
    assert_eq!(
        realtime_asked(takeover),
        [declaration_of(A, deadline, RealtimeMode::Realtime)],
        "the application named, under the takeover id"
    );
}

#[test]
fn realtime_s4_r2_a_declaration_refused_releases_every_hold_and_fails_with_the_runtimes_code() {
    let _guard = env_lock();
    let (temp, state, _state_root) = state_root();
    let root = program_root(temp.path(), "install", Some(&declaring(35)));
    let (a, b) = (App::new(A, Some(GROUP)), App::new(B, Some(GROUP)));
    let deadline = NOW + 30 * MINUTE;
    let runtime = ScriptedRuntime::start(&state, move |epoch| {
        vec![
            ScriptedConnection::new()
                .request(status_at(epoch, NOW, vec![a.status(None), b.status(None)]))
                .request(configuration(vec![a, b]))
                .request(paused_at(3))
                .request(paused_at(4))
                .request(denied("realtime_declaration_absent"))
                .request(status_at(
                    epoch,
                    NOW,
                    vec![
                        a.status(takeover_hold(3, deadline)),
                        b.status(takeover_hold(4, deadline)),
                    ],
                ))
                .request(resumed)
                .request(status_at(
                    epoch,
                    NOW,
                    vec![a.status(None), b.status(takeover_hold(4, deadline))],
                ))
                .request(resumed),
        ]
    });
    let epoch = runtime.owner_epoch();

    let (code, refused) =
        answered_from(Some(&root), &state, &["takeover", A, "--mode", "realtime"]);
    let record = runtime.finish();

    assert_eq!(code, 1, "{refused}");
    assert_eq!(
        refused["outcome"]["code"], "realtime_declaration_absent",
        "the Runtime's code: {refused}"
    );
    assert_eq!(refused["instance"], A, "{refused}");
    assert_eq!(refused["takeover"], id_of(deadline), "{refused}");
    assert_eq!(refused["expires_at_unix_ms"], json!(deadline), "{refused}");
    assert_eq!(refused["released"], json!([A, B]), "{refused}");
    assert_eq!(refused["kept"], json!([]), "{refused}");
    assert_eq!(
        members_of(&refused),
        [
            "instance",
            "takeover",
            "expires_at_unix_ms",
            "released",
            "kept",
            "outcome"
        ],
        "no member failed to be held, and no mode stands: {refused}"
    );
    assert!(record.unscripted.is_empty(), "a connection beyond the one");
    let [takeover] = &record.connections[..] else {
        panic!("one connection");
    };
    assert_eq!(
        operations(takeover),
        wire(&[
            STATUS, FACTS, PAUSE, PAUSE, REALTIME, STATUS, RESUME, STATUS, RESUME
        ])
    );
    assert_eq!(
        resumes_asked(takeover),
        [resume_of(A, epoch, 3), resume_of(B, epoch, 4)],
        "every hold the call made, by the pause each status shows"
    );
}

#[test]
fn realtime_s4_r3_a_judgement_that_fell_short_stands_with_a_warning_and_keeps_the_holds() {
    let _guard = env_lock();
    let (temp, state, _state_root) = state_root();
    let root = program_root(temp.path(), "install", Some(&declaring(35)));
    let (a, b) = (App::new(A, Some(GROUP)), App::new(B, Some(GROUP)));
    let deadline = NOW + 30 * MINUTE;
    let runtime = ScriptedRuntime::start(&state, move |epoch| {
        vec![
            ScriptedConnection::new()
                .request(status_at(epoch, NOW, vec![a.status(None), b.status(None)]))
                .request(configuration(vec![a, b]))
                .request(paused_at(3))
                .request(paused_at(4))
                .request(realtime_fell_short(
                    realtime_answer(A, not_pressed()),
                    "realtime_not_pressed",
                )),
        ]
    });

    let (code, taken) = answered_from(Some(&root), &state, &["takeover", A, "--mode", "realtime"]);
    let record = runtime.finish();

    assert_eq!(code, 0, "the declaration stands: {taken}");
    assert_eq!(
        taken["outcome"]["code"], "lab_operation_completed",
        "{taken}"
    );
    assert_eq!(taken["takeover"], id_of(deadline), "{taken}");
    assert_eq!(
        taken["members"],
        json!([held(A, 3, deadline), held(B, 4, deadline)]),
        "{taken}"
    );
    assert_eq!(taken["mode"], "realtime", "{taken}");
    assert_eq!(
        taken["realtime"],
        realtime_member(json!({
            "press": "pause",
            "shortfall": {"kind": "not_pressed", "evidence": "unrecognized", "limit": "settle"},
            "presses": 0,
            "waited_ms": 2_000,
            "captures": 3,
            "pages": [],
        })),
        "what fell short: {taken}"
    );
    let warnings = taken["warnings"].as_array().expect("warnings");
    assert_eq!(warnings.len(), 1, "{taken}");
    assert_eq!(
        warnings[0]["outcome"]["code"], "realtime_not_pressed",
        "the receipt's outcome: the game may still run: {taken}"
    );
    assert!(record.unscripted.is_empty(), "a connection beyond the one");
    let [takeover] = &record.connections[..] else {
        panic!("one connection");
    };
    assert_eq!(
        operations(takeover),
        wire(&[STATUS, FACTS, PAUSE, PAUSE, REALTIME]),
        "no hold released"
    );
}

#[test]
fn realtime_s4_r4_takeover_mode_switches_back_and_forth_and_a_refusal_changes_nothing() {
    let _guard = env_lock();
    let (temp, state, _state_root) = state_root();
    let root = program_root(temp.path(), "install", Some(&declaring(35)));
    let a = App::new(A, None);
    let deadline = NOW + 20 * MINUTE;
    let runtime = ScriptedRuntime::start(&state, move |epoch| {
        let holding = || vec![a.status(takeover_hold(3, deadline))];
        vec![
            ScriptedConnection::new()
                .request(status_at(epoch, NOW, holding()))
                .request(realtime_completed(normal_answer(A))),
            ScriptedConnection::new()
                .request(status_at(epoch, NOW + MINUTE, holding()))
                .request(realtime_completed(realtime_answer(A, paused_once()))),
            ScriptedConnection::new()
                .request(status_at(epoch, NOW + 2 * MINUTE, holding()))
                .request(denied("realtime_hold_missing")),
        ]
    });
    let id = id_of(deadline);
    let switch = |mode: &str| {
        answered_from(
            Some(&root),
            &state,
            &[
                "takeover",
                "mode",
                A,
                "--takeover",
                id.as_str(),
                "--mode",
                mode,
            ],
        )
    };

    let (normal_code, normal) = switch("normal");
    let (realtime_code, realtime) = switch("realtime");
    let (refused_code, refused) = switch("realtime");
    let record = runtime.finish();

    assert_eq!(normal_code, 0, "{normal}");
    assert_eq!(
        normal["outcome"]["code"], "lab_operation_completed",
        "{normal}"
    );
    assert_eq!(normal["instance"], A, "{normal}");
    assert_eq!(normal["takeover"], id.as_str(), "{normal}");
    assert_eq!(normal["mode"], "normal", "{normal}");
    assert_eq!(
        members_of(&normal),
        ["instance", "takeover", "mode", "outcome"],
        "a normal declaration is not judged: {normal}"
    );

    assert_eq!(realtime_code, 0, "{realtime}");
    assert_eq!(realtime["mode"], "realtime", "{realtime}");
    assert_eq!(
        realtime["realtime"],
        realtime_member(json!({
            "press": "pause",
            "verdict": "paused",
            "set_id": SET,
            "operable_while_paused": true,
            "presses": 1,
            "waited_ms": 320,
            "captures": 2,
            "pages": [PAUSED_PAGE],
        })),
        "{realtime}"
    );
    assert!(realtime.get("warnings").is_none(), "{realtime}");

    assert_eq!(refused_code, 1, "{refused}");
    assert_eq!(
        refused["outcome"]["code"], "realtime_hold_missing",
        "{refused}"
    );
    assert_eq!(members_of(&refused), ["outcome"], "{refused}");

    assert!(
        record.unscripted.is_empty(),
        "a connection beyond the three"
    );
    let [to_normal, to_realtime, refusal] = &record.connections[..] else {
        panic!("three connections");
    };
    for connection in [to_normal, to_realtime, refusal] {
        assert_eq!(
            operations(connection),
            wire(&[STATUS, REALTIME]),
            "no hold taken or released"
        );
    }
    assert_eq!(
        realtime_asked(to_normal),
        [declaration_of(A, deadline, RealtimeMode::Normal)]
    );
    assert_eq!(
        realtime_asked(to_realtime),
        [declaration_of(A, deadline, RealtimeMode::Realtime)]
    );
    assert_eq!(
        realtime_asked(refusal),
        [declaration_of(A, deadline, RealtimeMode::Realtime)]
    );
}

#[test]
fn realtime_s4_r5_a_missing_or_wrong_takeover_id_or_mode_is_refused_before_the_runtime() {
    let _guard = env_lock();
    let (temp, state, _state_root) = state_root();
    let root = program_root(temp.path(), "install", Some(&declaring(35)));
    // A Runtime that expects no connection: one made is recorded as unscripted.
    let runtime = ScriptedRuntime::start(&state, |_| Vec::new());
    let id = id_of(NOW + 20 * MINUTE);
    let params = |members: Value| -> Map<String, Value> {
        let Value::Object(members) = members else {
            panic!("an object");
        };
        members
    };
    let cases = [
        (
            "takeover mode",
            params(json!({"instance": A, "mode": "normal"})),
            "--takeover",
            "required",
        ),
        (
            "takeover mode",
            params(json!({"instance": A, "takeover": "lab-takeover-x", "mode": "normal"})),
            "--takeover",
            "not_recognised",
        ),
        (
            "takeover mode",
            params(json!({"instance": A, "takeover": id})),
            "--mode",
            "required",
        ),
        (
            "takeover mode",
            params(json!({"instance": A, "takeover": id, "mode": "fast"})),
            "--mode",
            "not_recognised",
        ),
        (
            "takeover mode",
            params(json!({"instance": A, "takeover": id, "mode": 5})),
            "--mode",
            "wrong_type",
        ),
        (
            "takeover",
            params(json!({"instance": A, "mode": "fast"})),
            "--mode",
            "not_recognised",
        ),
        (
            "takeover",
            params(json!({"instance": A, "mode": true})),
            "--mode",
            "wrong_type",
        ),
    ];
    for (name, given, argument, problem) in &cases {
        let (code, refused) = served_from(Some(&root), &state, row(name), given);
        assert_eq!(code, 1, "{name} {given:?}: {refused}");
        let outcome = &refused["outcome"];
        assert_eq!(
            outcome["code"], "actingctl_usage_invalid",
            "{name} {given:?}: {refused}"
        );
        assert_eq!(outcome["values"]["argument"], *argument, "{refused}");
        assert_eq!(
            outcome["values"]["argument_problem"], *problem,
            "{name} {given:?}: {refused}"
        );
    }
    let record = runtime.finish();
    assert!(
        record.connections.is_empty() && record.unscripted.is_empty(),
        "refused before the Runtime is reached"
    );

    // The command line refuses the absent id, and a mode of another word, as the rows' words.
    let table = cli_module::table().expect("the operation table");
    for line in [
        vec!["takeover", "mode", A, "--mode", "normal"],
        vec!["takeover", "mode", A, "--takeover", id.as_str()],
        vec!["takeover", A, "--mode", "fast"],
    ] {
        let line = line.into_iter().map(str::to_owned).collect::<Vec<_>>();
        assert!(words::parse(table, &line).is_err(), "{line:?}");
    }
    assert_eq!(row("takeover mode").mcp_tool(), "ac_takeover_mode");
}

#[test]
fn realtime_s4_r6_a_runtime_too_old_is_refused_before_anything_is_held() {
    let _guard = env_lock();
    let (temp, state, _state_root) = state_root();
    let old = program_root(temp.path(), "declares-34", Some(&declaring(34)));
    let bare = program_root(temp.path(), "no-manifest", None);
    let unreadable = program_root(temp.path(), "no-json", Some(b"{not json"));
    // A Runtime that expects no connection: one made is recorded as unscripted.
    let runtime = ScriptedRuntime::start(&state, |_| Vec::new());
    let id = id_of(NOW + 20 * MINUTE);
    let cases = [
        ("a manifest declaring 34", Some(old.as_path()), None),
        ("no manifest", Some(bare.as_path()), None),
        (
            "a manifest that is no JSON",
            Some(unreadable.as_path()),
            Some("install_build_manifest_unreadable"),
        ),
        ("no install root", None, Some("install_root_unresolved")),
    ];
    for (case, root, cause) in cases {
        for line in [
            vec!["takeover", A, "--mode", "realtime"],
            vec![
                "takeover",
                "mode",
                A,
                "--takeover",
                id.as_str(),
                "--mode",
                "normal",
            ],
        ] {
            let (code, refused) = answered_from(root, &state, &line);
            assert_eq!(code, 1, "{case}: {line:?}: {refused}");
            let outcome = &refused["outcome"];
            assert_eq!(
                outcome["code"], "runtime_operation_unsupported",
                "{case}: {line:?}: {refused}"
            );
            assert_eq!(
                outcome["values"]["operation"], REALTIME,
                "{case}: {refused}"
            );
            match cause {
                Some(cause) => assert_eq!(outcome["causes"][0]["code"], cause, "{case}: {refused}"),
                None => assert!(outcome.get("causes").is_none(), "{case}: {refused}"),
            }
            assert_eq!(members_of(&refused), ["outcome"], "{case}: {refused}");
        }
    }
    let record = runtime.finish();
    assert!(
        record.connections.is_empty() && record.unscripted.is_empty(),
        "refused before anything is held or sent"
    );
}

#[test]
fn realtime_s4_r7_a_borrowed_application_is_refused_before_anything_is_sent() {
    let _guard = env_lock();
    let (temp, state, _state_root) = state_root();
    let root = program_root(temp.path(), "install", Some(&declaring(35)));
    let alone = App::new(A, None);
    let (a, b) = (App::new(A, Some(GROUP)), App::new(B, Some(GROUP)));
    let runtime = ScriptedRuntime::start(&state, move |epoch| {
        vec![
            // Alone on its device: every member borrowed.
            ScriptedConnection::new()
                .request(status_at(epoch, NOW, vec![alone.status(persons_pause(2))]))
                .request(configuration(vec![alone])),
            // Beside a free member the takeover could hold.
            ScriptedConnection::new()
                .request(status_at(
                    epoch,
                    NOW,
                    vec![a.status(persons_pause(2)), b.status(None)],
                ))
                .request(configuration(vec![a, b])),
        ]
    });

    let lines = [
        answered_from(Some(&root), &state, &["takeover", A, "--mode", "realtime"]),
        answered_from(Some(&root), &state, &["takeover", A, "--mode", "realtime"]),
    ];
    let record = runtime.finish();

    for (code, refused) in &lines {
        assert_eq!(*code, 1, "{refused}");
        let outcome = &refused["outcome"];
        assert_eq!(outcome["code"], "lab_realtime_hold_borrowed", "{refused}");
        assert_eq!(outcome["values"]["alias"], A, "{refused}");
        assert_eq!(outcome["values"]["pause_reason"], PERSON, "{refused}");
        assert_eq!(
            members_of(refused),
            ["outcome"],
            "nothing was held: {refused}"
        );
    }
    assert!(record.unscripted.is_empty(), "a connection beyond the two");
    assert_eq!(record.connections.len(), 2);
    for connection in &record.connections {
        assert_eq!(
            operations(connection),
            wire(&[STATUS, FACTS]),
            "no pause and no declaration sent"
        );
    }
}

#[test]
fn realtime_s4_r8_a_normal_takeover_answers_as_before_with_mode_alone() {
    let _guard = env_lock();
    let (temp, state, _state_root) = state_root();
    // A Runtime too old for realtime takes a normal takeover as before.
    let root = program_root(temp.path(), "install", Some(&declaring(34)));
    let (a, b) = (App::new(A, Some(GROUP)), App::new(B, Some(GROUP)));
    let deadline = NOW + 30 * MINUTE;
    let runtime = ScriptedRuntime::start(&state, move |epoch| {
        (0..2)
            .map(|_| {
                ScriptedConnection::new()
                    .request(status_at(epoch, NOW, vec![a.status(None), b.status(None)]))
                    .request(configuration(vec![a, b]))
                    .request(paused_at(3))
                    .request(paused_at(4))
            })
            .collect()
    });

    let (code, taken) = answered_from(Some(&root), &state, &["takeover", A]);
    let (normal_code, normal) =
        answered_from(Some(&root), &state, &["takeover", A, "--mode", "normal"]);
    let record = runtime.finish();

    assert_eq!(code, 0, "{taken}");
    assert_eq!(normal_code, 0, "{normal}");
    let line = serde_json::to_string(&taken).expect("the line's text");
    assert_eq!(
        line,
        serde_json::to_string(&normal).expect("the line's text"),
        "the default is normal, byte for byte"
    );
    assert_eq!(
        members_of(&taken),
        [
            "instance",
            "takeover",
            "expires_at_unix_ms",
            "members",
            "mode",
            "outcome"
        ],
        "{taken}"
    );
    assert_eq!(taken["mode"], "normal", "{taken}");
    // Today's line, member for member and in its order, is the line without `mode`.
    let without_mode = taken
        .as_object()
        .expect("a line is an object")
        .iter()
        .filter(|(name, _)| name.as_str() != "mode")
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect::<Map<String, Value>>();
    let today = json!({
        "instance": A,
        "takeover": id_of(deadline),
        "expires_at_unix_ms": deadline,
        "members": [held(A, 3, deadline), held(B, 4, deadline)],
        "outcome": taken["outcome"].clone(),
    });
    assert_eq!(
        serde_json::to_string(&Value::Object(without_mode)).expect("the line's text"),
        serde_json::to_string(&today).expect("today's text"),
        "only mode is added"
    );
    assert_eq!(
        taken["outcome"]["code"], "lab_operation_completed",
        "{taken}"
    );
    assert!(record.unscripted.is_empty(), "a connection beyond the two");
    assert_eq!(record.connections.len(), 2);
    for connection in &record.connections {
        assert_eq!(
            operations(connection),
            wire(&[STATUS, FACTS, PAUSE, PAUSE]),
            "no RealtimeControl sent"
        );
    }
}
