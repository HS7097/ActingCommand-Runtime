// SPDX-License-Identifier: AGPL-3.0-only

// Realtime S5 (0.12.182; the coordinator's rulings of 12-20 on S5; contracts/lab-two-entries.md
// §9.3, "After a press" and "The realtime rows"): what follows a plain press under a takeover, and
// the rows `realtime pause|resume|step`, on the runtime client's scripted Runtime (loopback, a
// temporary state root), its answers to `RealtimeControl` made up as S3's Runtime gives them. The
// press itself is its answer as `tap`, `swipe`, `long-tap` and `key` give it; the looks come from
// made-up ports (a PNG for a judged frame, a block for a look taken until still) and a temporary
// look folder. Every request frame of every connection is written down. No device, no clock read,
// no sleep; made-up aliases and a neutral game.
// - p1: no status read, no takeover and a normal takeover answer the four presses byte for byte as
//   before, with `--look` too (the look taken until still, as before); only a normal takeover
//   sends anything more: one `RealtimeControl` after_press under the takeover id.
// - p2: a realtime judgement that paused the battle, or found it paused, adds `realtime` (its
//   judgement) and a `look` made from its last frame (still null, its waited_ms and captures),
//   after the press's members; a key too.
// - p3: a judgement that found no battle adds `realtime` and the look taken until still from there
//   on, with no wait before its first capture, `--look-edge` kept.
// - p4: a judgement that fell short (`realtime_not_pressed`, `realtime_unconfirmed`) fails the
//   press with that code, exit 1, `details` holding the press's answer, `press_sent`,
//   `realtime`, `look` and the outcome.
// - p5: a refusal after which one status read shows the takeover's hold gone answers the press as
//   before with the refusal in `warnings`; one whose hold still stands fails the press; a status
//   read that failed answers it as before with `lab_realtime_status_unread`, nothing sent.
// - p6: the timings of a look taken until still under a takeover read the realtime fact once and
//   are refused `conflicting` when it is realtime; under a takeover of another deadline, without a
//   takeover, and without a timing, they pass, the last two reading nothing.
// - p7: the status read shows a takeover only for a pause of a takeover id at that id's deadline.
// - r1: `realtime pause`, `realtime resume` and `realtime step` answer `{instance, realtime, look}`
//   (a step its resume, its pause and ran_ms); `realtime pause` under a normal takeover fails, exit
//   1, with the contract's `realtime_not_declared` (fix round, item 11: the Runtime's code for a
//   resume or a step there), `details{instance, outcome}` with alias and hold_reason; one status
//   read and one `RealtimeControl` each.
// - r2: `ms` 0, 10001, not whole or absent, a dry run, and a Runtime too old (no install root
//   here) are refused before the Runtime is reached.
// - r3: an application without a takeover's hold is `lab_realtime_takeover_missing` after the
//   status read alone; the Runtime's refusal passes as it is; a row whose judgement fell short
//   fails with `realtime` and `look` in its details.
// - r4: a request whose result is not known (`runtime_receipt_timeout`) fails a press with the
//   press's answer and `result_unknown`, and a row with `request_sent` and `result_unknown`.
// Fix round (the coordinator's rulings of 12-20 on S5, items 10 and 12):
// - f1: a key other than back and `do --capture`, which read no status of their own, read one
//   before the press where the install root's Runtime declares runtime-client 35: under a realtime
//   takeover the press is judged and paused as a tap's; not under a takeover the answer is byte for
//   byte as before and the one status read is all that was sent.
// - f2: through the command line, from a made-up install root declaring 35, `key home` reads the
//   status on a connection of its own before its press (the lease the press asks for refused,
//   nothing judged), `key back` reads it once, by its own path, and `text` reads none: its one
//   connection asks for the lease alone.
// - f3: where the install root's manifest declares 34, or there is no root, a press asks nothing
//   after it, its answer byte for byte as before under a normal takeover too, and a key or a `do`
//   reads no status for it; the timings of a look are not checked either.
// Second fix round (the coordinator's rulings of 12-20 on S5, item 14):
// - f4: a tap that failed after its input went out is judged once: its code, class and every
//   member of its details as they were, `realtime` and the paused `look` after them (its line exit
//   1 with its code); a judgement that fell short adds `realtime_outcome`, its code; a refused
//   judgement adds the refusal as `realtime_outcome` alone; a tap surely not sent asks nothing.
// - f5: a `do` that pressed and then saw no page arrive is judged once the same way, its
//   `lab_arrival_timeout` kept; one surely not sent asks nothing.
// - f6: a request the Runtime refused, or one never sent (no Runtime), is surely not sent; one
//   the Runtime took and failed may have been.

