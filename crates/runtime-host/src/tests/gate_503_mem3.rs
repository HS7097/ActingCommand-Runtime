// SPDX-License-Identifier: AGPL-3.0-only

//! #503 MEM-3 (0.12.108; register §1.573; `contracts/emulator-control.md`, "Rungs" and "Commit
//! headroom and spacing"): the recovery ladder's emulator-restart rung asks the start gate before
//! its Start, through the one gate function the automatic starts call. On an instance its idle wake
//! can bring back (the idle check plans for it, its idle plan may stop its emulator, which needs a
//! startup package and `start_emulator` on, no fence, and the idle planner holding it active,
//! rested or woken after `stop_emulator`) it asks after its Stop; held, the emulator stays stopped,
//! the instance sleeps after `stop_emulator` (relief's own hand-off, kept in `host.idle_state`),
//! the rung is failed with `recovery_ladder_interrupted` caused by what held it and the climb ends
//! as an interrupted climb; the wake is an automatic start, which waits at the gate and in the
//! turn. On any other instance it asks before its Stop; held, it is skipped with
//! `recovery_rung_skipped_start_held` and stops nothing. Fix round 1: a pass marks the rung's Start
//! under way until it returns (across the Stop too where the rung asked before it); meanwhile no
//! automatic start goes on and no other rung passes, and the spacing counts from the Start's
//! return. The pass itself stamps nothing. A Start that goes on although the gate held it, because
//! the idle planner would not take the stopped instance, is told
//! (`recovery_emulator_start_hand_off_refused`).
//!
//! Every host here takes #503 MEM's commit seam (`with_commit_sample_for_test`: the value a test
//! sets, or scripted reads in order, each read counted), the Runtime's manual clock, internet
//! access and the scripted emulators of `gate_idle1p` (emulator-controlled from their start), stuck
//! recovery as the defaults file has it (on), every ladder starting at its third rung, the emulator
//! restart, and respecting no cool-down, so a test drills an instance twice, and the emulator watch
//! off (but in 14, which starts it). The rung is reached by a person's device drill
//! (`DrillRecoveryLadder`), waited out as the drill gates wait for one. The manual clock moves a second
//! before a drill's Stop, so the Stop's records come after the start's. A rung is held
//! just before its Stop or its Start by the host's test hook (`run_before_rung_control_for_test`)
//! until the test lets it go, so what happens while it is under way is the test's to
//! drive, not a thread's to win. Every wait returns as soon as what it waits for has happened;
//! `GATE_WAIT` only bounds a broken run. No clock is read in this file.

use super::emulator_controller::{ScriptedControl, stopped_state};
use super::gate_369_s6c::{
    GATE_WAIT, connectivity, control, head, instance_status, of_request, send, stop,
};
use super::gate_503_emu_unstop::{instance_zero, stop_wait_expired};
use super::gate_idle1p::{emulator_starts, idle_records, kept_rows, stops, x_state};
use super::instance_workers::{ladder_end_code, ladder_finished, phases, wait_until};
use super::*;
use crate::codes::HostCode;
use crate::host::{CommitReadForTest, CommitSampleForTest};
use crate::idle_action::IdlePlan;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    ConfigSettingChange, EmulatorInstanceAction, EmulatorRunningState, FactScalar,
    RecoveryDrillMode, RecoveryLadderOutcome, RecoveryRung, RecoveryRungOutcome, RequestId,
    RuntimeConfigManifest, RuntimeLifecyclePhase, RuntimePayload,
};
use actingcommand_device::DeviceProcessPresence;
use actingcommand_device::codes::DeviceStage;
use actingcommand_host_metrics::{CommitSample, HostMetricsCode, NetworkConnectivity};
use actingcommand_runtime_config::{
    DefaultsFile, annotate_settable, idle, instance_key, mechanism_rows, render_parameters,
};
use actingcommand_scheduler::ClaimKind;
use serde_json::{Value, json};

const A: &str = "mem3.instance.a";
pub(super) const B: &str = "mem3.instance.b";
pub(super) const C: &str = "mem3.instance.c";
pub(super) const GIB: u64 = 1 << 30;
/// The scripted commit limit.
pub(super) const LIMIT: u64 = 100 * GIB;
/// `emulator_control.start_commit_reserve_bytes`'s default.
pub(super) const RESERVE: u64 = 17_179_869_184;
/// The `emulator_control.start_spacing_ms` the hosts here name (`mem3_manifest`).
pub(super) const SPACING_MS: u64 = 30_000;
/// How often the start gate reads the commit while it holds a claim (#503 MEM).
pub(super) const GATE_READ_MS: u64 = 5_000;
/// The manual clock's Unix reading at the start.
pub(super) const NOW: u64 = 1_000_000;
const MINUTE_MS: u64 = 60_000;
/// How far the manual clock moves before a drill, as a real host's clock moves between a start's
/// records and a Stop's.
pub(super) const LATER_MS: u64 = 1_000;
/// The idle actions of the instances here.
const STOP: &str = "stop_emulator";
const CLOSE: &str = "close_app";
/// The start gate's three codes (#503 MEM).
const GATE_CODES: [HostCode; 3] = [
    HostCode::EmulatorAutostartCommitShort,
    HostCode::EmulatorAutostartCommitReady,
    HostCode::EmulatorAutostartCommitUnknown,
];

/// The commit seam: the first reads answer `script` in order (`Some` an available commit of
/// `LIMIT`, `None` a failed read, `performance_memory_status_failed`), every later one `available`
/// of `LIMIT`; each read is counted in `reads`.
pub(super) struct Commit {
    pub(super) available: Arc<AtomicU64>,
    pub(super) reads: Arc<AtomicUsize>,
    pub(super) seam: CommitSampleForTest,
}

pub(super) fn commit_at(bytes: u64) -> Commit {
    commit_scripted(Vec::new(), bytes)
}

fn commit_scripted(script: Vec<Option<u64>>, then: u64) -> Commit {
    let available = Arc::new(AtomicU64::new(then));
    let read_count = Arc::new(AtomicUsize::new(0));
    let script = std::sync::Mutex::new(VecDeque::from(script));
    let (now, counted) = (Arc::clone(&available), Arc::clone(&read_count));
    let seam: CommitSampleForTest = Arc::new(move || -> CommitReadForTest {
        counted.fetch_add(1, Ordering::AcqRel);
        let scripted = script.lock().expect("commit script").pop_front();
        match scripted {
            Some(None) => Err(HostMetricsCode::PerformanceMemoryStatusFailed.code()),
            Some(Some(bytes)) => Ok(CommitSample {
                limit_bytes: LIMIT,
                available_bytes: bytes,
            }),
            None => Ok(CommitSample {
                limit_bytes: LIMIT,
                available_bytes: now.load(Ordering::Acquire),
            }),
        }
    });
    Commit {
        available,
        reads: read_count,
        seam,
    }
}

pub(super) fn reads(commit: &Commit) -> usize {
    commit.reads.load(Ordering::Acquire)
}

fn id_text(instance: InstanceId) -> String {
    match serde_json::to_value(instance).expect("instance id encodes") {
        Value::String(text) => text,
        other => panic!("an instance id is a string: {other}"),
    }
}

