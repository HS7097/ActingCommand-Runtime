// SPDX-License-Identifier: AGPL-3.0-only

//! #503 MEM-3 (0.12.108; register §1.573; `contracts/emulator-control.md`, "Rungs" and "Commit
//! headroom and spacing"): the recovery ladder's emulator-restart rung asks the start gate before
//! its Start, through the one gate function the automatic starts call. On an instance its idle wake
//! can bring back (the idle check plans for it, a startup package, `start_emulator` on, no fence,
//! and the idle planner holding it active, rested or woken after `stop_emulator`) it asks after its
//! Stop; held, the emulator stays stopped, the instance sleeps after `stop_emulator` (relief's own
//! hand-off, kept in `host.idle_state`), the rung is failed with `recovery_ladder_interrupted`
//! caused by what held it and the climb ends as an interrupted climb; the wake is an automatic
//! start, which waits at the gate and in the turn. On any other instance it asks before its Stop;
//! held, it is skipped with `recovery_rung_skipped_start_held` and stops nothing. A pass stamps the
//! spacing at once.
//!
//! Every host here takes #503 MEM's commit seam (`with_commit_sample_for_test`: the value a test
//! sets, or scripted reads in order, each read counted), the Runtime's manual clock, internet
//! access and the scripted emulators of `gate_idle1p` (emulator-controlled from their start), stuck
//! recovery as the defaults file has it (on), every ladder starting at its third rung, the emulator
//! restart, and respecting no cool-down, so a test drills an instance twice, and the emulator watch
//! off. The rung is reached by a person's device drill (`DrillRecoveryLadder`), waited out as the
//! drill gates wait for one. The manual clock moves a second before a drill's Stop, so the Stop's
//! records come after the start's. Every wait returns as soon as what it waits for has happened;
//! `GATE_WAIT` only bounds a broken run. No clock is read in this file.

use super::emulator_controller::stopped_state;
use super::gate_369_s6c::{GATE_WAIT, connectivity, control, of_request, send, stop};
use super::gate_idle1p::{emulator_starts, kept_rows, stops, x_state};
use super::instance_workers::{ladder_end_code, ladder_finished, phases, wait_until};
use super::*;
use crate::codes::HostCode;
use crate::host::{CommitReadForTest, CommitSampleForTest};
use crate::idle_action::IdlePlan;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    EmulatorInstanceAction, FactScalar, RecoveryDrillMode, RecoveryLadderOutcome, RecoveryRung,
    RecoveryRungOutcome, RuntimeConfigManifest, RuntimeLifecyclePhase, RuntimePayload,
};
use actingcommand_host_metrics::{CommitSample, HostMetricsCode, NetworkConnectivity};
use actingcommand_runtime_config::{
    DefaultsFile, annotate_settable, mechanism_rows, render_parameters,
};
use serde_json::{Value, json};

const A: &str = "mem3.instance.a";
const B: &str = "mem3.instance.b";
const C: &str = "mem3.instance.c";
const GIB: u64 = 1 << 30;
/// The scripted commit limit.
const LIMIT: u64 = 100 * GIB;
/// `emulator_control.start_commit_reserve_bytes`'s default.
const RESERVE: u64 = 17_179_869_184;
/// `emulator_control.start_spacing_ms`'s default.
const SPACING_MS: u64 = 30_000;
/// How often the start gate reads the commit while it holds a claim (#503 MEM).
const GATE_READ_MS: u64 = 5_000;
/// The manual clock's Unix reading at the start.
const NOW: u64 = 1_000_000;
const MINUTE_MS: u64 = 60_000;
/// How far the manual clock moves before a drill, as a real host's clock moves between a start's
/// records and a Stop's.
const LATER_MS: u64 = 1_000;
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
struct Commit {
    available: Arc<AtomicU64>,
    reads: Arc<AtomicUsize>,
    seam: CommitSampleForTest,
}

fn commit_at(bytes: u64) -> Commit {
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

fn reads(commit: &Commit) -> usize {
    commit.reads.load(Ordering::Acquire)
}

fn id_text(instance: InstanceId) -> String {
    match serde_json::to_value(instance).expect("instance id encodes") {
        Value::String(text) => text,
        other => panic!("an instance id is a string: {other}"),
    }
}

/// The configuration actingd assembles over the defaults file: each instance of `entries` names
/// `start_emulator` and its idle action; the `emulator_control` section names the watch off and
/// the members of `section` (an object); every ladder starts at the third rung, the emulator
/// restart, and respects no cool-down.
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
    emulator_control["watch_enabled"] = json!(false);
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
fn mem3_host(
    root: &TempDir,
    clock: &Arc<ManualRuntimeClock>,
    commit: &Commit,
    instances: &[(&str, InstanceId, &Arc<FakeState>, Option<&str>)],
    section: Value,
    adjust: impl FnOnce(RuntimeHostConfig) -> RuntimeHostConfig,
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
        Arc::new(FakeProvider::from_entries(provided)),
    )
    .expect("runtime host")
}