use super::gate_434_lab5b4::{Isolated, printed};
use super::*;
use crate::cli_module::{authoring, own_line};
use crate::commands::device_commands::DIRECT_TOUCH_SWITCHES;
use crate::look::{LookPins, LookRequest};
use crate::realtime::{
    Judged, LookPorts, PressLook, PressPlace, Seen, Unanswered, answer_after_press,
    answer_unlooked, judged_after, may_have_been_sent, press_seen, refuse_settle_timings,
    row_answer, row_unanswered, settle_timing,
};
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    ArtifactKind, ArtifactProducer, ArtifactRedactionState, FactScalar, FactValue,
    InstancePauseStage, InstancePauseState, LabOperationFrame, OriginModule, OwnerEpoch,
    ProjectedArtifactReference, REALTIME_HOLDS_FACT_KEY, RUNTIME_FACT_SCHEMA_VERSION,
    ReadonlyObservation, RealtimeAction, RealtimeControlAnswer, RealtimeEvidence, RealtimeFrame,
    RealtimeJudgement, RealtimeLimit, RealtimeMode, RealtimePress, RealtimeShortfall,
    RealtimeVerdict, RecognitionVerdict, RetentionClass, RuntimeCaptureBackend,
    RuntimeControlPlaneStatus, RuntimeErrorCode, RuntimeErrorProjection, RuntimeFactRecord,
    RuntimeFactScope, RuntimeFactSnapshot, RuntimeInstanceStatus, RuntimeOperation, RuntimeReceipt,
    RuntimeReceiptState, RuntimeRequest, RuntimeResult, RuntimeStateSource, SchedulingPauseMode,
    SchedulingPauseReason, TerminalEvent,
};
use actingcommand_device::{CaptureBackendName, Frame, PixelFormat};
use actingcommand_lab_ops::takeover::TakeoverId;
use actingcommand_runtime_client::ClientCode;
use actingcommand_runtime_client::test_support::{
    ScriptedAnswer, ScriptedConnection, ScriptedConnectionRecord, ScriptedRuntime,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The application, and another of the status.
pub(super) const A: &str = "neutral.a";
const B: &str = "neutral.b";
/// A person's pause's reason, and the beginning of every takeover id.
pub(super) const PERSON: &str = "operator";
const TAKEOVER_PREFIX: &str = "lab-takeover-";
/// The Runtime's clock when it sampled the status, and the takeover's deadline.
const NOW: u64 = 1_700_000_000_000;
pub(super) const DEADLINE: u64 = NOW + 30 * 60_000;
/// The requests of every connection's handshake, and the others as the wire spells them.
const HANDSHAKE: [&str; 2] = ["health", "bind_channel"];
pub(super) const STATUS: &str = "status";
pub(super) const FACTS: &str = "runtime_fact_snapshot";
pub(super) const REALTIME: &str = "realtime_control";
/// The set and the pages of the made-up judgements.
const SET: &str = "field";
const BATTLE_PAGE: &str = "battle_field";
const PAUSED_PAGE: &str = "battle_paused";
const RESULT_PAGE: &str = "battle_result";
/// The size of the made-up PNG every judged frame reads back as.
const PNG_WIDTH: u32 = 16;
const PNG_HEIGHT: u32 = 9;

/// One application of the scripted Runtime: its alias and its registry id.
#[derive(Clone, Copy)]
pub(super) struct App {
    alias: &'static str,
    id: InstanceId,
}

impl App {
    pub(super) fn new(alias: &'static str) -> Self {
        let id = *IdentifierIssuer::new()
            .expect("identifier issuer")
            .mint_instance_id()
            .expect("instance id")
            .transport();
        Self { alias, id }
    }

    /// Its status, holding `pause` when given.
    pub(super) fn status(&self, pause: Option<InstancePauseState>) -> RuntimeInstanceStatus {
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
pub(super) fn id_of(deadline: u64) -> String {
    format!("{TAKEOVER_PREFIX}{deadline}")
}

/// That takeover, as the Lab reads it.
fn takeover_id(deadline: u64) -> TakeoverId {
    TakeoverId::parse(&id_of(deadline)).expect("a takeover id")
}

/// A pause of the reason `text`, until `due` when given.
pub(super) fn pause(text: &str, due: Option<u64>) -> Option<InstancePauseState> {
    Some(InstancePauseState {
        revision: 3,
        pause_reason: reason(text),
        since_unix_ms: NOW,
        stage: InstancePauseStage::Released,
        pause_mode: Some(if due.is_some() {
            SchedulingPauseMode::QuietOrLift
        } else {
            SchedulingPauseMode::Stand
        }),
        in_the_way: Vec::new(),
        expires_at_unix_ms: due,
    })
}

/// The takeover's hold on an application.
pub(super) fn held() -> Option<InstancePauseState> {
    pause(&id_of(DEADLINE), Some(DEADLINE))
}

/// The answer to a `Status`: `instances` in `owner_epoch`, sampled at [`NOW`].
pub(super) fn status_at(
    owner_epoch: OwnerEpoch,
    instances: Vec<RuntimeInstanceStatus>,
) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    move |request| {
        let status = RuntimeControlPlaneStatus::new(owner_epoch, instances)
            .expect("scripted status")
            .with_source(RuntimeStateSource {
                instance_facts: None,
                runtime_facts: None,
                ledger_committed_head: 1,
                sampled_started_at_unix_ms: NOW,
                sampled_completed_at_unix_ms: NOW,
            })
            .expect("the status's sample");
        ScriptedAnswer::completed(request, RuntimeResult::Status { status })
    }
}

/// One frame a judgement read, captured `at_ms` after it began and showing `pages`, `width`
/// pixels wide (which tells the frames apart).
fn frame(pages: &[&str], at_ms: u64, width: u32) -> RealtimeFrame {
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
                width,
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

/// A judgement of the pause that pressed it once and saw the paused page (its last frame 32 wide).
pub(super) fn paused_once() -> RealtimeJudgement {
    RealtimeJudgement {
        press: RealtimePress::Pause,
        verdict: Some(RealtimeVerdict::Paused),
        shortfall: None,
        set_id: Some(SET.to_owned()),
        operable_while_paused: Some(true),
        presses: 1,
        waited_ms: 320,
        captures: 2,
        frames: vec![frame(&[BATTLE_PAGE], 0, 16), frame(&[PAUSED_PAGE], 300, 32)],
    }
}

/// A judgement that found the battle paused already (its one frame 24 wide).
fn already_paused() -> RealtimeJudgement {
    RealtimeJudgement {
        press: RealtimePress::Pause,
        verdict: Some(RealtimeVerdict::AlreadyPaused),
        shortfall: None,
        set_id: Some(SET.to_owned()),
        operable_while_paused: Some(false),
        presses: 0,
        waited_ms: 40,
        captures: 1,
        frames: vec![frame(&[PAUSED_PAGE], 0, 24)],
    }
}

/// A judgement that found a page of no set: no battle.
pub(super) fn not_in_battle() -> RealtimeJudgement {
    RealtimeJudgement {
        press: RealtimePress::Pause,
        verdict: Some(RealtimeVerdict::NotInBattle),
        shortfall: None,
        set_id: None,
        operable_while_paused: None,
        presses: 0,
        waited_ms: 90,
        captures: 1,
        frames: vec![frame(&[RESULT_PAGE], 0, 16)],
    }
}

/// A judgement that recognised no page until its settle time: nothing pressed.
pub(super) fn not_pressed() -> RealtimeJudgement {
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
        frames: vec![frame(&[], 1_900, 48)],
    }
}

/// A judgement that pressed the pause and did not see the paused page in time.
pub(super) fn unconfirmed() -> RealtimeJudgement {
    RealtimeJudgement {
        press: RealtimePress::Pause,
        verdict: None,
        shortfall: Some(RealtimeShortfall::Unconfirmed {
            limit: Some(RealtimeLimit::Confirm),
        }),
        set_id: Some(SET.to_owned()),
        operable_while_paused: Some(true),
        presses: 1,
        waited_ms: 1_600,
        captures: 4,
        frames: vec![
            frame(&[BATTLE_PAGE], 0, 16),
            frame(&[BATTLE_PAGE], 1_500, 56),
        ],
    }
}

/// A judgement of the resume that pressed it once and saw the battle run (its last frame 40 wide).
pub(super) fn resumed_once() -> RealtimeJudgement {
    RealtimeJudgement {
        press: RealtimePress::Resume,
        verdict: Some(RealtimeVerdict::Resumed),
        shortfall: None,
        set_id: Some(SET.to_owned()),
        operable_while_paused: Some(true),
        presses: 1,
        waited_ms: 200,
        captures: 2,
        frames: vec![frame(&[PAUSED_PAGE], 0, 16), frame(&[BATTLE_PAGE], 180, 40)],
    }
}

/// The Runtime's answer of a realtime takeover judged as `judgement`.
pub(super) fn judged(judgement: RealtimeJudgement) -> RealtimeControlAnswer {
    RealtimeControlAnswer {
        instance_alias: A.to_owned(),
        mode: RealtimeMode::Realtime,
        declaration: None,
        judgement: Some(Box::new(judgement)),
        resumed: None,
        ran_ms: None,
        agent_press: None,
        run_out: None,
    }
}

/// The Runtime's answer of a step: its resume, its pause and how long the battle ran.
fn stepped() -> RealtimeControlAnswer {
    RealtimeControlAnswer {
        resumed: Some(Box::new(resumed_once())),
        ran_ms: Some(480),
        agent_press: None,
        run_out: None,
        ..judged(paused_once())
    }
}

/// The Runtime's answer under a normal takeover.
fn normal() -> RealtimeControlAnswer {
    RealtimeControlAnswer {
        instance_alias: A.to_owned(),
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
pub(super) fn completed(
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

/// A failed `RealtimeControl` whose judgement fell short (`code`), `answer` on its receipt.
pub(super) fn fell_short(
    answer: RealtimeControlAnswer,
    code: &'static str,
) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    failed_with(answer, Outcome::relayed(code))
}

/// A failed `RealtimeControl` of the outcome `why`, `answer` on its receipt.
pub(super) fn failed_with(
    answer: RealtimeControlAnswer,
    why: Outcome,
) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    move |request| {
        let outcome = RuntimeErrorProjection::new(RuntimeErrorCode::RecognitionFailed, false)
            .with_receipt_values(why);
        let receipt =
            RuntimeReceipt::realtime_controlled(request, None, Box::new(answer), Some(outcome))
                .expect("a failed receipt with the Runtime's answer");
        ScriptedAnswer::Receipt(Box::new(receipt))
    }
}

/// The Runtime's refusal of a request with its own `code` (Denied), no answer on the receipt.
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

/// A row of `host.realtime_holds` declaring [`A`] realtime under the takeover of `deadline`.
pub(super) fn hold_row(deadline: u64) -> BTreeMap<String, FactScalar> {
    let text = |value: &str| FactScalar::String(value.to_owned());
    BTreeMap::from([
        ("instance_alias".to_owned(), text(A)),
        ("hold_reason".to_owned(), text(&id_of(deadline))),
        (
            "hold_due_unix_ms".to_owned(),
            FactScalar::TimestampMs(deadline),
        ),
        ("mode".to_owned(), text("realtime")),
        ("game".to_owned(), text("neutral")),
        ("server".to_owned(), text("test")),
        ("package_id".to_owned(), text("neutral.test.realtime")),
        ("since_unix_ms".to_owned(), FactScalar::TimestampMs(NOW)),
    ])
}

/// The answer to a read of the Runtime's facts: `host.realtime_holds` holding `rows`, by prefix or
/// whole as asked.
pub(super) fn holds(
    rows: Vec<BTreeMap<String, FactScalar>>,
) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    move |request| {
        let RuntimeOperation::RuntimeFactSnapshot { key_prefixes } = request.operation() else {
            panic!("a read of the Runtime's facts: {:?}", request.operation());
        };
        let snapshot = RuntimeFactSnapshot {
            schema_version: RUNTIME_FACT_SCHEMA_VERSION.to_owned(),
            ledger_position: 9,
            taken_at_unix_ms: 1,
            snapshot_id: 9,
            part: 1,
            parts: 1,
            records: vec![RuntimeFactRecord {
                scope: RuntimeFactScope::Runtime,
                key: REALTIME_HOLDS_FACT_KEY.to_owned(),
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

/// A press's answer as the plain press gives it, `action` its words.
fn press(action: Value) -> Value {
    json!({
        "status": "sent",
        "backend": "runtime_proxy",
        "touch_backend_requested": "runtime_owned",
        "adb_source": "runtime_owned",
        "adb_warning": Value::Null,
        "touch_backend_attempts": [],
        "touch_backend_warnings": [],
        "control_mode": "direct_trusted_manual",
        "safety_gate": "not_required_for_manual_control",
        "instance": A,
        "serial": Value::Null,
        "device_state": "runtime_owned",
        "screen_size": Value::Null,
        "handshake": Value::Null,
        "action": action,
        "input_outcome": {
            "input_stage": "committed",
            "input_receipt": Value::Null,
            "close_stage": "succeeded"
        }
    })
}

/// The answers of the four presses: `tap`, `swipe`, `long-tap` and `key back`.
fn presses() -> [Value; 4] {
    [
        press(json!({"type": "tap", "x": 10, "y": 20})),
        press(json!({"type": "swipe", "x1": 1, "y1": 2, "x2": 3, "y2": 4, "duration_ms": 300})),
        press(json!({"type": "long-tap", "x": 10, "y": 20, "duration_ms": 800})),
        press(json!({"type": "key", "key": "4"})),
    ]
}

/// A press's look asked by `flags` (`--look` and its own), as the press reads it.
pub(super) fn look_of(flags: &[&str]) -> LookRequest {
    let words = flags
        .iter()
        .map(|word| (*word).to_owned())
        .collect::<Vec<_>>();
    let parsed = FlagArgs::parse_switches(&words, &DIRECT_TOUCH_SWITCHES);
    LookRequest::of_press(&parsed)
        .expect("the look's values")
        .expect("a look asked")
}

/// No look asked, no frame pinned.
fn no_look() -> PressLook {
    PressLook {
        asked: None,
        pins: LookPins::default(),
    }
}

/// The PNG every judged frame reads back as.
fn screen() -> Vec<u8> {
    let pixels = (0..PNG_WIDTH * PNG_HEIGHT)
        .flat_map(|_| [40_u8, 200, 40])
        .collect::<Vec<_>>();
    Frame::from_pixels(
        PNG_WIDTH,
        PNG_HEIGHT,
        pixels,
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("a frame")
    .encode_png_fast()
    .expect("its PNG")
}

/// Made-up looks: the PNG of every judged frame, a look folder, and what was asked of them: the
/// requests of the looks taken until still, and the width of each judged frame read back.
pub(super) struct Ports {
    png: Vec<u8>,
    directory: PathBuf,
    pub(super) settled: Vec<LookRequest>,
    pub(super) framed: Vec<u32>,
}

impl Ports {
    pub(super) fn new(directory: PathBuf) -> Self {
        Self {
            png: screen(),
            directory,
            settled: Vec::new(),
            framed: Vec::new(),
        }
    }
}

impl LookPorts for Ports {
    fn settled(&mut self, request: &LookRequest, _pins: LookPins) -> Value {
        self.settled.push(*request);
        json!({"settled": true})
    }

    fn frame_png(&mut self, frame: &ReadonlyObservation) -> CliOutcome<Vec<u8>> {
        self.framed.push(frame.width());
        Ok(self.png.clone())
    }

    fn directory(&self) -> CliOutcome<PathBuf> {
        Ok(self.directory.clone())
    }
}

/// A temporary state root a scripted Runtime serves, and the place of a press of [`A`] on it.
pub(super) fn state_root() -> (TempDir, PathBuf, PressPlace) {
    let temp = TempDir::new().expect("tempdir");
    let state = temp.path().join("state");
    fs::create_dir_all(&state).expect("the state root");
    let place = PressPlace {
        instance: A.to_owned(),
        state_root: state.clone(),
    };
    (temp, state, place)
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

/// The members of a line or an answer, in its order.
pub(super) fn members_of(value: &Value) -> Vec<String> {
    value
        .as_object()
        .expect("an object")
        .keys()
        .cloned()
        .collect()
}

/// The text of a value, as a line prints it.
fn text(value: &Value) -> String {
    serde_json::to_string(value).expect("a value's text")
}

/// `answer` with `members` after its own.
fn with(answer: &Value, members: &[(&str, Value)]) -> Value {
    let mut answer = answer.clone();
    let object = answer.as_object_mut().expect("an object");
    for (name, value) in members {
        object.insert((*name).to_owned(), value.clone());
    }
    answer
}

/// The `realtime` member of an answer whose judgement was `judgement` (as `takeover` answers it).
pub(super) fn paused_view() -> Value {
    json!({"judgement": {
        "press": "pause",
        "verdict": "paused",
        "set_id": SET,
        "operable_while_paused": true,
        "presses": 1,
        "waited_ms": 320,
        "captures": 2,
        "pages": [PAUSED_PAGE],
    }})
}

#[test]
fn realtime_s5_p1_no_takeover_and_a_normal_one_answer_a_press_as_before() {
    let _guard = env_lock();
    let (temp, state, place) = state_root();
    // A normal takeover's after-press for each of the four presses, then for a press with look.
    let runtime = ScriptedRuntime::start(&state, |_| {
        (0..5)
            .map(|_| ScriptedConnection::new().request(completed(normal())))
            .collect()
    });
    let mut ports = Ports::new(temp.path().join("look"));

    for press in presses() {
        let before = text(&press);
        for seen in [
            Seen::NotRead,
            Seen::Free,
            Seen::TakenOver(takeover_id(DEADLINE)),
        ] {
            let pressed = Ok(press.clone());
            let judged = judged_after(true, &place, &seen);
            let answered = answer_after_press(pressed, no_look(), judged, &mut ports)
                .expect("the press's answer");
            assert_eq!(text(&answered), before, "byte for byte: {seen:?}");
        }
    }
    // With --look: the look taken until still after the press, as before, a normal takeover's too.
    let asked = look_of(&["--look"]);
    let tap = presses()[0].clone();
    let looked = text(&with(&tap, &[("look", json!({"settled": true}))]));
    for seen in [Seen::Free, Seen::TakenOver(takeover_id(DEADLINE))] {
        let pressed = Ok(tap.clone());
        let judged = judged_after(true, &place, &seen);
        let look = PressLook {
            asked: Some(asked),
            pins: LookPins::default(),
        };
        let answered =
            answer_after_press(pressed, look, judged, &mut ports).expect("the press's answer");
        assert_eq!(text(&answered), looked, "as before: {seen:?}");
    }
    assert_eq!(ports.settled, [asked, asked], "the press's own look, twice");
    assert!(ports.framed.is_empty(), "no judged frame read");
    assert!(
        fs::read_dir(temp.path().join("look")).is_err(),
        "no image written"
    );

    // A press that was not sent asks nothing.
    let refused = CliError::device("the Runtime refused the press");
    let failed = Err(refused.clone());
    let judged = judged_after(false, &place, &Seen::TakenOver(takeover_id(DEADLINE)));
    let answered = answer_after_press(failed, no_look(), judged, &mut ports);
    let error = answered.expect_err("the press's own failure");
    assert_eq!((error.code, error.details), (refused.code, refused.details));

    let record = runtime.finish();
    assert!(record.unscripted.is_empty(), "a connection beyond the five");
    assert_eq!(record.connections.len(), 5, "only a takeover asks");
    for connection in &record.connections {
        assert_eq!(operations(connection), wire(&[REALTIME]));
        assert_eq!(
            realtime_asked(connection),
            [(A.to_owned(), id_of(DEADLINE), RealtimeAction::AfterPress)],
            "the after-press, under the takeover id"
        );
    }
}

#[test]
fn realtime_s5_p2_a_realtime_judgement_adds_realtime_and_the_paused_look() {
    let _guard = env_lock();
    let (temp, state, place) = state_root();
    let runtime = ScriptedRuntime::start(&state, |_| {
        vec![
            ScriptedConnection::new().request(completed(judged(paused_once()))),
            ScriptedConnection::new().request(completed(judged(already_paused()))),
        ]
    });
    let directory = temp.path().join("look");
    let mut ports = Ports::new(directory.clone());
    let [tap, _, _, key] = presses();
    let seen = Seen::TakenOver(takeover_id(DEADLINE));

    let pressed = Ok(tap.clone());
    let judged_tap = judged_after(true, &place, &seen);
    let answered =
        answer_after_press(pressed, no_look(), judged_tap, &mut ports).expect("the press's answer");
    let mut expected_members = members_of(&tap);
    expected_members.extend(["realtime".to_owned(), "look".to_owned()]);
    assert_eq!(members_of(&answered), expected_members, "{answered}");
    for member in members_of(&tap) {
        assert_eq!(answered[&member], tap[&member], "{member} as before");
    }
    assert_eq!(answered["realtime"], paused_view(), "{answered}");
    let look = &answered["look"];
    assert!(
        look["still"].is_null(),
        "a battle's screen is never still: {look}"
    );
    assert_eq!(look["waited_ms"], 320, "the judgement's: {look}");
    assert_eq!(look["captures"], 2, "{look}");
    assert_eq!(look["frames_released"], 0, "{look}");
    assert_eq!(look["warnings"], json!([]), "{look}");
    assert_eq!(look["width"], PNG_WIDTH, "{look}");
    assert_eq!(look["device_height"], PNG_HEIGHT, "{look}");
    assert_eq!(look["halved"], false, "{look}");
    let path = PathBuf::from(look["path"].as_str().expect("the image's path"));
    assert_eq!(path.parent(), Some(directory.as_path()), "{look}");
    let image = fs::read(&path).expect("the image");
    assert!(image.starts_with(&[0xff, 0xd8]), "a JPEG");
    assert_eq!(look["bytes"], image.len(), "{look}");
    assert_eq!(ports.framed, [32], "made from the judgement's last frame");

    // A key: the battle found paused already, nothing pressed; its look the same way.
    let pressed = Ok(key.clone());
    let judged_key = judged_after(true, &place, &seen);
    let answered =
        answer_after_press(pressed, no_look(), judged_key, &mut ports).expect("the key's answer");
    assert_eq!(
        answered["realtime"]["judgement"]["verdict"], "already_paused",
        "{answered}"
    );
    assert_eq!(
        answered["realtime"]["judgement"]["operable_while_paused"], false,
        "{answered}"
    );
    assert_eq!(answered["look"]["waited_ms"], 40, "{answered}");
    assert_eq!(answered["look"]["captures"], 1, "{answered}");
    assert_eq!(answered["action"], key["action"], "{answered}");
    assert_eq!(ports.framed, [32, 24]);
    assert!(ports.settled.is_empty(), "nothing taken until still");

    let record = runtime.finish();
    assert!(record.unscripted.is_empty(), "a connection beyond the two");
    for connection in &record.connections {
        assert_eq!(operations(connection), wire(&[REALTIME]));
    }
}

#[test]
fn realtime_s5_p3_no_battle_takes_the_look_until_still_from_there_on() {
    let _guard = env_lock();
    let (temp, state, place) = state_root();
    let runtime = ScriptedRuntime::start(&state, |_| {
        (0..2)
            .map(|_| ScriptedConnection::new().request(completed(judged(not_in_battle()))))
            .collect()
    });
    let mut ports = Ports::new(temp.path().join("look"));
    let tap = presses()[0].clone();
    let seen = Seen::TakenOver(takeover_id(DEADLINE));

    let pressed = Ok(tap.clone());
    let judged_once = judged_after(true, &place, &seen);
    let answered = answer_after_press(pressed, no_look(), judged_once, &mut ports)
        .expect("the press's answer");
    assert_eq!(
        answered["realtime"]["judgement"]["verdict"], "not_in_battle",
        "{answered}"
    );
    assert_eq!(answered["look"], json!({"settled": true}), "{answered}");

    // With --look and its edge: the press's own look, from the judgement on.
    let asked = look_of(&["--look", "--look-edge", "640"]);
    let pressed = Ok(tap.clone());
    let judged_twice = judged_after(true, &place, &seen);
    let look = PressLook {
        asked: Some(asked),
        pins: LookPins::default(),
    };
    let answered =
        answer_after_press(pressed, look, judged_twice, &mut ports).expect("the press's answer");
    assert_eq!(answered["look"], json!({"settled": true}), "{answered}");

    let [first, second] = ports.settled.as_slice() else {
        panic!("two looks taken until still: {:?}", ports.settled);
    };
    assert_eq!(first.after.after_ms, 0, "no wait before the first capture");
    assert_eq!(
        (
            first.after.interval_ms,
            first.after.still_ms,
            first.after.still_max_ms
        ),
        (Some(200), Some(300), 3_000),
        "a press's look's defaults"
    );
    assert_eq!(first.edge, 960);
    assert_eq!(second.after.after_ms, 0, "no wait before the first capture");
    assert_eq!(second.edge, 640, "the press's own edge");
    assert!(ports.framed.is_empty(), "no judged frame read");
    let record = runtime.finish();
    assert!(record.unscripted.is_empty(), "a connection beyond the two");
}

#[test]
fn realtime_s5_p4_a_pause_that_fell_short_fails_the_press_with_its_answer() {
    let _guard = env_lock();
    let (temp, state, place) = state_root();
    let runtime = ScriptedRuntime::start(&state, |_| {
        vec![
            ScriptedConnection::new()
                .request(fell_short(judged(not_pressed()), "realtime_not_pressed")),
            ScriptedConnection::new()
                .request(fell_short(judged(unconfirmed()), "realtime_unconfirmed")),
        ]
    });
    let mut ports = Ports::new(temp.path().join("look"));
    let [tap, swipe, _, _] = presses();
    let seen = Seen::TakenOver(takeover_id(DEADLINE));

    for (press, code, shortfall, last_width) in [
        (
            tap,
            "realtime_not_pressed",
            json!({"kind": "not_pressed", "evidence": "unrecognized", "limit": "settle"}),
            48_u32,
        ),
        (
            swipe,
            "realtime_unconfirmed",
            json!({"kind": "unconfirmed", "limit": "confirm"}),
            56_u32,
        ),
    ] {
        let pressed = Ok(press.clone());
        let judged_now = judged_after(true, &place, &seen);
        let error = answer_after_press(pressed, no_look(), judged_now, &mut ports)
            .expect_err("the press fails");
        assert_eq!(error.code, code, "{}", error.message);
        let details = error.details.clone().expect("its details");
        assert_eq!(
            members_of(&details),
            ["press", "press_sent", "realtime", "look", "outcome"],
            "{details}"
        );
        assert_eq!(details["press"], press, "the press's answer: it was sent");
        assert_eq!(details["press_sent"], true, "{details}");
        assert_eq!(
            details["realtime"]["judgement"]["shortfall"], shortfall,
            "{details}"
        );
        assert!(details["look"]["path"].is_string(), "{details}");
        assert_eq!(details["outcome"]["code"], code, "{details}");
        assert_eq!(ports.framed.last(), Some(&last_width), "its last frame");
        // The line: exit 1, the Runtime's code.
        let exit = own_line::exit(&CliResult::err("tap".to_owned(), error, true));
        assert_eq!(exit.code, 1);
        let line = exit.line.expect("the failure's line");
        assert_eq!(line["outcome"]["code"], code, "{line}");
        assert_eq!(line["details"]["press"], press, "{line}");
    }
    let record = runtime.finish();
    assert!(record.unscripted.is_empty(), "a connection beyond the two");
}

#[test]
fn realtime_s5_p5_a_hold_gone_or_a_status_unread_answers_as_before_with_a_warning() {
    let _guard = env_lock();
    let (temp, state, place) = state_root();
    let a = App::new(A);
    let runtime = ScriptedRuntime::start(&state, move |epoch| {
        vec![
            // The hold ended between the two reads: the refusal, then a status without it.
            ScriptedConnection::new()
                .request(denied("realtime_hold_missing"))
                .request(status_at(epoch, vec![a.status(None)])),
            // A refusal while the hold still stands.
            ScriptedConnection::new()
                .request(denied("realtime_hold_missing"))
                .request(status_at(epoch, vec![a.status(held())])),
        ]
    });
    let mut ports = Ports::new(temp.path().join("look"));
    let tap = presses()[0].clone();
    let seen = Seen::TakenOver(takeover_id(DEADLINE));

    let pressed = Ok(tap.clone());
    let judged_gone = judged_after(true, &place, &seen);
    let answered = answer_after_press(pressed, no_look(), judged_gone, &mut ports)
        .expect("the press as before");
    let warnings = answered["warnings"].as_array().expect("warnings");
    assert_eq!(warnings.len(), 1, "{answered}");
    assert_eq!(
        warnings[0]["outcome"]["code"], "realtime_hold_missing",
        "the refusal: {answered}"
    );
    let mut without = answered.clone();
    without
        .as_object_mut()
        .expect("an object")
        .shift_remove("warnings");
    assert_eq!(text(&without), text(&tap), "the press as before");

    let pressed = Ok(tap.clone());
    let judged_held = judged_after(true, &place, &seen);
    let error = answer_after_press(pressed, no_look(), judged_held, &mut ports)
        .expect_err("the hold stands: the press fails");
    assert_eq!(error.code, "realtime_hold_missing", "{}", error.message);
    let details = error.details.expect("its details");
    assert_eq!(details["press"], tap, "{details}");
    assert_eq!(details["press_sent"], true, "{details}");
    assert!(details.get("result_unknown").is_none(), "{details}");

    // A status read that failed: as before, warned, nothing sent.
    let unread = Seen::Unread(Outcome::new(SharedCode::RuntimeNotRunning));
    let pressed = Ok(tap.clone());
    let judged_unread = judged_after(true, &place, &unread);
    let answered = answer_after_press(pressed, no_look(), judged_unread, &mut ports)
        .expect("the press as before");
    let warning = &answered["warnings"][0]["outcome"];
    assert_eq!(warning["code"], "lab_realtime_status_unread", "{answered}");
    assert_eq!(warning["values"]["alias"], A, "{answered}");
    assert_eq!(
        members_of(&answered).last().map(String::as_str),
        Some("warnings")
    );

    let record = runtime.finish();
    assert!(record.unscripted.is_empty(), "a connection beyond the two");
    for connection in &record.connections {
        assert_eq!(operations(connection), wire(&[REALTIME, STATUS]));
    }
}

#[test]
fn realtime_s5_p6_the_timings_of_a_look_until_still_conflict_with_a_realtime_takeover() {
    let _guard = env_lock();
    let (_temp, state, place) = state_root();
    let runtime = ScriptedRuntime::start(&state, |_| {
        vec![
            ScriptedConnection::new().request(holds(vec![hold_row(DEADLINE)])),
            ScriptedConnection::new().request(holds(vec![hold_row(DEADLINE + 1)])),
        ]
    });
    let parsed = |flags: &[&str]| {
        let words = flags
            .iter()
            .map(|word| (*word).to_owned())
            .collect::<Vec<_>>();
        FlagArgs::parse_switches(&words, &DIRECT_TOUCH_SWITCHES)
    };
    assert_eq!(
        settle_timing(&parsed(&["--look", "--still-ms", "300"])),
        Some("still_ms")
    );
    assert_eq!(
        settle_timing(&parsed(&[
            "--look",
            "--interval-ms",
            "100",
            "--after-ms",
            "50"
        ])),
        Some("after_ms"),
        "the first of the four"
    );
    assert_eq!(
        settle_timing(&parsed(&["--look", "--look-edge", "640"])),
        None
    );

    let seen = Seen::TakenOver(takeover_id(DEADLINE));
    let refused = refuse_settle_timings(&place, &seen, Some("still_ms"))
        .expect_err("a realtime takeover takes no timing");
    assert_eq!(refused.code, "validation_failed", "{}", refused.message);
    assert_eq!(
        refused.details,
        Some(json!({"argument": "still_ms", "reason": "conflicting"}))
    );
    // A row of another takeover of the application: not this one's.
    refuse_settle_timings(&place, &seen, Some("still_ms")).expect("another takeover's row");
    // Without a takeover, or without a timing: nothing read.
    refuse_settle_timings(&place, &Seen::Free, Some("still_ms")).expect("no takeover");
    refuse_settle_timings(&place, &seen, None).expect("no timing");

    let record = runtime.finish();
    assert!(record.unscripted.is_empty(), "a read beyond the two");
    assert_eq!(record.connections.len(), 2);
    for connection in &record.connections {
        assert_eq!(
            operations(connection),
            wire(&[FACTS]),
            "one read, nothing sent"
        );
    }
}

#[test]
fn realtime_s5_p7_only_a_takeovers_pause_at_its_deadline_is_a_takeover() {
    let epoch = *IdentifierIssuer::new()
        .expect("identifier issuer")
        .mint_owner_epoch()
        .expect("owner epoch")
        .transport();
    let cases = [
        (held(), true),
        (pause(&id_of(DEADLINE), Some(DEADLINE + 1)), false),
        (pause(&id_of(DEADLINE), None), false),
        (pause(PERSON, None), false),
        (None, false),
    ];
    for (shown, taken) in cases {
        let status = RuntimeControlPlaneStatus::new(
            epoch,
            vec![
                App::new(A).status(shown.clone()),
                App::new(B).status(held()),
            ],
        )
        .expect("a status");
        let seen = Seen::of_status(&status, A);
        match seen {
            Seen::TakenOver(id) => {
                assert!(taken, "{shown:?}");
                assert_eq!(id.hold_reason().as_str(), id_of(DEADLINE));
                assert_eq!(id.deadline(), DEADLINE);
            }
            Seen::Free => assert!(!taken, "{shown:?}"),
            other => panic!("{other:?}"),
        }
    }
    let status =
        RuntimeControlPlaneStatus::new(epoch, vec![App::new(B).status(held())]).expect("a status");
    assert!(
        matches!(Seen::of_status(&status, A), Seen::Free),
        "an application the status does not list"
    );
}

#[test]
fn realtime_s5_r1_the_rows_answer_their_judgement_and_the_paused_look() {
    let _guard = env_lock();
    let (temp, state, place) = state_root();
    let a = App::new(A);
    let runtime = ScriptedRuntime::start(&state, move |epoch| {
        [
            judged(paused_once()),
            judged(resumed_once()),
            stepped(),
            normal(),
        ]
        .into_iter()
        .map(|answer| {
            ScriptedConnection::new()
                .request(status_at(epoch, vec![a.status(held())]))
                .request(completed(answer))
        })
        .collect()
    });
    let directory = temp.path().join("look");
    let mut ports = Ports::new(directory.clone());

    let paused = row_answer(&place, RealtimeAction::AfterPress, &mut ports).expect("the pause");
    assert_eq!(
        members_of(&paused),
        ["instance", "realtime", "look"],
        "{paused}"
    );
    assert_eq!(paused["instance"], A);
    assert_eq!(paused["realtime"], paused_view(), "{paused}");
    assert!(paused["look"]["still"].is_null(), "{paused}");
    let path = PathBuf::from(paused["look"]["path"].as_str().expect("the image's path"));
    assert_eq!(path.parent(), Some(directory.as_path()), "{paused}");

    let resumed = row_answer(&place, RealtimeAction::Resume, &mut ports).expect("the resume");
    assert_eq!(members_of(&resumed), ["instance", "realtime", "look"]);
    assert_eq!(
        resumed["realtime"]["judgement"]["verdict"], "resumed",
        "{resumed}"
    );
    assert_eq!(resumed["realtime"]["judgement"]["press"], "resume");

    let step = RealtimeAction::Step { run_ms: 500 };
    let stepped_line = row_answer(&place, step.clone(), &mut ports).expect("the step");
    assert_eq!(
        members_of(&stepped_line["realtime"]),
        ["judgement", "resumed", "ran_ms"],
        "{stepped_line}"
    );
    assert_eq!(stepped_line["realtime"]["ran_ms"], 480);
    assert_eq!(
        stepped_line["realtime"]["resumed"]["verdict"], "resumed",
        "{stepped_line}"
    );
    assert_eq!(
        stepped_line["realtime"]["judgement"]["verdict"], "paused",
        "{stepped_line}"
    );
    assert_eq!(stepped_line["look"]["waited_ms"], 320, "its pause's");

    // Fix round (item 11): a normal takeover's pause fails with the code the Runtime fails a resume
    // or a step with there, the contract's, and that refusal's values; exit 1.
    let normal_error = row_answer(&place, RealtimeAction::AfterPress, &mut ports)
        .expect_err("a normal takeover's pause fails");
    assert_eq!(
        normal_error.code,
        SharedCode::RealtimeNotDeclared.as_str(),
        "{}",
        normal_error.message
    );
    let details = normal_error.details.clone().expect("its details");
    assert_eq!(members_of(&details), ["instance", "outcome"], "{details}");
    assert_eq!(details["instance"], A, "{details}");
    assert_eq!(details["outcome"]["values"]["alias"], A, "{details}");
    assert_eq!(
        details["outcome"]["values"]["hold_reason"],
        id_of(DEADLINE),
        "{details}"
    );
    let exit = own_line::exit(&CliResult::err(
        "realtime pause".to_owned(),
        normal_error,
        true,
    ));
    assert_eq!(exit.code, 1);
    let line = exit.line.expect("the failure's line");
    assert_eq!(
        line["outcome"]["code"],
        SharedCode::RealtimeNotDeclared.as_str(),
        "{line}"
    );
    assert!(
        line.get("realtime").is_none() && line.get("look").is_none(),
        "{line}"
    );

    // The paused frame of the pause, the resume's last, the step's pause's last.
    assert_eq!(ports.framed, [32, 40, 32]);
    assert!(ports.settled.is_empty());
    let record = runtime.finish();
    assert!(record.unscripted.is_empty(), "a connection beyond the four");
    let asked = record
        .connections
        .iter()
        .flat_map(|connection| {
            assert_eq!(operations(connection), wire(&[STATUS, REALTIME]));
            realtime_asked(connection)
        })
        .map(|(alias, hold, action)| {
            assert_eq!((alias.as_str(), hold), (A, id_of(DEADLINE)));
            action
        })
        .collect::<Vec<_>>();
    assert_eq!(
        asked,
        [
            RealtimeAction::AfterPress,
            RealtimeAction::Resume,
            step,
            RealtimeAction::AfterPress
        ]
    );
}

#[test]
fn realtime_s5_r2_ms_a_dry_run_and_an_old_runtime_are_refused_before_the_runtime() {
    let _guard = env_lock();
    let isolated = Isolated::new();
    for (ms, reason) in [
        (Some("0"), "range"),
        (Some("10001"), "range"),
        (Some("1.5"), "wrong_type"),
        (None, "required"),
    ] {
        let mut line = vec!["--json", "realtime", "step", "--instance", A];
        if let Some(ms) = ms {
            line.extend(["--ms", ms]);
        }
        let shown = printed(&line).line.expect("a line");
        assert_eq!(shown["outcome"]["code"], "validation_failed", "{shown}");
        assert_eq!(shown["details"]["argument"], "ms", "{shown}");
        assert_eq!(shown["details"]["reason"], reason, "{ms:?}: {shown}");
        if reason == "range" {
            assert_eq!(shown["details"]["min"], 1, "{shown}");
            assert_eq!(shown["details"]["max"], 10_000, "{shown}");
        }
    }
    let shown = printed(&["--json", "--dry-run", "realtime", "pause", "--instance", A])
        .line
        .expect("a line");
    assert_eq!(shown["outcome"]["code"], "dry_run_unsupported", "{shown}");
    // No install root here: no manifest declares runtime-client 35.
    for row in ["pause", "resume"] {
        let shown = printed(&["--json", "realtime", row, "--instance", A])
            .line
            .expect("a line");
        assert_eq!(
            shown["outcome"]["code"], "runtime_operation_unsupported",
            "{row}: {shown}"
        );
    }
    let shown = printed(&["--json", "realtime", "step", "--instance", A, "--ms", "500"])
        .line
        .expect("a line");
    assert_eq!(
        shown["outcome"]["code"], "runtime_operation_unsupported",
        "{shown}"
    );
    assert!(
        !isolated.runtime.exists(),
        "a refusal reached the Runtime's state root"
    );
}

#[test]
fn realtime_s5_r3_no_takeovers_hold_and_the_runtimes_refusals_fail_the_row() {
    let _guard = env_lock();
    let (temp, state, place) = state_root();
    let a = App::new(A);
    let runtime = ScriptedRuntime::start(&state, move |epoch| {
        vec![
            ScriptedConnection::new().request(status_at(epoch, vec![a.status(None)])),
            ScriptedConnection::new()
                .request(status_at(epoch, vec![a.status(pause(PERSON, None))])),
            ScriptedConnection::new()
                .request(status_at(epoch, vec![a.status(held())]))
                .request(denied("realtime_not_declared")),
            ScriptedConnection::new()
                .request(status_at(epoch, vec![a.status(held())]))
                .request(fell_short(judged(unconfirmed()), "realtime_unconfirmed")),
        ]
    });
    let mut ports = Ports::new(temp.path().join("look"));

    let missing =
        row_answer(&place, RealtimeAction::AfterPress, &mut ports).expect_err("no takeover's hold");
    assert_eq!(missing.code, "lab_realtime_takeover_missing");
    let details = missing.details.expect("its details");
    assert_eq!(details["outcome"]["values"]["alias"], A, "{details}");
    assert!(
        details["outcome"]["values"].get("pause_reason").is_none(),
        "{details}"
    );

    let borrowed = row_answer(&place, RealtimeAction::Resume, &mut ports)
        .expect_err("a person's pause is no takeover's");
    assert_eq!(borrowed.code, "lab_realtime_takeover_missing");
    let details = borrowed.details.expect("its details");
    assert_eq!(
        details["outcome"]["values"]["pause_reason"], PERSON,
        "{details}"
    );

    let refused =
        row_answer(&place, RealtimeAction::Resume, &mut ports).expect_err("the Runtime's refusal");
    assert_eq!(refused.code, "realtime_not_declared", "as it is");
    let details = refused.details.expect("its details");
    assert_eq!(members_of(&details), ["instance", "outcome"], "{details}");

    let short = row_answer(&place, RealtimeAction::AfterPress, &mut ports)
        .expect_err("the judgement fell short");
    assert_eq!(short.code, "realtime_unconfirmed");
    let details = short.details.expect("its details");
    assert_eq!(
        members_of(&details),
        ["instance", "realtime", "look", "outcome"],
        "{details}"
    );
    assert!(details["look"]["path"].is_string(), "{details}");
    assert_eq!(ports.framed, [56], "its last frame");

    let record = runtime.finish();
    assert!(record.unscripted.is_empty(), "a connection beyond the four");
    let [no_hold, person, not_declared, fell] = &record.connections[..] else {
        panic!("four connections");
    };
    assert_eq!(operations(no_hold), wire(&[STATUS]), "nothing sent");
    assert_eq!(operations(person), wire(&[STATUS]), "nothing sent");
    assert_eq!(operations(not_declared), wire(&[STATUS, REALTIME]));
    assert_eq!(operations(fell), wire(&[STATUS, REALTIME]));
}

#[test]
fn realtime_s5_r4_a_result_not_known_says_what_was_sent() {
    let _guard = env_lock();
    let temp = TempDir::new().expect("tempdir");
    let mut ports = Ports::new(temp.path().join("look"));
    let unanswered = |uncertain: bool| Unanswered {
        outcome: Outcome::new(ClientCode::RuntimeReceiptTimeout),
        uncertain,
        text: "the receipt did not come in time".to_owned(),
        hold_gone: false,
        may_have_run: uncertain,
    };
    let tap = presses()[0].clone();

    let error = answer_after_press(
        Ok(tap.clone()),
        no_look(),
        Judged::Unanswered(Box::new(unanswered(true))),
        &mut ports,
    )
    .expect_err("the press fails");
    assert_eq!(error.code, "runtime_receipt_timeout", "{}", error.message);
    let details = error.details.expect("its details");
    assert_eq!(
        members_of(&details),
        ["press", "press_sent", "result_unknown", "outcome"],
        "{details}"
    );
    assert_eq!(details["press"], tap, "{details}");
    assert_eq!(details["result_unknown"], true, "{details}");

    let row = row_unanswered(A, &unanswered(true));
    assert_eq!(row.code, "runtime_receipt_timeout", "{}", row.message);
    let details = row.details.expect("its details");
    assert_eq!(
        members_of(&details),
        ["instance", "request_sent", "result_unknown", "outcome"],
        "{details}"
    );
    assert_eq!(details["request_sent"], true, "{details}");

    let known = row_unanswered(A, &unanswered(false));
    let details = known.details.expect("its details");
    assert_eq!(members_of(&details), ["instance", "outcome"], "{details}");
    assert!(ports.framed.is_empty() && ports.settled.is_empty());
}

/// A made-up install root below `base` whose `runtime\BUILD-MANIFEST.json` declares
/// `runtime-client` [18, `max`].
pub(super) fn install_root(base: &Path, max: u64) -> PathBuf {
    let root = base.join(format!("install-{max}"));
    let runtime = root.join("runtime");
    fs::create_dir_all(&runtime).expect("the Runtime's folder");
    let manifest = json!({
        "interfaces": {
            "schema_version": "actingcommand.component-interfaces.v1",
            "speaks": {"runtime-client": [18, max]},
        },
    });
    fs::write(runtime.join("BUILD-MANIFEST.json"), manifest.to_string()).expect("a manifest");
    root
}

/// The answer of `do --capture` as an online `do` gives it.
fn do_answer() -> Value {
    json!({
        "req_id": "req-neutral",
        "state": "completed",
        "instance": A,
        "executed": true,
        "effect": "performed",
        "actual_input": {"kind": "tap", "x": 10, "y": 20},
        "after_attachment": {"page": BATTLE_PAGE},
    })
}

/// The Runtime's refusal of the lease a press asks for: nothing pressed.
pub(super) fn lease_refused(request: &RuntimeRequest) -> ScriptedAnswer {
    assert!(
        matches!(request.operation(), RuntimeOperation::AcquireLease { .. }),
        "the press's lease: {:?}",
        request.operation()
    );
    ScriptedAnswer::failed(
        request,
        RuntimeReceiptState::Denied,
        RuntimeErrorProjection::new(RuntimeErrorCode::InvalidRequest, false)
            .with_receipt_values(Outcome::new(RuntimeErrorCode::InvalidRequest)),
    )
}

#[test]
fn realtime_s5_f1_a_key_and_do_capture_read_the_status_before_their_press() {
    let _guard = env_lock();
    let (temp, state, place) = state_root();
    let root = install_root(temp.path(), 35);
    let a = App::new(A);
    let runtime = ScriptedRuntime::start(&state, move |epoch| {
        vec![
            // A key other than back under a realtime takeover: its status read, its judgement.
            ScriptedConnection::new().request(status_at(epoch, vec![a.status(held())])),
            ScriptedConnection::new().request(completed(judged(paused_once()))),
            // do --capture under a realtime takeover: the same.
            ScriptedConnection::new().request(status_at(epoch, vec![a.status(held())])),
            ScriptedConnection::new().request(completed(judged(paused_once()))),
            // do --capture and a key not under a takeover: the status read alone.
            ScriptedConnection::new().request(status_at(epoch, vec![a.status(None)])),
            ScriptedConnection::new()
                .request(status_at(epoch, vec![a.status(pause(PERSON, None))])),
        ]
    });
    let mut ports = Ports::new(temp.path().join("look"));
    let home = press(json!({"type": "key", "key": "3"}));
    let done = do_answer();

    for own in [home.clone(), done.clone()] {
        let seen = press_seen(&place, Some(root.as_path()), Seen::NotRead);
        assert!(matches!(seen, Seen::TakenOver(_)), "{seen:?}");
        let pressed = Ok(own.clone());
        let judged_now = judged_after(true, &place, &seen);
        let answered = answer_after_press(pressed, no_look(), judged_now, &mut ports)
            .expect("the press's answer");
        assert_eq!(answered["realtime"], paused_view(), "{answered}");
        assert!(answered["look"]["path"].is_string(), "{answered}");
        for member in members_of(&own) {
            assert_eq!(answered[&member], own[&member], "{member} as before");
        }
    }
    assert_eq!(ports.framed, [32, 32], "each paused frame read back");

    for own in [done, home] {
        let seen = press_seen(&place, Some(root.as_path()), Seen::NotRead);
        assert!(matches!(seen, Seen::Free), "{seen:?}");
        let answered =
            answer_unlooked(Ok(own.clone()), Some((place.clone(), seen)), true).expect("as before");
        assert_eq!(text(&answered), text(&own), "byte for byte");
    }

    let record = runtime.finish();
    assert!(record.unscripted.is_empty(), "a connection beyond the six");
    let asked = record
        .connections
        .iter()
        .map(operations)
        .collect::<Vec<_>>();
    assert_eq!(
        asked,
        [
            wire(&[STATUS]),
            wire(&[REALTIME]),
            wire(&[STATUS]),
            wire(&[REALTIME]),
            wire(&[STATUS]),
            wire(&[STATUS]),
        ],
        "the status read before each press; a judgement only under the takeover"
    );
}

#[test]
fn realtime_s5_f2_every_key_reads_the_status_first_and_text_reads_none() {
    let _guard = env_lock();
    // No user configuration, no initiator variable; then the scripted Runtime's state root.
    let _isolated = Isolated::new();
    let (temp, state, _place) = state_root();
    let _state_root = use_runtime_state_root(&state);
    let root = install_root(temp.path(), 35);
    let _program = authoring::test_place::set(root.join("runtime").join("actinglab.exe"));
    let a = App::new(A);
    let runtime = ScriptedRuntime::start(&state, move |epoch| {
        vec![
            // key home: one status read before its press, then its lease refused.
            ScriptedConnection::new().request(status_at(epoch, vec![a.status(held())])),
            ScriptedConnection::new().request(lease_refused),
            // key back: its own path's status read, the one read, then its lease refused.
            ScriptedConnection::new().request(status_at(epoch, vec![a.status(held())])),
            ScriptedConnection::new().request(lease_refused),
            // text: its lease alone.
            ScriptedConnection::new().request(lease_refused),
        ]
    });

    for line in [
        ["--json", "key", "home", "--instance", A],
        ["--json", "key", "back", "--instance", A],
        ["--json", "text", "hello", "--instance", A],
    ] {
        let exit = printed(&line);
        assert_eq!(exit.code, 1, "{line:?}: the lease refused");
        let shown = exit.line.expect("a line");
        assert_eq!(
            shown["details"]["input_outcome"]["input_stage"], "not_submitted",
            "{line:?}: nothing pressed: {shown}"
        );
    }

    let record = runtime.finish();
    assert!(record.unscripted.is_empty(), "a connection beyond the five");
    let [home_read, home_lease, back_read, back_lease, text_lease] = &record.connections[..] else {
        panic!("five connections");
    };
    for read in [home_read, back_read] {
        assert_eq!(operations(read), wire(&[STATUS]), "one status read");
    }
    for lease in [home_lease, back_lease, text_lease] {
        assert_eq!(lease.requests.len(), HANDSHAKE.len() + 1, "the lease alone");
    }
    assert!(
        record.connections.iter().all(|connection| connection
            .count(|operation| matches!(operation, RuntimeOperation::RealtimeControl { .. }))
            == 0),
        "nothing judged after a press that was not sent"
    );
}

#[test]
fn realtime_s5_f3_an_old_runtime_asks_nothing_after_a_press() {
    let _guard = env_lock();
    let (temp, state, place) = state_root();
    let old = install_root(temp.path(), 34);
    // A Runtime that expects no connection: one made is recorded as unscripted.
    let runtime = ScriptedRuntime::start(&state, |_| Vec::new());
    let mut ports = Ports::new(temp.path().join("look"));

    for root in [Some(old.as_path()), None] {
        // A normal takeover's press, whose own status read showed the takeover; a key's or a do's,
        // which read none.
        for shown in [Seen::TakenOver(takeover_id(DEADLINE)), Seen::NotRead] {
            let seen = press_seen(&place, root, shown);
            assert!(matches!(seen, Seen::NotServed), "{seen:?}");
            for press in presses() {
                let pressed = Ok(press.clone());
                let judged_now = judged_after(true, &place, &seen);
                let answered = answer_after_press(pressed, no_look(), judged_now, &mut ports)
                    .expect("the press's answer");
                assert_eq!(text(&answered), text(&press), "byte for byte");
            }
            refuse_settle_timings(&place, &seen, Some("still_ms")).expect("nothing to check");
            let done = do_answer();
            let answered = answer_unlooked(Ok(done.clone()), Some((place.clone(), seen)), true)
                .expect("as before");
            assert_eq!(text(&answered), text(&done), "byte for byte");
        }
    }
    assert!(ports.framed.is_empty() && ports.settled.is_empty());
    let record = runtime.finish();
    assert!(
        record.connections.is_empty() && record.unscripted.is_empty(),
        "nothing read or sent for the presses"
    );
}

/// A tap's failure after its input went out: its proxy did not close.
fn tap_failure() -> CliError {
    CliError::device("the input proxy did not close: closed").with_details(json!({
        "input_outcome": {
            "input_stage": "committed",
            "input_receipt": Value::Null,
            "close_stage": "failed",
            "close_error": "closed",
        },
        "touch_backend_warnings": ["the instance's status could not be read"],
    }))
}

/// A `do --capture`'s failure after its press: the page it waited for did not arrive.
fn do_failure() -> CliError {
    CliError::safety_blocked(
        SharedCode::LabArrivalTimeout.as_str(),
        "the action was performed, but no frame sampled after it matched the requested page",
        &["arrival_page"],
    )
    .with_details(json!({
        "req_id": "req-neutral",
        "state": "failed",
        "instance": A,
        "executed": true,
        "effect": "performed",
        "failure": {"stage": "arrival", "code": SharedCode::LabArrivalTimeout.as_str()},
        "arrival": {"page": BATTLE_PAGE, "samples": []},
    }))
}

/// The members `error`'s details gained after `own`'s, which they keep first, each as it was.
fn gained(error: &CliError, own: &Value) -> Vec<String> {
    let details = error.details.as_ref().expect("its details");
    let members = members_of(details);
    let kept = members_of(own);
    assert_eq!(members[..kept.len()], kept[..], "{details}");
    for member in &kept {
        assert_eq!(details[member], own[member], "{member} as it was");
    }
    members[kept.len()..].to_vec()
}

#[test]
fn realtime_s5_f4_a_tap_that_failed_after_its_input_is_judged_and_keeps_its_failure() {
    let _guard = env_lock();
    let (temp, state, place) = state_root();
    let a = App::new(A);
    let runtime = ScriptedRuntime::start(&state, move |epoch| {
        vec![
            ScriptedConnection::new().request(completed(judged(paused_once()))),
            ScriptedConnection::new()
                .request(fell_short(judged(unconfirmed()), "realtime_unconfirmed")),
            // A refusal while the hold still stands: no judgement.
            ScriptedConnection::new()
                .request(denied("realtime_hold_missing"))
                .request(status_at(epoch, vec![a.status(held())])),
        ]
    });
    let mut ports = Ports::new(temp.path().join("look"));
    let seen = Seen::TakenOver(takeover_id(DEADLINE));
    let failure = tap_failure();
    let own = failure.details.clone().expect("the failure's details");

    // Judged and paused: the tap's own failure, realtime and the paused look after its details.
    let judged_now = judged_after(true, &place, &seen);
    let paused = answer_after_press(Err(failure.clone()), no_look(), judged_now, &mut ports)
        .expect_err("the tap's own failure");
    assert_eq!(paused.code, failure.code, "{}", paused.message);
    assert_eq!(paused.class, failure.class);
    assert_eq!(gained(&paused, &own), ["realtime", "look"]);
    let details = paused.details.clone().expect("its details");
    assert_eq!(details["realtime"], paused_view(), "{details}");
    assert!(details["look"]["path"].is_string(), "{details}");
    assert!(details["look"]["still"].is_null(), "{details}");
    // Its line: the tap's code, exit 1.
    let exit = own_line::exit(&CliResult::err("tap".to_owned(), paused, true));
    assert_eq!(exit.code, 1);
    let line = exit.line.expect("the failure's line");
    assert_eq!(line["outcome"]["code"], failure.code.as_str(), "{line}");
    assert_eq!(line["details"]["realtime"], paused_view(), "{line}");

    // The judgement fell short: still the tap's code, the judgement's in realtime_outcome.
    let judged_now = judged_after(true, &place, &seen);
    let short = answer_after_press(Err(failure.clone()), no_look(), judged_now, &mut ports)
        .expect_err("the tap's own failure");
    assert_eq!(short.code, failure.code, "{}", short.message);
    assert_eq!(
        gained(&short, &own),
        ["realtime", "look", "realtime_outcome"]
    );
    let details = short.details.clone().expect("its details");
    assert_eq!(
        details["realtime"]["judgement"]["press"], "pause",
        "{details}"
    );
    assert_eq!(
        details["realtime_outcome"]["code"], "realtime_unconfirmed",
        "{details}"
    );

    // No judgement (the Runtime refused it, the hold standing): its refusal in realtime_outcome.
    let judged_now = judged_after(true, &place, &seen);
    let refused = answer_after_press(Err(failure.clone()), no_look(), judged_now, &mut ports)
        .expect_err("the tap's own failure");
    assert_eq!(refused.code, failure.code, "{}", refused.message);
    assert_eq!(gained(&refused, &own), ["realtime_outcome"]);
    let details = refused.details.clone().expect("its details");
    assert_eq!(
        details["realtime_outcome"]["code"], "realtime_hold_missing",
        "{details}"
    );

    // A tap surely not sent asks nothing: its failure as it was.
    let judged_now = judged_after(false, &place, &seen);
    let unsent = answer_after_press(Err(failure.clone()), no_look(), judged_now, &mut ports)
        .expect_err("the tap's own failure");
    assert_eq!(
        (unsent.code, unsent.message, unsent.details),
        (failure.code, failure.message, failure.details)
    );

    assert_eq!(
        ports.framed,
        [32, 56],
        "the paused frame, the unconfirmed one's last"
    );
    let record = runtime.finish();
    assert!(
        record.unscripted.is_empty(),
        "a connection beyond the three"
    );
    for connection in &record.connections {
        assert_eq!(
            realtime_asked(connection),
            [(A.to_owned(), id_of(DEADLINE), RealtimeAction::AfterPress)],
            "one after-press each, under the takeover id"
        );
    }
}

#[test]
fn realtime_s5_f5_a_do_that_failed_after_its_press_is_judged_and_keeps_its_failure() {
    let _guard = env_lock();
    let (temp, state, place) = state_root();
    let runtime = ScriptedRuntime::start(&state, |_| {
        vec![ScriptedConnection::new().request(completed(judged(paused_once())))]
    });
    let mut ports = Ports::new(temp.path().join("look"));
    let seen = Seen::TakenOver(takeover_id(DEADLINE));
    let failure = do_failure();
    let own = failure.details.clone().expect("the failure's details");

    // Pressed, then the page did not arrive: judged once, its own code and details kept.
    let judged_now = judged_after(true, &place, &seen);
    let error = answer_after_press(Err(failure.clone()), no_look(), judged_now, &mut ports)
        .expect_err("the do's own failure");
    assert_eq!(error.code, failure.code, "{}", error.message);
    assert_eq!(error.class, failure.class);
    assert_eq!(error.blocked_by, failure.blocked_by);
    assert_eq!(gained(&error, &own), ["realtime", "look"]);
    let details = error.details.clone().expect("its details");
    assert_eq!(details["realtime"], paused_view(), "{details}");
    assert!(details["look"]["path"].is_string(), "{details}");
    let exit = own_line::exit(&CliResult::err("do".to_owned(), error, true));
    assert_eq!(exit.code, 1);
    let line = exit.line.expect("the failure's line");
    assert_eq!(
        line["outcome"]["code"],
        SharedCode::LabArrivalTimeout.as_str(),
        "{line}"
    );

    // A do surely not sent (its operation not performed, refused before it): nothing asked.
    let unsent = answer_unlooked(Err(failure.clone()), Some((place.clone(), seen)), false)
        .expect_err("the do's own failure");
    assert_eq!(
        (unsent.code, unsent.message, unsent.details),
        (failure.code, failure.message, failure.details)
    );

    assert_eq!(ports.framed, [32], "the paused frame");
    let record = runtime.finish();
    assert!(record.unscripted.is_empty(), "a connection beyond the one");
    let [judged_once] = &record.connections[..] else {
        panic!("one connection");
    };
    assert_eq!(operations(judged_once), wire(&[REALTIME]), "judged once");
}

#[test]
fn realtime_s5_f6_only_a_refusal_or_an_unsent_request_is_surely_not_sent() {
    let _guard = env_lock();
    let (temp, state, _place) = state_root();
    let a = App::new(A);
    let runtime = ScriptedRuntime::start(&state, move |epoch| {
        vec![
            // The Runtime refused the request: surely not performed.
            ScriptedConnection::new().request(denied("invalid_request")),
            // The Runtime took it and failed it: it may have been performed.
            ScriptedConnection::new().request(move |request: &RuntimeRequest| {
                ScriptedAnswer::failed(
                    request,
                    RuntimeReceiptState::Failed,
                    RuntimeErrorProjection::new(RuntimeErrorCode::RuntimeUnavailable, false)
                        .with_receipt_values(Outcome::new(RuntimeErrorCode::RuntimeUnavailable)),
                )
            }),
            // Answered: no failure to judge.
            ScriptedConnection::new().request(status_at(epoch, vec![a.status(None)])),
        ]
    });
    let read = || RuntimeClient::connect(crate::lab_client_config(&state)).and_then(|c| c.status());

    let refused = read().expect_err("the refusal");
    assert!(!may_have_been_sent(&refused), "{refused}");
    let failed = read().expect_err("the failure");
    assert!(may_have_been_sent(&failed), "{failed}");
    read().expect("the status");
    let record = runtime.finish();
    assert!(
        record.unscripted.is_empty(),
        "a connection beyond the three"
    );

    // No Runtime to send to: nothing was sent.
    let nowhere = temp.path().join("no-runtime");
    fs::create_dir_all(&nowhere).expect("a state root without a Runtime");
    let unsent = RuntimeClient::connect(crate::lab_client_config(&nowhere))
        .and_then(|client| client.status())
        .expect_err("no Runtime");
    assert!(!may_have_been_sent(&unsent), "{unsent}");
}