/// The configuration actingd assembles over the defaults file: each instance of `entries` names
/// `start_emulator` and its idle action; the `emulator_control` section names the watch off (unless
/// `section` names it) and the members of `section` (an object); every ladder starts at the third
/// rung, the emulator restart, and respects no cool-down. #503 MEM-4 (0.12.120): the section's
/// `start_ramp_reserve_bytes` is 0 unless `section` names it, so that the gate is this file's,
/// the reserve alone; the share of the emulators just started is `gate_503_mem4`'s. #503 MEM-5
/// (0.12.191): its `start_spacing_ms` is `SPACING_MS` unless `section` names it, since the shipped
/// two minutes last as long as a waiting claim's key.
fn mem3_manifest(entries: &[(InstanceId, &str)], section: Value) -> RuntimeConfigManifest {
    let ids = entries
        .iter()
        .map(|(instance, _)| id_text(*instance))
        .collect::<Vec<_>>();
    let instances = entries
        .iter()
        .map(|(instance, action)| {
            json!({
                "instance_id": id_text(*instance),
                "start_emulator": true,
                "idle": {"action": action}
            })
        })
        .collect::<Vec<_>>();
    let mut emulator_control = section;
    if emulator_control.get("watch_enabled").is_none() {
        emulator_control["watch_enabled"] = json!(false);
    }
    if emulator_control.get("start_ramp_reserve_bytes").is_none() {
        emulator_control["start_ramp_reserve_bytes"] = json!(0);
    }
    if emulator_control.get("start_spacing_ms").is_none() {
        emulator_control["start_spacing_ms"] = json!(SPACING_MS);
    }
    let file = json!({
        "instances": instances,
        "emulator_control": emulator_control,
        "recovery_ladder": {
            "trigger_defaults": {"start_rung": 3, "respect_cooldown": false}
        }
    });
    let (_, defaults) = DefaultsFile::shipped().expect("the defaults file parses");
    let mut parameters = render_parameters(&mechanism_rows(), &ids, &defaults, &file, &|_| None)
        .expect("the sections resolve");
    annotate_settable(&mut parameters).expect("every key is in the key table");
    RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters,
    }
}

/// A started host of `instances` (alias, id, scripted device, idle action) on `clock`, with the
/// commit seam of `commit` and internet access. Every instance is configured to have its emulator
/// started by the Runtime; one with an idle action names it and `start_emulator` in the
/// configuration and has a startup package, one without names neither and has none. `section`
/// adds to the `emulator_control` section and `adjust` to the host's configuration.
pub(super) fn mem3_host(
    root: &TempDir,
    clock: &Arc<ManualRuntimeClock>,
    commit: &Commit,
    instances: &[(&str, InstanceId, &Arc<FakeState>, Option<&str>)],
    section: Value,
    adjust: impl FnOnce(RuntimeHostConfig) -> RuntimeHostConfig,
) -> RuntimeHost {
    mem3_host_providing(
        root,
        clock,
        commit,
        instances,
        section,
        adjust,
        |provider| provider,
    )
}

/// [`mem3_host`]'s host, its fake provider first adjusted by `provide` (EMU-HANG H8: a scripted
/// read of where the emulator host program runs).
pub(super) fn mem3_host_providing(
    root: &TempDir,
    clock: &Arc<ManualRuntimeClock>,
    commit: &Commit,
    instances: &[(&str, InstanceId, &Arc<FakeState>, Option<&str>)],
    section: Value,
    adjust: impl FnOnce(RuntimeHostConfig) -> RuntimeHostConfig,
    provide: impl FnOnce(FakeProvider) -> FakeProvider,
) -> RuntimeHost {
    let package_path = root.path().join("mem3-startup-package.zip");
    fs::write(&package_path, neutral_contained_task_package(true)).expect("write startup package");
    let startup = ContainedTaskRequest::new(package_path.to_string_lossy().into_owned())
        .and_then(|request| request.with_response_deadline_ms(60_000))
        .expect("startup package request");
    let (read, _reads) = connectivity(Vec::new(), NetworkConnectivity::Internet);
    let aliases = instances
        .iter()
        .map(|(alias, ..)| (*alias).to_owned())
        .collect::<Vec<_>>();
    let idle = instances
        .iter()
        .filter_map(|(_, instance, _, action)| action.map(|action| (*instance, action)))
        .collect::<Vec<_>>();
    let startup_packages = instances
        .iter()
        .filter(|(.., action)| action.is_some())
        .map(|(alias, ..)| ((*alias).to_owned(), startup.clone()))
        .collect::<BTreeMap<_, _>>();
    let host_config = config(root)
        .with_runtime_clock(clock.clone())
        .with_emulator_autostart(aliases)
        .with_network_connectivity_for_test(read)
        .with_commit_sample_for_test(Arc::clone(&commit.seam))
        .with_startup_packages(startup_packages)
        .with_config_manifest(mem3_manifest(&idle, section));
    let provided = instances
        .iter()
        .map(|(alias, instance, state, _)| ((*alias).to_owned(), *instance, Arc::clone(state)))
        .collect::<Vec<_>>();
    RuntimeHost::start(
        adjust(host_config),
        Arc::new(provide(FakeProvider::from_entries(provided))),
    )
    .expect("runtime host")
}

/// A person's device drill of `alias`'s ladder, waited out as the drill gates wait for one: its
/// `recovery_ladder_finished` recorded and its key released. The ladder's own records.
pub(super) fn drill(host: &RuntimeHost, alias: &str, connection: u64) -> Vec<PersistedEvent> {
    let ladder = drill_sent(host, alias, connection);
    drill_ended(host, alias, ladder)
}

/// A person's device drill of `alias`'s ladder, sent: its receipt, completed once the drill is
/// admitted and its claim queued, names the ladder's request.
pub(super) fn drill_sent(host: &RuntimeHost, alias: &str, connection: u64) -> RequestId {
    let receipt = send(
        host,
        RuntimeOperation::DrillRecoveryLadder {
            instance_alias: alias.to_owned(),
            mode: RecoveryDrillMode::Device,
        },
        connection,
    );
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    let Some(RuntimeResult::RecoveryLadderDrillQueued { drill: queued }) = receipt.result() else {
        panic!("a drill's receipt names the drill: {receipt:?}");
    };
    queued.ladder_request_id
}

/// The drill `ladder` of `alias`, waited out: its `recovery_ladder_finished` recorded and the
/// instance's key released. The ladder's own records.
pub(super) fn drill_ended(
    host: &RuntimeHost,
    alias: &str,
    ladder: RequestId,
) -> Vec<PersistedEvent> {
    wait_until("the drill's end and its release", || {
        ladder_finished(&of_request(host, ladder)).is_some()
            && host
                .instance_claims_for_test(alias)
                .expect("instance claims")
                .0
                .is_none()
    });
    of_request(host, ladder)
}

/// The next emulator control `action` of any emulator-restart rung waits, just before it is driven
/// (on the ladder's worker, which holds the instance's key and admission guard), until the test
/// lets it go: the first receiver says it got there, the sender lets it go.
pub(super) fn hold_rung_before(
    host: &RuntimeHost,
    action: EmulatorInstanceAction,
) -> (mpsc::Receiver<()>, mpsc::Sender<()>) {
    let (at_tx, at_rx) = mpsc::channel::<()>();
    let (go_tx, go_rx) = mpsc::channel::<()>();
    host.run_before_rung_control_for_test(
        action,
        Box::new(move || {
            let _ = at_tx.send(());
            let _ = go_rx.recv_timeout(GATE_WAIT);
        }),
    )
    .expect("the rung's hook");
    (at_rx, go_tx)
}

/// The next automatic start's claim, once granted and holding its instance's key, waits before its
/// first check until the test lets it go: the first receiver says it got there, the sender lets it
/// go.
fn hold_claim_granted(host: &RuntimeHost) -> (mpsc::Receiver<()>, mpsc::Sender<()>) {
    let (at_tx, at_rx) = mpsc::channel::<()>();
    let (go_tx, go_rx) = mpsc::channel::<()>();
    host.run_when_autostart_claim_granted_for_test(Box::new(move || {
        let _ = at_tx.send(());
        let _ = go_rx.recv_timeout(GATE_WAIT);
    }))
    .expect("the claim's hook");
    (at_rx, go_tx)
}