/// A person's device drill of `alias`'s ladder, waited out as the drill gates wait for one: its
/// `recovery_ladder_finished` recorded and its key released. The ladder's own records.
fn drill(host: &RuntimeHost, alias: &str, connection: u64) -> Vec<PersistedEvent> {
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
    let ladder = queued.ladder_request_id;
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

/// The emulator rung's `recovery_rung_finished` among `events`: its result and its outcome.
fn emulator_rung(events: &[PersistedEvent]) -> (RecoveryRungOutcome, Option<Outcome>) {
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
fn held_before_the_stop(events: &[PersistedEvent]) -> Outcome {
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
fn restarted(events: &[PersistedEvent]) -> bool {
    let (result, outcome) = emulator_rung(events);
    let gate = |outcome: &Outcome| {
        outcome.is(HostCode::RecoveryRungSkippedStartHeld)
            || outcome.is(HostCode::RecoveryLadderInterrupted)
    };
    result != RecoveryRungOutcome::Skipped && !outcome.as_ref().is_some_and(gate)
}

/// `outcome` is `recovery_emulator_start_commit_short` with the read `available` and the reserve.
fn assert_commit_short(outcome: &Outcome, available: u64) {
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
fn assert_ladder_end(events: &[PersistedEvent], severity: EventSeverity, code: HostCode) {
    let (finished, result, _) = ladder_finished(events).expect("the ladder's end");
    assert_eq!(result, RecoveryLadderOutcome::Exhausted);
    assert_eq!(finished.severity(), severity);
    assert_eq!(ladder_end_code(finished), Some(code.as_str()));
}

/// One `runtime.failed` record of the start gate.
struct GateRecord {
    instance: Option<InstanceId>,
    outcome: Outcome,
}

/// The start gate's `runtime.failed` records of `code`, in ledger order.
fn gate_records(host: &RuntimeHost, code: HostCode) -> Vec<GateRecord> {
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
fn gate_count(host: &RuntimeHost) -> usize {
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
fn await_started(host: &RuntimeHost, alias: &str) -> Vec<Outcome> {
    await_lines(host, &format!("{alias} started"), |lines| {
        lines
            .iter()
            .any(|line| of_alias(line, HostCode::EmulatorAutostartStarted, alias))
    })
}

/// When the latest emulator Start returned, as the spacing reads it (a pass of the rung's ask
/// stamps it too).
fn stamp(host: &RuntimeHost) -> Option<u64> {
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
// 20 000, and A sleeps. With the spacing passed, the rung's ask passes and stamps the spacing at
// once, at the pass's time, without any Start; C's automatic start, whose turn comes 1 s later,
// waits out the spacing from that pass: held at 29 999 ms after it, started at 30 000 ms.
#[test]
fn mem3_3_the_spacing_holds_the_rung_and_a_pass_stamps_it() {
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

    // A pass stamps the spacing at once.
    clock.advance(SPACING_MS);
    let passed_at = LATER_MS + 10_000 + SPACING_MS;
    assert!(
        host.rung_start_held_for_test(C)
            .expect("the rung's ask")
            .is_none(),
        "the gate is open"
    );
    assert_eq!(
        stamp(&host),
        Some(passed_at),
        "the pass stamped the spacing"
    );

    // C's automatic start waits the spacing from the pass.
    clock.advance(LATER_MS);
    stop(&host, C, 7_304);
    let before = reads(&commit);
    assert_eq!(host.enqueue_emulator_autostart().expect("enqueue"), 1);
    wait_until("C's first read", || reads(&commit) > before);
    assert_eq!(emulator_starts(&c_state), 1, "the person's Start alone");
    let before = reads(&commit);
    clock.advance(SPACING_MS - LATER_MS - 1);
    wait_until("C's read at 29 999 ms", || reads(&commit) > before);
    assert_eq!(emulator_starts(&c_state), 1, "held at 29 999 ms");
    clock.advance(1);
    await_started(&host, C);
    assert_eq!(emulator_starts(&c_state), 2, "the automatic Start");
    assert_eq!(stamp(&host), Some(passed_at + SPACING_MS));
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
// relief's hand-off does not take, so the rung asks before its Stop and is skipped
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