/// One `ConfigureSettings` of `key` to `value`, as the Lab's `config set` sends it; completed.
fn configure_key(host: &RuntimeHost, key: &str, value: Value, connection: u64) {
    let receipt = send(
        host,
        RuntimeOperation::ConfigureSettings {
            changes: vec![ConfigSettingChange {
                key: key.to_owned(),
                value: Some(value),
            }],
            expected_version: None,
        },
        connection,
    );
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
}

/// The emulator rung's `recovery_rung_finished` among `events`: its result and its outcome.
pub(super) fn emulator_rung(events: &[PersistedEvent]) -> (RecoveryRungOutcome, Option<Outcome>) {
    phases(events)
        .into_iter()
        .find_map(|(_, phase)| match phase {
            RuntimeLifecyclePhase::RecoveryRungFinished {
                rung: RecoveryRung::EmulatorRestart,
                rung_result,
                outcome,
                ..
            } => Some((rung_result, outcome)),
            _ => None,
        })
        .expect("the emulator rung's end")
}

/// The first cause of `outcome`, which must have one.
fn cause(outcome: &Outcome) -> Outcome {
    outcome
        .causes()
        .first()
        .map(|link| link.outcome().clone())
        .unwrap_or_else(|| panic!("a cause: {outcome:?}"))
}

/// The emulator rung's outcome among `events`, failed with `recovery_ladder_interrupted`: what held
/// its Start.
fn held_after_the_stop(events: &[PersistedEvent]) -> Outcome {
    let (result, outcome) = emulator_rung(events);
    assert_eq!(result, RecoveryRungOutcome::Failed, "{outcome:?}");
    let outcome = outcome.expect("the rung's outcome");
    assert!(
        outcome.is(HostCode::RecoveryLadderInterrupted),
        "{outcome:?}"
    );
    cause(&outcome)
}

/// The emulator rung's outcome among `events`, skipped with `recovery_rung_skipped_start_held`:
/// what held its Start.
pub(super) fn held_before_the_stop(events: &[PersistedEvent]) -> Outcome {
    let (result, outcome) = emulator_rung(events);
    assert_eq!(result, RecoveryRungOutcome::Skipped, "{outcome:?}");
    let outcome = outcome.expect("the rung's outcome");
    assert!(
        outcome.is(HostCode::RecoveryRungSkippedStartHeld),
        "{outcome:?}"
    );
    cause(&outcome)
}

/// Whether the emulator rung among `events` restarted the emulator as before this slice: neither
/// skipped nor ended by the gate.
pub(super) fn restarted(events: &[PersistedEvent]) -> bool {
    let (result, outcome) = emulator_rung(events);
    let gate = |outcome: &Outcome| {
        outcome.is(HostCode::RecoveryRungSkippedStartHeld)
            || outcome.is(HostCode::RecoveryLadderInterrupted)
    };
    result != RecoveryRungOutcome::Skipped && !outcome.as_ref().is_some_and(gate)
}

/// `outcome` is `recovery_emulator_start_commit_short` with the read `available` and the reserve.
pub(super) fn assert_commit_short(outcome: &Outcome, available: u64) {
    assert!(
        outcome.is(HostCode::RecoveryEmulatorStartCommitShort),
        "{outcome:?}"
    );
    assert_eq!(
        outcome.value("commit_available_bytes"),
        Some(&json!(available))
    );
    assert_eq!(outcome.value("commit_limit_bytes"), Some(&json!(LIMIT)));
    assert_eq!(outcome.value("commit_reserve_bytes"), Some(&json!(RESERVE)));
}

/// The ladder's end among `events`: exhausted, at `severity`, with `code` as its outcome.
pub(super) fn assert_ladder_end(
    events: &[PersistedEvent],
    severity: EventSeverity,
    code: HostCode,
) {
    let (finished, result, _) = ladder_finished(events).expect("the ladder's end");
    assert_eq!(result, RecoveryLadderOutcome::Exhausted);
    assert_eq!(finished.severity(), severity);
    assert_eq!(ladder_end_code(finished), Some(code.as_str()));
}

/// One `runtime.failed` record of the start gate.
pub(super) struct GateRecord {
    pub(super) instance: Option<InstanceId>,
    pub(super) outcome: Outcome,
}

/// The start gate's `runtime.failed` records of `code`, in ledger order.
pub(super) fn gate_records(host: &RuntimeHost, code: HostCode) -> Vec<GateRecord> {
    host.query_persisted_events_for_test(EventQuery::default())
        .expect("ledger events")
        .iter()
        .filter_map(|event| match event.payload() {
            EventPayload::Runtime(RuntimePayload::Failed(record)) if record.outcome().is(code) => {
                Some(GateRecord {
                    instance: event.links().instance_id().copied(),
                    outcome: record.outcome().clone(),
                })
            }
            _ => None,
        })
        .collect()
}

/// How many records of the start gate's three codes the ledger holds.
pub(super) fn gate_count(host: &RuntimeHost) -> usize {
    GATE_CODES
        .iter()
        .map(|code| gate_records(host, *code).len())
        .sum()
}

/// The report lines once `done` holds for them (none is taken); when they do not in time, the
/// panic names the wait and every line it saw, by its code and its instance.
fn await_lines(host: &RuntimeHost, what: &str, done: impl Fn(&[Outcome]) -> bool) -> Vec<Outcome> {
    let reports = host.emulator_autostart_reports();
    if let Some(lines) = reports.await_lines_for_test(done, GATE_WAIT) {
        return lines;
    }
    let seen = reports
        .await_lines_for_test(|_| true, GATE_WAIT)
        .unwrap_or_default()
        .iter()
        .map(|line| {
            format!(
                "{}@{}",
                line.code().as_str(),
                line.value("alias").and_then(Value::as_str).unwrap_or("-")
            )
        })
        .collect::<Vec<_>>();
    panic!("{what}: not reported in time; the lines seen: {seen:?}");
}

fn of_alias(line: &Outcome, code: HostCode, alias: &str) -> bool {
    line.is(code) && line.value("alias") == Some(&json!(alias))
}

/// The report lines once the automatic start of `alias` was reported started.
pub(super) fn await_started(host: &RuntimeHost, alias: &str) -> Vec<Outcome> {
    await_lines(host, &format!("{alias} started"), |lines| {
        lines
            .iter()
            .any(|line| of_alias(line, HostCode::EmulatorAutostartStarted, alias))
    })
}

/// When the latest emulator Start returned, as the spacing reads it (a pass of the rung's ask
/// stamps it too).
pub(super) fn stamp(host: &RuntimeHost) -> Option<u64> {
    host.emulator_start_returned_for_test()
        .expect("the start gate's memory")
}

/// A plan evaluated at `at` with a task due now: the instance's wake is due.
const fn due_plan(at: u64) -> IdlePlan {
    IdlePlan {
        evaluated_at_unix_ms: at,
        due_now: true,
        next_wake_unix_ms: None,
        reading_due_unix_ms: None,
    }
}

fn plans(entries: &[(&str, IdlePlan)]) -> BTreeMap<String, IdlePlan> {
    entries
        .iter()
        .map(|(alias, plan)| ((*alias).to_owned(), *plan))
        .collect()
}

/// The `host.idle_state` row of `alias`, closed after `action`, its wake `wake` when one is kept.
fn kept(alias: &str, action: &str, wake: Option<u64>) -> BTreeMap<String, FactScalar> {
    let mut row = BTreeMap::from([
        (
            "instance_alias".to_owned(),
            FactScalar::String(alias.to_owned()),
        ),
        ("action".to_owned(), FactScalar::String(action.to_owned())),
    ]);
    if let Some(at) = wake {
        row.insert("wake_at_unix_ms".to_owned(), FactScalar::TimestampMs(at));
    }
    row
}

/// The wake of `alias`, asleep after `stop_emulator`, is due: its automatic start's claim, whose one
/// status read before its Start finds the emulator stopped, is queued, and the claim's first read of
/// the commit is awaited.
fn wake(host: &RuntimeHost, state: &FakeState, commit: &Commit, alias: &str, at: u64) {
    state.emulator.script_read(stopped_state());
    let before = reads(commit);
    host.check_idle_instances_for_test(&plans(&[(alias, due_plan(at))]))
        .expect("the idle check");
    wait_until("the wake's first read of the commit", || {
        reads(commit) > before
    });
}

// A rung held after its Stop. A's idle wake can bring it back (stop_emulator, a startup package,
// start_emulator, no fence, active in the idle planner), and the host's available commit is 8 GiB,
// below the 16 GiB reserve. A's drill: its rung stops the emulator and does not start it again; the
// rung is failed with recovery_ladder_interrupted caused by recovery_emulator_start_commit_short
// (the read, the limit, the reserve), the ladder exhausted at warning as an interrupted climb; the
// rung's read is the episode's first short one, so emulator_autostart_commit_short is written once,
// under A. A sleeps after stop_emulator, kept in host.idle_state (no plan, so no wake yet). A second
// drill now finds A asleep after stop_emulator, a phase relief's hand-off does not take: its rung
// asks before its Stop and is skipped, stopping nothing. A's wake is an automatic start: the gate
// holds it at its first read with no second short line, and at the reserve it starts, with
// emulator_autostart_commit_ready under A.
#[test]
fn mem3_1_a_rung_held_after_its_stop_leaves_the_instance_asleep_and_its_wake_waits_at_the_gate() {
    let root = TempDir::new().expect("tempdir");
    let a = instance_id();
    let a_state = x_state();
    let clock = Arc::new(ManualRuntimeClock::new(NOW, 0));
    let commit = commit_at(8 * GIB);
    let host = mem3_host(
        &root,
        &clock,
        &commit,
        &[(A, a, &a_state, Some(STOP))],
        json!({}),
        |config| config,
    );
    clock.advance(LATER_MS);

    let events = drill(&host, A, 7_101);
    assert_eq!(
        (stops(&a_state), emulator_starts(&a_state)),
        (1, 0),
        "the rung's Stop and no Start"
    );
    assert_commit_short(&held_after_the_stop(&events), 8 * GIB);
    assert_ladder_end(
        &events,
        EventSeverity::Warning,
        HostCode::RecoveryLadderInterrupted,
    );
    let shorts = gate_records(&host, HostCode::EmulatorAutostartCommitShort);
    let [short] = &shorts[..] else {
        panic!("one emulator_autostart_commit_short");
    };
    assert_eq!(short.instance, Some(a), "under the rung's instance");
    assert_eq!(short.outcome.value("alias"), Some(&json!(A)));
    assert_eq!(
        kept_rows(&host),
        Some(vec![kept(A, STOP, None)]),
        "A sleeps after stop_emulator"
    );
    assert_eq!(stamp(&host), None, "a held ask stamps nothing");

    // Asleep after stop_emulator: no wake can be relied on for the rung, which is skipped.
    let again = drill(&host, A, 7_102);
    assert_commit_short(&held_before_the_stop(&again), 8 * GIB);
    assert_eq!(stops(&a_state), 1, "nothing stopped again");

    // The wake waits at the gate in the open episode, then starts at the reserve.
    wake(&host, &a_state, &commit, A, NOW + LATER_MS);
    assert_eq!(emulator_starts(&a_state), 0, "the wake held at the gate");
    commit.available.store(RESERVE, Ordering::Release);
    clock.advance(GATE_READ_MS);
    let lines = await_started(&host, A);
    assert!(
        lines
            .iter()
            .any(|line| of_alias(line, HostCode::EmulatorAutostartCommitReady, A)),
        "{lines:?}"
    );
    assert_eq!(emulator_starts(&a_state), 1, "the wake's Start");
    assert_eq!(
        gate_records(&host, HostCode::EmulatorAutostartCommitShort).len(),
        1,
        "one short line for the episode"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// The turn. C's automatic start holds the start turn at the gate (the commit 8 GiB short); the
// commit is then 20 GiB, ample, and A's drill comes: its rung, after its Stop, is held because C's
// claim holds the turn, reading nothing (recovery_emulator_start_behind_another, no retry_after_ms,
// no commit values), and A sleeps. C's next read passes and C starts; A's wake then waits the
// spacing after C's Start and starts 30 s after it, never two Starts within 30 s.
#[test]
fn mem3_2_a_rung_never_starts_while_an_automatic_start_holds_the_turn() {
    let root = TempDir::new().expect("tempdir");
    let (a, c) = (instance_id(), instance_id());
    let (a_state, c_state) = (x_state(), x_state());
    let clock = Arc::new(ManualRuntimeClock::new(NOW, 0));
    let commit = commit_at(8 * GIB);
    let host = mem3_host(
        &root,
        &clock,
        &commit,
        &[(A, a, &a_state, Some(STOP)), (C, c, &c_state, None)],
        json!({}),
        |config| config,
    );
    clock.advance(LATER_MS);
    stop(&host, C, 7_201);
    assert_eq!(host.enqueue_emulator_autostart().expect("enqueue"), 1);
    await_lines(&host, "C's short line", |lines| {
        lines
            .iter()
            .any(|line| of_alias(line, HostCode::EmulatorAutostartCommitShort, C))
    });

    commit.available.store(20 * GIB, Ordering::Release);
    let before = reads(&commit);
    let events = drill(&host, A, 7_202);
    assert_eq!(reads(&commit), before, "the rung read nothing");
    assert_eq!((stops(&a_state), emulator_starts(&a_state)), (1, 0));
    let held = held_after_the_stop(&events);
    assert!(
        held.is(HostCode::RecoveryEmulatorStartBehindAnother),
        "{held:?}"
    );
    assert_eq!(held.value("retry_after_ms"), None, "the turn held it");
    assert_eq!(held.value("commit_available_bytes"), None);
    assert_eq!(kept_rows(&host), Some(vec![kept(A, STOP, None)]));

    // C's next read passes: C starts at 6 s.
    clock.advance(GATE_READ_MS);
    await_started(&host, C);
    let c_started = LATER_MS + GATE_READ_MS;
    assert_eq!(stamp(&host), Some(c_started), "C's Start");

    // A's wake waits the spacing after C's Start, then starts.
    wake(&host, &a_state, &commit, A, NOW + c_started);
    assert_eq!(emulator_starts(&a_state), 0, "held by the spacing");
    clock.advance(SPACING_MS);
    await_started(&host, A);
    assert_eq!(
        stamp(&host),
        Some(c_started + SPACING_MS),
        "A's Start 30 s after C's"
    );
    assert_eq!(
        gate_records(&host, HostCode::EmulatorAutostartCommitShort).len(),
        1,
        "C's short line alone"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// The spacing. A person starts C's emulator (it stamps the spacing at 1 s); A's drill 10 s later is
// held after its Stop by the spacing, recovery_emulator_start_behind_another with retry_after_ms
// 20 000, and A sleeps. With the spacing passed, the rung's ask passes and (fix round 1) stamps
// nothing: the spacing counts from Starts that returned, and the pass's mark of a Start under way
// ends with the ask here. C's automatic start, whose turn comes 1 s later, goes on at its first
// read, and its Start is the stamp.
#[test]
fn mem3_3_the_spacing_holds_the_rung_and_a_pass_alone_stamps_nothing() {
    let root = TempDir::new().expect("tempdir");
    let (a, c) = (instance_id(), instance_id());
    let (a_state, c_state) = (x_state(), x_state());
    let clock = Arc::new(ManualRuntimeClock::new(NOW, 0));
    let commit = commit_at(32 * GIB);
    let host = mem3_host(
        &root,
        &clock,
        &commit,
        &[(A, a, &a_state, Some(STOP)), (C, c, &c_state, None)],
        json!({}),
        |config| config,
    );
    clock.advance(LATER_MS);
    stop(&host, C, 7_301);
    let started_by_hand = control(&host, C, EmulatorInstanceAction::Start, 7_302);
    assert_eq!(
        started_by_hand.state(),
        RuntimeReceiptState::Completed,
        "{started_by_hand:?}"
    );
    assert_eq!(stamp(&host), Some(LATER_MS), "the person's Start");

    clock.advance(10_000);
    let events = drill(&host, A, 7_303);
    assert_eq!((stops(&a_state), emulator_starts(&a_state)), (1, 0));
    let held = held_after_the_stop(&events);
    assert!(
        held.is(HostCode::RecoveryEmulatorStartBehindAnother),
        "{held:?}"
    );
    assert_eq!(
        held.value("retry_after_ms"),
        Some(&json!(SPACING_MS - 10_000))
    );
    assert_eq!(held.value("commit_available_bytes"), None);
    assert_eq!(kept_rows(&host), Some(vec![kept(A, STOP, None)]));

    // A pass alone stamps nothing.
    clock.advance(SPACING_MS);
    assert!(
        host.rung_start_held_for_test(C)
            .expect("the rung's ask")
            .is_none(),
        "the gate is open"
    );
    assert_eq!(stamp(&host), Some(LATER_MS), "still the person's Start");

    // C's automatic start goes on at its first read.
    clock.advance(LATER_MS);
    let started_at = LATER_MS + 10_000 + SPACING_MS + LATER_MS;
    stop(&host, C, 7_304);
    assert_eq!(host.enqueue_emulator_autostart().expect("enqueue"), 1);
    await_started(&host, C);
    assert_eq!(emulator_starts(&c_state), 2, "the automatic Start");
    assert_eq!(stamp(&host), Some(started_at), "C's Start");
    assert_eq!(gate_count(&host), 0, "the spacing alone tells nothing");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// An instance no wake can bring back: B has no idle action and no startup package. With the
// commit 8 GiB, B's drill: its rung asks the gate before its Stop and is skipped with
// recovery_rung_skipped_start_held caused by recovery_emulator_start_commit_short; nothing is
// stopped or started, nothing sleeps, and the ladder, every rung skipped, ends exhausted as before.
#[test]
fn mem3_4_an_instance_no_wake_can_bring_back_is_skipped_before_its_stop() {
    let root = TempDir::new().expect("tempdir");
    let b = instance_id();
    let b_state = x_state();
    let clock = Arc::new(ManualRuntimeClock::new(NOW, 0));
    let commit = commit_at(8 * GIB);
    let host = mem3_host(
        &root,
        &clock,
        &commit,
        &[(B, b, &b_state, None)],
        json!({}),
        |config| config,
    );
    clock.advance(LATER_MS);

    let events = drill(&host, B, 7_401);
    assert_eq!(
        (stops(&b_state), emulator_starts(&b_state)),
        (0, 0),
        "nothing stopped or started"
    );
    assert_commit_short(&held_before_the_stop(&events), 8 * GIB);
    assert_ladder_end(
        &events,
        EventSeverity::Error,
        HostCode::RecoveryLadderExhausted,
    );
    assert!(
        kept_rows(&host).unwrap_or_default().is_empty(),
        "nothing sleeps"
    );
    let shorts = gate_records(&host, HostCode::EmulatorAutostartCommitShort);
    let [short] = &shorts[..] else {
        panic!("one emulator_autostart_commit_short");
    };
    assert_eq!(short.instance, Some(b));
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// The gate open as before this slice. With the reserve 0 nothing is read, and with the reads
// failing the gate tells emulator_autostart_commit_unknown once for the failing streak and holds
// nothing: in both, A's drill (asked after its Stop) and B's 30 s later (asked before its Stop)
// each stop and start their emulator, and neither rung is skipped or ended by the gate.
#[test]
fn mem3_5_reserve_0_or_a_failed_read_restarts_as_today() {
    for (what, section, script, unread) in [
        (
            "the reserve 0",
            json!({"start_commit_reserve_bytes": 0}),
            Vec::new(),
            true,
        ),
        ("failed reads", json!({}), vec![None, None], false),
    ] {
        let root = TempDir::new().expect("tempdir");
        let (a, b) = (instance_id(), instance_id());
        let (a_state, b_state) = (x_state(), x_state());
        let clock = Arc::new(ManualRuntimeClock::new(NOW, 0));
        let commit = commit_scripted(script, GIB);
        let host = mem3_host(
            &root,
            &clock,
            &commit,
            &[(A, a, &a_state, Some(STOP)), (B, b, &b_state, None)],
            section,
            |config| config,
        );
        clock.advance(LATER_MS);

        let events = drill(&host, A, 7_501);
        assert_eq!(
            (stops(&a_state), emulator_starts(&a_state)),
            (1, 1),
            "{what}: A's Stop and Start"
        );
        assert!(restarted(&events), "{what}: A's rung restarted");
        clock.advance(SPACING_MS);
        let events = drill(&host, B, 7_502);
        assert_eq!(
            (stops(&b_state), emulator_starts(&b_state)),
            (1, 1),
            "{what}: B's Stop and Start"
        );
        assert!(restarted(&events), "{what}: B's rung restarted");

        if unread {
            assert_eq!(reads(&commit), 0, "{what}: nothing read");
            assert_eq!(gate_count(&host), 0, "{what}: nothing told");
        } else {
            assert_eq!(reads(&commit), 2, "{what}: one read for each rung");
            let unknown = gate_records(&host, HostCode::EmulatorAutostartCommitUnknown);
            let [record] = &unknown[..] else {
                panic!("{what}: one emulator_autostart_commit_unknown");
            };
            assert_eq!(record.instance, Some(a), "{what}: under the first asker");
            assert_eq!(gate_count(&host), 1, "{what}: nothing else told");
        }
        assert!(host.fatal_error().expect("runtime health").is_none());
        host.close().expect("close host");
    }
}

// An entry-blocked instance. A is blocked at its entry (as a scheduled run's failure there blocks
// it) and the commit is 8 GiB: its drill's rung is held after its Stop and A sleeps after
// stop_emulator, still blocked (an interrupted climb is no failure of the game). A's wake starts it
// through the gate at the reserve, its startup package runs on the key the start hands it, and its
// success ends the block.
#[test]
fn mem3_6_an_entry_blocked_instance_sleeps_and_its_wake_through_the_gate_ends_the_block() {
    let root = TempDir::new().expect("tempdir");
    let a = instance_id();
    let a_state = x_state();
    let clock = Arc::new(ManualRuntimeClock::new(NOW, 0));
    let commit = commit_at(8 * GIB);
    let host = mem3_host(
        &root,
        &clock,
        &commit,
        &[(A, a, &a_state, Some(STOP))],
        json!({}),
        |config| config,
    );
    host.block_entry_for_test(A, "mem3.task.a", NOW)
        .expect("A blocked at its entry");
    clock.advance(LATER_MS);

    let events = drill(&host, A, 7_601);
    assert_eq!((stops(&a_state), emulator_starts(&a_state)), (1, 0));
    assert_commit_short(&held_after_the_stop(&events), 8 * GIB);
    assert_eq!(kept_rows(&host), Some(vec![kept(A, STOP, None)]));
    assert!(
        host.entry_block_for_test(A)
            .expect("A's entry block")
            .is_some(),
        "still blocked while asleep"
    );

    wake(&host, &a_state, &commit, A, NOW + LATER_MS);
    assert_eq!(emulator_starts(&a_state), 0, "the wake held at the gate");
    commit.available.store(RESERVE, Ordering::Release);
    clock.advance(GATE_READ_MS);
    await_started(&host, A);
    wait_until("the startup package's success ends the block", || {
        host.entry_block_for_test(A)
            .expect("A's entry block")
            .is_none()
    });
    assert_eq!(emulator_starts(&a_state), 1);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// The fifth condition: an instance asleep after close_app. A start after an older build that kept
// no idle state restores A closed after close_app, owing its wake to the start. With the commit
// 8 GiB, A's drill reaches the rung while the gate would hold its Start: A's planner phase is one
// relief's hand-off does not take (and, since fix round 1, close_app is an idle action that may not
// stop its emulator, which mem3_12 shows alone), so the rung asks before its Stop and is skipped
// (recovery_rung_skipped_start_held caused by recovery_emulator_start_commit_short), nothing stopped,
// A kept closed after close_app as it was. With the commit at 32 GiB, a second drill restarts A's
// emulator as before this slice.
#[test]
fn mem3_7_an_instance_asleep_after_close_app_is_skipped_before_its_stop_and_restarts_with_the_gate_open()
 {
    let root = TempDir::new().expect("tempdir");
    let a = instance_id();
    let clock = Arc::new(ManualRuntimeClock::new(NOW, 0));
    let commit = commit_at(8 * GIB);
    let older = mem3_host(
        &root,
        &clock,
        &commit,
        &[(A, a, &x_state(), Some(CLOSE))],
        json!({}),
        RuntimeHostConfig::with_idle_state_unkept_for_test,
    );
    older.close().expect("close the older build");
    clock.advance(MINUTE_MS);
    let started_at = NOW + MINUTE_MS;
    let a_state = x_state();
    let host = mem3_host(
        &root,
        &clock,
        &commit,
        &[(A, a, &a_state, Some(CLOSE))],
        json!({}),
        |config| config,
    );
    assert_eq!(
        kept_rows(&host),
        Some(vec![kept(A, CLOSE, Some(started_at))]),
        "A restored closed after close_app"
    );
    clock.advance(LATER_MS);

    let events = drill(&host, A, 7_701);
    assert_eq!(
        (stops(&a_state), emulator_starts(&a_state)),
        (0, 0),
        "nothing stopped"
    );
    assert_commit_short(&held_before_the_stop(&events), 8 * GIB);
    assert_eq!(
        kept_rows(&host),
        Some(vec![kept(A, CLOSE, Some(started_at))]),
        "A closed as it was"
    );

    commit.available.store(32 * GIB, Ordering::Release);
    let events = drill(&host, A, 7_702);
    assert_eq!(
        (stops(&a_state), emulator_starts(&a_state)),
        (1, 1),
        "restarted with the gate open"
    );
    assert!(restarted(&events), "the rung restarted as before");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

/// `held`, what held a rung, is `recovery_emulator_start_behind_another` without `retry_after_ms`:
/// held as behind another start under way, not by the spacing.
pub(super) fn assert_behind_a_start_under_way(held: &Outcome) {
    assert!(
        held.is(HostCode::RecoveryEmulatorStartBehindAnother),
        "{held:?}"
    );
    assert_eq!(held.value("retry_after_ms"), None, "{held:?}");
    assert_eq!(held.value("commit_available_bytes"), None, "{held:?}");
}

/// With A's or B's rung held just before its Start and C's emulator stopped by a person: C's
/// automatic start, its turn taken, reads the commit and is held, telling nothing.
pub(super) fn automatic_start_held(
    host: &RuntimeHost,
    commit: &Commit,
    c_state: &FakeState,
    connection: u64,
) {
    stop(host, C, connection);
    let before = reads(commit);
    host.enqueue_emulator_autostart().expect("enqueue");
    wait_until("C's first read", || reads(commit) > before);
    assert_eq!(
        emulator_starts(c_state),
        0,
        "C held while the rung's Start has not returned"
    );
    assert_eq!(
        gate_count(host),
        0,
        "held as the spacing holds: nothing told"
    );
}

/// The rung's Start returned at 1 s and stamped the spacing: C's automatic start is held at
/// 29 999 ms after it and starts at 30 000 ms.
pub(super) fn automatic_start_spaced_from_the_rung(
    host: &RuntimeHost,
    clock: &ManualRuntimeClock,
    commit: &Commit,
    c_state: &FakeState,
) {
    assert_eq!(
        stamp(host),
        Some(LATER_MS),
        "the rung's Start returned at 1 s"
    );
    assert_eq!(emulator_starts(c_state), 0, "C held by the spacing");
    let before = reads(commit);
    clock.advance(SPACING_MS - 1);
    wait_until("C's read at 29 999 ms", || reads(commit) > before);
    assert_eq!(emulator_starts(c_state), 0, "held at 29 999 ms");
    clock.advance(1);
    await_started(host, C);
    assert_eq!(emulator_starts(c_state), 1, "C's Start");
    assert_eq!(
        stamp(host),
        Some(LATER_MS + SPACING_MS),
        "30 s after the rung's Start returned"
    );
}

// Fix round 1, ruling 1: a rung under way, asked after its Stop. A's idle wake can bring it back,
// B's cannot, C has its emulator started by the Runtime; the commit is 32 GiB. A's drill: after its
// Stop its rung's ask passes, which stamps nothing, and the rung is held just before its Start.
// Meanwhile B's drill is skipped before its Stop with recovery_emulator_start_behind_another and
// no retry_after_ms, as a rung behind a turn is, stopping nothing; and C's automatic start, its
// turn taken, reads the commit and is held, telling nothing. A's Start then returns and stamps the
// spacing: C is held at 29 999 ms after it and starts at 30 000 ms.
#[test]
fn mem3_8_while_a_rung_asked_after_its_stop_is_starting_no_automatic_start_or_other_rung_passes() {
    let root = TempDir::new().expect("tempdir");
    let (a, b, c) = (instance_id(), instance_id(), instance_id());
    let (a_state, b_state, c_state) = (x_state(), x_state(), x_state());
    let clock = Arc::new(ManualRuntimeClock::new(NOW, 0));
    let commit = commit_at(32 * GIB);
    let host = mem3_host(
        &root,
        &clock,
        &commit,
        &[
            (A, a, &a_state, Some(STOP)),
            (B, b, &b_state, None),
            (C, c, &c_state, None),
        ],
        json!({}),
        |config| config,
    );
    clock.advance(LATER_MS);
    let (at, go) = hold_rung_before(&host, EmulatorInstanceAction::Start);
    let ladder = drill_sent(&host, A, 7_801);
    at.recv_timeout(GATE_WAIT)
        .expect("A's rung passed the gate after its Stop and is about to start");
    assert_eq!((stops(&a_state), emulator_starts(&a_state)), (1, 0));
    assert_eq!(stamp(&host), None, "the pass stamps nothing");

    let skipped = drill(&host, B, 7_802);
    assert_behind_a_start_under_way(&held_before_the_stop(&skipped));
    assert_eq!(stops(&b_state), 0, "B's rung stopped nothing");
    automatic_start_held(&host, &commit, &c_state, 7_803);

    go.send(()).expect("A's rung goes on");
    let events = drill_ended(&host, A, ladder);
    assert!(restarted(&events), "A's rung restarted");
    assert_eq!(emulator_starts(&a_state), 1, "A's Start");
    automatic_start_spaced_from_the_rung(&host, &clock, &commit, &c_state);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// Fix round 1, ruling 1: a rung under way, asked before its Stop. B's idle wake cannot bring it
// back; the commit is 32 GiB. B's drill: its rung's ask before the Stop passes, stamping nothing,
// and the mark of its Start under way holds across its Stop: the rung is held just before its
// Start with its emulator stopped. Meanwhile A's drill is held after its Stop with
// recovery_emulator_start_behind_another and no retry_after_ms, as a rung behind a turn is, and A
// sleeps after stop_emulator; and C's automatic start is held, telling nothing. B's Start then
// returns and stamps the spacing: C is held at 29 999 ms after it and starts at 30 000 ms.
#[test]
fn mem3_9_while_a_rung_asked_before_its_stop_is_stopping_and_starting_nothing_else_starts() {
    let root = TempDir::new().expect("tempdir");
    let (a, b, c) = (instance_id(), instance_id(), instance_id());
    let (a_state, b_state, c_state) = (x_state(), x_state(), x_state());
    let clock = Arc::new(ManualRuntimeClock::new(NOW, 0));
    let commit = commit_at(32 * GIB);
    let host = mem3_host(
        &root,
        &clock,
        &commit,
        &[
            (A, a, &a_state, Some(STOP)),
            (B, b, &b_state, None),
            (C, c, &c_state, None),
        ],
        json!({}),
        |config| config,
    );
    clock.advance(LATER_MS);
    let (at, go) = hold_rung_before(&host, EmulatorInstanceAction::Start);
    let ladder = drill_sent(&host, B, 7_901);
    at.recv_timeout(GATE_WAIT)
        .expect("B's rung passed the gate before its Stop, stopped and is about to start");
    assert_eq!((stops(&b_state), emulator_starts(&b_state)), (1, 0));
    assert_eq!(stamp(&host), None, "the pass stamps nothing");

    let slept = drill(&host, A, 7_902);
    assert_eq!((stops(&a_state), emulator_starts(&a_state)), (1, 0));
    assert_behind_a_start_under_way(&held_after_the_stop(&slept));
    assert_eq!(
        kept_rows(&host),
        Some(vec![kept(A, STOP, None)]),
        "A sleeps after stop_emulator"
    );
    automatic_start_held(&host, &commit, &c_state, 7_903);

    go.send(()).expect("B's rung goes on");
    let events = drill_ended(&host, B, ladder);
    assert!(restarted(&events), "B's rung restarted");
    assert_eq!(emulator_starts(&b_state), 1, "B's Start");
    automatic_start_spaced_from_the_rung(&host, &clock, &commit, &c_state);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// Fix round 1, ruling 1: no mark is left by a rung that failed before its Start. B's idle wake
// cannot bring it back, the commit is 32 GiB, and B's Stop fails (the tool exits non-zero, as
// gate_381b scripts it). B's drill: the ask before the Stop passes, the Stop fails and the rung
// with it, no Start, nothing stamped. Then another rung's ask passes, and C's automatic start goes
// on at its first read, its Start the first stamp.
#[test]
fn mem3_10_a_rung_that_failed_between_its_pass_and_its_start_leaves_no_mark() {
    let root = TempDir::new().expect("tempdir");
    let (b, c) = (instance_id(), instance_id());
    let (b_state, c_state) = (x_state(), x_state());
    let clock = Arc::new(ManualRuntimeClock::new(NOW, 0));
    let commit = commit_at(32 * GIB);
    let host = mem3_host(
        &root,
        &clock,
        &commit,
        &[(B, b, &b_state, None), (C, c, &c_state, None)],
        json!({}),
        |config| config,
    );
    clock.advance(LATER_MS);
    b_state.emulator.script_control(
        EmulatorInstanceAction::Stop,
        ScriptedControl::Failed {
            stage: DeviceStage::MumuManagerControlExit.location(),
            exit_code: Some(1),
            last_state: None,
            device_process_present: Some(DeviceProcessPresence::Unknown),
        },
    );

    let events = drill(&host, B, 8_001);
    assert_eq!(
        (stops(&b_state), emulator_starts(&b_state)),
        (1, 0),
        "the failed Stop and no Start"
    );
    let (result, outcome) = emulator_rung(&events);
    assert_eq!(result, RecoveryRungOutcome::Failed, "{outcome:?}");
    assert_eq!(stamp(&host), None, "nothing stamped");

    assert!(
        host.rung_start_held_for_test(C)
            .expect("another rung's ask")
            .is_none(),
        "another rung passes"
    );
    stop(&host, C, 8_002);
    assert_eq!(host.enqueue_emulator_autostart().expect("enqueue"), 1);
    await_started(&host, C);
    assert_eq!(stamp(&host), Some(LATER_MS), "C's Start, at its first read");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// The review's untested path, the one §1.561 left as a known limit: an instance woken after a stop
// of its emulator is handed back. A's idle wake can bring it back; the commit reads 8 GiB, then
// 32 GiB once, then 8 GiB. A's first drill is held after its Stop, and A sleeps after
// stop_emulator. A's wake: its claim, granted, waits until A's second drill is queued behind it,
// then passes the gate at its read of 32 GiB; its read of the emulator's status fails (none is
// scripted), so it ends without its Start and the key goes to the ladder behind it, A still woken
// after stop_emulator. That rung is held after its Stop (by the read of 8 GiB, or, should it ask
// before the ended claim left the turn, by that turn) and hands A back by relief's hand-off for a
// woken instance: no Start, no hand-off refused, and A owes its wake at the time it was woken (a
// later idle check may have woken it again already, at that same time). That wake then waits at
// the gate and starts at the reserve.
#[test]
fn mem3_11_an_instance_woken_after_a_stop_of_its_emulator_is_handed_back_owing_its_wake() {
    let root = TempDir::new().expect("tempdir");
    let a = instance_id();
    let a_state = x_state();
    let clock = Arc::new(ManualRuntimeClock::new(NOW, 0));
    let commit = commit_scripted(vec![Some(8 * GIB), Some(32 * GIB)], 8 * GIB);
    let host = mem3_host(
        &root,
        &clock,
        &commit,
        &[(A, a, &a_state, Some(STOP))],
        json!({}),
        |config| config,
    );
    clock.advance(LATER_MS);
    let woken_at = NOW + LATER_MS;

    let events = drill(&host, A, 8_101);
    assert_commit_short(&held_after_the_stop(&events), 8 * GIB);
    assert_eq!(kept_rows(&host), Some(vec![kept(A, STOP, None)]));

    let (granted, go) = hold_claim_granted(&host);
    host.check_idle_instances_for_test(&plans(&[(A, due_plan(woken_at))]))
        .expect("the idle check");
    granted
        .recv_timeout(GATE_WAIT)
        .expect("the wake's claim holds A's key");
    let ladder = drill_sent(&host, A, 8_102);
    let (holder, queued) = host.instance_claims_for_test(A).expect("A's claims");
    assert_eq!(holder, Some(ClaimKind::Autostart), "the wake's claim");
    assert!(
        queued.contains(&ClaimKind::Ladder),
        "the drill waits behind it: {queued:?}"
    );
    go.send(()).expect("the wake's claim goes on");

    // The ladder's end and its release; the owed wake's claim may take the key at once.
    wait_until("the second drill's end and its release", || {
        ladder_finished(&of_request(&host, ladder)).is_some()
            && host.instance_claims_for_test(A).expect("A's claims").0 != Some(ClaimKind::Ladder)
    });
    let events = of_request(&host, ladder);
    assert_eq!(
        (stops(&a_state), emulator_starts(&a_state)),
        (2, 0),
        "two Stops and no Start"
    );
    let held = held_after_the_stop(&events);
    assert!(
        held.is(HostCode::RecoveryEmulatorStartCommitShort)
            || held.is(HostCode::RecoveryEmulatorStartBehindAnother),
        "{held:?}"
    );
    assert!(
        gate_records(&host, HostCode::RecoveryEmulatorStartHandOffRefused).is_empty(),
        "the planner took A"
    );
    let rows = kept_rows(&host).expect("host.idle_state");
    let [row] = &rows[..] else {
        panic!("A's row alone: {rows:?}");
    };
    assert_eq!(
        row.get("action"),
        Some(&FactScalar::String(STOP.to_owned()))
    );
    assert_eq!(
        row.get("wake_at_unix_ms"),
        Some(&FactScalar::TimestampMs(woken_at)),
        "the wake owed at the time A was woken"
    );

    host.check_idle_instances_for_test(&plans(&[]))
        .expect("the idle check");
    wait_until("the owed wake's claim holds A's key", || {
        host.instance_claims_for_test(A).expect("A's claims").0 == Some(ClaimKind::Autostart)
    });
    assert_eq!(emulator_starts(&a_state), 0, "the wake held at the gate");
    a_state.emulator.script_read(stopped_state());
    commit.available.store(RESERVE, Ordering::Release);
    clock.advance(GATE_READ_MS);
    await_started(&host, A);
    assert_eq!(emulator_starts(&a_state), 1, "the wake's Start");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// Fix round 1, ruling 3: an instance whose idle plan may not stop its emulator. A's idle action is
// close_app; it has a startup package, start_emulator is on, no fence lies on it and the planner
// holds it active, so only relief's own condition fails. With the commit at 8 GiB, A's drill asks
// before its Stop and is skipped (recovery_rung_skipped_start_held caused by
// recovery_emulator_start_commit_short): nothing stopped or started, nothing asleep.
#[test]
fn mem3_12_an_instance_whose_idle_plan_may_not_stop_its_emulator_is_skipped_before_its_stop() {
    let root = TempDir::new().expect("tempdir");
    let a = instance_id();
    let a_state = x_state();
    let clock = Arc::new(ManualRuntimeClock::new(NOW, 0));
    let commit = commit_at(8 * GIB);
    let host = mem3_host(
        &root,
        &clock,
        &commit,
        &[(A, a, &a_state, Some(CLOSE))],
        json!({}),
        |config| config,
    );
    clock.advance(LATER_MS);

    let events = drill(&host, A, 8_201);
    assert_eq!(
        (stops(&a_state), emulator_starts(&a_state)),
        (0, 0),
        "nothing stopped or started"
    );
    assert_commit_short(&held_before_the_stop(&events), 8 * GIB);
    assert!(
        kept_rows(&host).unwrap_or_default().is_empty(),
        "nothing sleeps"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// Fix round 1, ruling 4: a Start that goes on although the gate held it is told. A's idle wake can
// bring it back when its drill's rung judges it before the Stop; the commit is 8 GiB. Held just
// before its Stop, a person sets A's own idle.action to close_app, an idle plan that may not stop
// its emulator (fix round 2: turning A's start_emulator off instead is refused by the
// configuration's check while A's action is stop_emulator): after the Stop the gate holds the
// Start, the hand-off asks again and the planner may no longer take A, so the rung starts the
// emulator as before this slice and restarts. One recovery_emulator_start_hand_off_refused, under A
// with its alias, caused by recovery_emulator_start_commit_short; nothing asleep; the Start stamps
// the spacing.
#[test]
fn mem3_13_a_start_the_gate_held_that_goes_on_because_the_hand_off_is_refused_is_told() {
    let root = TempDir::new().expect("tempdir");
    let a = instance_id();
    let a_state = x_state();
    let clock = Arc::new(ManualRuntimeClock::new(NOW, 0));
    let commit = commit_at(8 * GIB);
    let host = mem3_host(
        &root,
        &clock,
        &commit,
        &[(A, a, &a_state, Some(STOP))],
        json!({}),
        |config| config,
    );
    clock.advance(LATER_MS);
    let (at, go) = hold_rung_before(&host, EmulatorInstanceAction::Stop);
    let ladder = drill_sent(&host, A, 8_301);
    at.recv_timeout(GATE_WAIT)
        .expect("A's rung judged its wake and is about to stop");
    configure_key(
        &host,
        &instance_key(&id_text(a), idle::ACTION),
        json!(CLOSE),
        8_302,
    );
    go.send(()).expect("A's rung goes on");

    let events = drill_ended(&host, A, ladder);
    assert_eq!(
        (stops(&a_state), emulator_starts(&a_state)),
        (1, 1),
        "the Start went on"
    );
    assert!(restarted(&events), "the rung restarted as before");
    let refused = gate_records(&host, HostCode::RecoveryEmulatorStartHandOffRefused);
    let [record] = &refused[..] else {
        panic!("one recovery_emulator_start_hand_off_refused");
    };
    assert_eq!(record.instance, Some(a), "under A");
    assert_eq!(record.outcome.value("alias"), Some(&json!(A)));
    assert_commit_short(&cause(&record.outcome), 8 * GIB);
    assert!(
        kept_rows(&host).unwrap_or_default().is_empty(),
        "nothing sleeps"
    );
    assert_eq!(
        stamp(&host),
        Some(LATER_MS),
        "the Start stamped the spacing"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// A rung whose Stop did not confirm (production, 12-26). A's idle wake can bring it back, the
// commit is 8 GiB. A's drill: the Stop's readiness wait expires, the one read after it finds the
// old emulator running, and it is gone only in the rung's own wait for it, once ended by its
// process at the bound and once by itself. The rung is then held after its Stop and A sleeps after
// stop_emulator. The registry reads A's emulator off, its endpoint pending; the idle check does not
// take it for one started meanwhile (no instance_idle_action) and leaves A asleep; the watch, its
// poll reading the emulator stopped, requests and counts no restart.
#[test]
fn mem3_14_an_emulator_gone_in_the_rungs_own_wait_reads_off_and_is_left_to_its_wake() {
    for (what, processes) in [
        ("ended at the bound", Some(instance_zero(true))),
        ("gone by itself", None),
    ] {
        let root = TempDir::new().expect("tempdir");
        let a = instance_id();
        let a_state = x_state();
        *a_state
            .instance_processes
            .lock()
            .expect("the process table slot") = processes.clone();
        let clock = Arc::new(ManualRuntimeClock::new(NOW, 0));
        let commit = commit_at(8 * GIB);
        let host = mem3_host(
            &root,
            &clock,
            &commit,
            &[(A, a, &a_state, Some(STOP))],
            json!({"watch_enabled": true}),
            |config| config,
        );
        clock.advance(LATER_MS);
        stop_wait_expired(&a_state);
        if processes.is_none() {
            a_state.emulator.script_read(stopped_state());
        }
        let before = head(&host);

        let events = drill(&host, A, 8_401);
        assert_eq!(
            (stops(&a_state), emulator_starts(&a_state)),
            (1, 0),
            "{what}: the rung's Stop and no Start"
        );
        if let Some(processes) = &processes {
            assert_eq!(processes.ended(), vec![4_100], "{what}");
        }
        assert_commit_short(&held_after_the_stop(&events), 8 * GIB);
        assert!(
            matches!(
                instance_status(&host, A).emulator_state(),
                EmulatorRunningState::Off { .. }
            ),
            "{what}: the registry reads A's emulator off"
        );
        assert_eq!(
            a_state.emulator.bound_port(),
            None,
            "{what}: the endpoint pending"
        );

        host.check_idle_instances_for_test(&plans(&[]))
            .expect("the idle check");
        assert!(
            idle_records(&host, a, before).is_empty(),
            "{what}: A is not taken for awake"
        );
        assert_eq!(
            kept_rows(&host),
            Some(vec![kept(A, STOP, None)]),
            "{what}: A asleep after stop_emulator"
        );

        a_state.emulator.script_read(stopped_state());
        host.start_emulator_watch().expect("the watch starts");
        clock.advance(MINUTE_MS);
        host.await_emulator_watch_polls_for_test(1, GATE_WAIT)
            .expect("the watch's poll");
        assert_eq!(
            host.watch_requests_for_test(A).expect("the watch's count"),
            (0, 0),
            "{what}: no restart counted"
        );
        assert!(
            idle_records(&host, a, before).is_empty(),
            "{what}: no automatic start queued"
        );
        assert_eq!(emulator_starts(&a_state), 0, "{what}: A left to its wake");
        assert!(host.fatal_error().expect("runtime health").is_none());
        host.close().expect("close host");
    }
}
