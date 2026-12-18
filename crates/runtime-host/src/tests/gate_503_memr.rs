// SPDX-License-Identifier: AGPL-3.0-only

//! #503 MEM-R (0.12.105; register §1.561; `contracts/emulator-control.md`, "Relief below the start
//! gate"): when the host's available commit has stayed below the relief line in effect (the lesser
//! of `emulator_control.relief_commit_bytes` and `emulator_control.start_commit_reserve_bytes`) at
//! every sample for `emulator_control.relief_confirm_ms`, the Runtime stops one emulator that runs
//! nothing, by the idle plan's stop, and says so; the instance's wake then waits at the start gate
//! until the commit is back at the reserve.
//!
//! Every host here takes #503 MEM's commit seam (`with_commit_sample_for_test`: the value a test
//! sets, each read counted), the Runtime's manual clock, internet access, the scripted emulators of
//! `gate_idle1p` (emulator-controlled from their start, a startup package, `start_emulator` and the
//! idle action `stop_emulator` or `close_app`, no stuck recovery, the emulator watch off). Relief is
//! judged where a test asks (`relieve_commit_for_test`, as at a sample of the performance monitor),
//! with the plans the test gives. An entry block is set as a scheduled run's failure at its entry
//! sets one (`block_entry_for_test`). Every wait returns as soon as what it waits for has happened;
//! `GATE_WAIT` only bounds a broken run, and a wait for report lines that runs out names the lines
//! it saw. No clock is read in this file.
//!
//! Fix round 1 (rd-1123/brief-503-memr-fix1.md): relief's stop reads the commit once more on its
//! claim's key (ruling 4), so a seam may script its reads in order (`commit_scripted`); with no
//! emulator on nothing is told (ruling 5); the planner's shared conditions (ruling 3).
//!
//! #71 (a read no test asked for): the lease sweep (`lease_sweep_loop`, every 50 ms of real time)
//! runs the idle check at most once per second of the Runtime's clock, with the scheduler's plans,
//! none here. It wakes an instance asleep after `stop_emulator` once the wake its stop planned is
//! due on the Runtime's clock, and the wake's automatic start asks the start gate, which reads the
//! commit at once. With the plans' next task three minutes ahead, the wake of relief's stop (the
//! default lead of five minutes before that task) was due as soon as the stop had ended, so the
//! sweep's first check after a step of the clock woke the instance whenever real time placed it
//! after the stop: memr_8 counted a seventh read on a slow CI runner where it asserts six. The
//! plans' next task is now ten minutes ahead (`idle_plan`): the wake of relief's stop is five
//! minutes after the plan, later than any time a test here sets the clock to, so the sweep finds
//! no wake due whenever it runs, and an instance is woken only where a test asks (memr_3's due
//! plan). Every read is one a test makes or causes.

use super::emulator_controller::stopped_state;
use super::gate_369_s6c::{GATE_WAIT, connectivity, instance_scope, pause, resume, send};
use super::gate_idle1p::{emulator_starts, stops, x_state};
use super::instance_workers::wait_until;
use super::*;
use crate::codes::HostCode;
use crate::host::{CommitReadForTest, CommitSampleForTest};
use crate::idle_action::{IdleEnd, IdlePlan, IdlePlanner, IdleStep, IdleView};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    ConfigSettingChange, InstanceStuckRecovery, RuntimeConfigManifest, RuntimePayload,
};
use actingcommand_host_metrics::{CommitSample, HostMetricsCode, NetworkConnectivity};
use actingcommand_runtime_config::emulator_control::{RELIEF_COMMIT_BYTES, RELIEF_CONFIRM_MS};
use actingcommand_runtime_config::{
    AutoGaps, DefaultsFile, IdleAction, IdleConfig, annotate_settable, mechanism_rows,
    render_parameters,
};
use serde_json::{Value, json};

pub(super) const A: &str = "memr.instance.a";
pub(super) const B: &str = "memr.instance.b";
pub(super) const GIB: u64 = 1 << 30;
/// The scripted commit limit.
const LIMIT: u64 = 100 * GIB;
/// `emulator_control.start_commit_reserve_bytes`'s default.
const RESERVE: u64 = 17_179_869_184;
/// `emulator_control.relief_commit_bytes`'s default.
const RELIEF: u64 = 6_442_450_944;
/// `emulator_control.relief_confirm_ms`'s default.
pub(super) const CONFIRM_MS: u64 = 30_000;
/// How often the start gate reads the commit while it holds a claim (#503 MEM).
const GATE_READ_MS: u64 = 5_000;
/// The manual clock's Unix reading at the start.
pub(super) const NOW: u64 = 1_000_000;
const MINUTE_MS: u64 = 60_000;
/// The idle actions of the instances here.
const STOP: &str = "stop_emulator";
const CLOSE: &str = "close_app";
/// The relief's three codes.
const RELIEF_CODES: [HostCode; 3] = [
    HostCode::EmulatorStoppedCommitShort,
    HostCode::EmulatorReliefUnavailable,
    HostCode::EmulatorReliefEnded,
];

/// The commit seam: every read answers `available` of `LIMIT` (once a script, if any, is spent),
/// and is counted in `reads`.
pub(super) struct Commit {
    available: Arc<AtomicU64>,
    reads: Arc<AtomicUsize>,
    seam: CommitSampleForTest,
}

pub(super) fn commit_at(bytes: u64) -> Commit {
    commit_scripted(Vec::new(), bytes)
}

/// Fix round 1: a seam whose first reads answer `script` in order (`Some` an available commit of
/// `LIMIT`, `None` a failed read, `performance_memory_status_failed`), then `then` as
/// `commit_at`'s. Relief's reads come one after another (a sample's read, then the read on the
/// stop's key, then the next sample's once the test has seen the stop end), so the script follows
/// them whatever thread takes each.
fn commit_scripted(script: Vec<Option<u64>>, then: u64) -> Commit {
    let available = Arc::new(AtomicU64::new(then));
    let reads = Arc::new(AtomicUsize::new(0));
    let script = std::sync::Mutex::new(VecDeque::from(script));
    let (now, counted) = (Arc::clone(&available), Arc::clone(&reads));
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
        reads,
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
/// the members of `section` (an object).
fn relief_manifest(entries: &[(InstanceId, &str)], section: Value) -> RuntimeConfigManifest {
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
    let file = json!({"instances": instances, "emulator_control": emulator_control});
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
/// commit seam of `commit`, internet access, a startup package for each and `section` in the
/// `emulator_control` section.
pub(super) fn relief_host(
    root: &TempDir,
    clock: &Arc<ManualRuntimeClock>,
    commit: &Commit,
    instances: &[(&str, InstanceId, &Arc<FakeState>, &str)],
    section: Value,
) -> RuntimeHost {
    let package_path = root.path().join("memr-startup-package.zip");
    fs::write(&package_path, neutral_contained_task_package(true)).expect("write startup package");
    let startup = ContainedTaskRequest::new(package_path.to_string_lossy().into_owned())
        .and_then(|request| request.with_response_deadline_ms(60_000))
        .expect("startup package request");
    let (read, _reads) = connectivity(Vec::new(), NetworkConnectivity::Internet);
    let aliases = instances
        .iter()
        .map(|(alias, ..)| (*alias).to_owned())
        .collect::<Vec<_>>();
    let entries = instances
        .iter()
        .map(|(_, instance, _, action)| (*instance, *action))
        .collect::<Vec<_>>();
    let host_config = config(root)
        .with_runtime_clock(clock.clone())
        .with_stuck_recovery(
            aliases
                .iter()
                .map(|alias| {
                    (
                        alias.clone(),
                        InstanceStuckRecovery {
                            enabled: false,
                            cooldown_secs: 600,
                        },
                    )
                })
                .collect::<BTreeMap<_, _>>(),
        )
        .with_emulator_autostart(aliases.clone())
        .with_network_connectivity_for_test(read)
        .with_commit_sample_for_test(Arc::clone(&commit.seam))
        .with_startup_packages(
            aliases
                .iter()
                .map(|alias| (alias.clone(), startup.clone()))
                .collect::<BTreeMap<_, _>>(),
        )
        .with_config_manifest(relief_manifest(&entries, section));
    let provided = instances
        .iter()
        .map(|(alias, instance, state, _)| ((*alias).to_owned(), *instance, Arc::clone(state)))
        .collect::<Vec<_>>();
    RuntimeHost::start(host_config, Arc::new(FakeProvider::from_entries(provided)))
        .expect("runtime host")
}

/// A plan evaluated at `at` with no task due and the next one ten minutes later: an instance idle
/// between wakes some minutes apart, too close for its idle action to stop it by itself (the
/// default `idle.min_gap_ms` is 30 minutes). The wake relief's stop takes from it, five minutes
/// before that task (the default `idle.stop_emulator_wake_lead_ms`), is five minutes after `at`:
/// no test here sets the clock that far, so the lease sweep's idle check never finds it due (#71,
/// in the module's notes).
pub(super) const fn idle_plan(at: u64) -> IdlePlan {
    IdlePlan {
        evaluated_at_unix_ms: at,
        due_now: false,
        next_wake_unix_ms: Some(at + 10 * MINUTE_MS),
        reading_due_unix_ms: None,
    }
}

/// A plan evaluated at `at` with a task due now, as an instance blocked at its entry shows: its
/// candidates wait behind the block with no wake of their own.
const fn due_plan(at: u64) -> IdlePlan {
    IdlePlan {
        evaluated_at_unix_ms: at,
        due_now: true,
        next_wake_unix_ms: None,
        reading_due_unix_ms: None,
    }
}

pub(super) fn plans(entries: &[(&str, IdlePlan)]) -> BTreeMap<String, IdlePlan> {
    entries
        .iter()
        .map(|(alias, plan)| ((*alias).to_owned(), *plan))
        .collect()
}

pub(super) fn relieve(host: &RuntimeHost, plans: &BTreeMap<String, IdlePlan>) {
    host.relieve_commit_for_test(plans)
        .expect("relief at a sample");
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

/// One `runtime.failed` record of relief.
pub(super) struct ReliefRecord {
    instance: Option<InstanceId>,
    severity: EventSeverity,
    outcome: Outcome,
}

/// Relief's `runtime.failed` records of `code`, in ledger order.
pub(super) fn relief_records(host: &RuntimeHost, code: HostCode) -> Vec<ReliefRecord> {
    host.query_persisted_events_for_test(EventQuery::default())
        .expect("ledger events")
        .iter()
        .filter_map(|event| match event.payload() {
            EventPayload::Runtime(RuntimePayload::Failed(record)) if record.outcome().is(code) => {
                Some(ReliefRecord {
                    instance: event.links().instance_id().copied(),
                    severity: event.severity(),
                    outcome: record.outcome().clone(),
                })
            }
            _ => None,
        })
        .collect()
}

/// How many records of relief's three codes the ledger holds.
pub(super) fn relief_count(host: &RuntimeHost) -> usize {
    RELIEF_CODES
        .iter()
        .map(|code| relief_records(host, *code).len())
        .sum()
}

/// The one stop warning of relief that names `alias`, checked against the values it must carry.
fn assert_stop_told(
    host: &RuntimeHost,
    alias: &str,
    instance: InstanceId,
    available: u64,
    line: u64,
    cause: &str,
) {
    let told = relief_records(host, HostCode::EmulatorStoppedCommitShort)
        .into_iter()
        .filter(|record| record.outcome.value("alias") == Some(&json!(alias)))
        .collect::<Vec<_>>();
    let [record] = &told[..] else {
        panic!("one emulator_stopped_commit_short of {alias}");
    };
    assert_eq!(record.instance, Some(instance), "under the instance");
    assert_eq!(record.severity, EventSeverity::Warning);
    let outcome = &record.outcome;
    assert_eq!(
        outcome.value("commit_available_bytes"),
        Some(&json!(available))
    );
    assert_eq!(outcome.value("commit_limit_bytes"), Some(&json!(LIMIT)));
    assert_eq!(outcome.value("commit_relief_bytes"), Some(&json!(line)));
    assert_eq!(outcome.value("relief_cause"), Some(&json!(cause)));
}

/// The report lines once `done` holds for them (none is taken). Fix round 1 (ruling 1): when they
/// do not in time, the panic names the wait (`what`) and every line it saw, each by its code and
/// its instance (`alias`), so that a red names its cause.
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

// An entry-blocked instance B and an instance A idle between wakes ten minutes apart, the
// commit at 4 GiB, below the default line of 6 GiB. Below the line for 1 ms less than the confirm
// time nothing is stopped and nothing told; at the confirm time exactly one emulator is stopped,
// B's (entry_blocked before idle), told with its values under B after its stop. The run of
// samples starts again after the stop: A is stopped only after another whole confirm time, as
// idle.
#[test]
fn memr_1_one_emulator_at_the_confirm_time_the_entry_blocked_first_a_second_only_after_another() {
    let root = TempDir::new().expect("tempdir");
    let (a, b) = (instance_id(), instance_id());
    let (a_state, b_state) = (x_state(), x_state());
    let clock = Arc::new(ManualRuntimeClock::new(NOW, 0));
    let commit = commit_at(4 * GIB);
    let host = relief_host(
        &root,
        &clock,
        &commit,
        &[(A, a, &a_state, STOP), (B, b, &b_state, STOP)],
        json!({}),
    );
    host.block_entry_for_test(B, "memr.task.b", NOW)
        .expect("B blocked at its entry");
    let both = |at: u64| plans(&[(A, idle_plan(at)), (B, due_plan(at))]);

    relieve(&host, &both(NOW));
    clock.advance(CONFIRM_MS - 1);
    relieve(&host, &both(NOW + CONFIRM_MS - 1));
    assert_eq!(
        stops(&a_state) + stops(&b_state),
        0,
        "nothing before the time"
    );
    assert_eq!(relief_count(&host), 0, "nothing told before the time");

    clock.advance(1);
    relieve(&host, &both(NOW + CONFIRM_MS));
    assert_eq!(host.await_idle_action_ends_for_test(1, GATE_WAIT), Some(1));
    assert_eq!((stops(&a_state), stops(&b_state)), (0, 1), "B's alone");
    assert_stop_told(&host, B, b, 4 * GIB, RELIEF, "entry_blocked");

    // The run starts again after the stop.
    relieve(&host, &both(NOW + CONFIRM_MS));
    clock.advance(CONFIRM_MS - 1);
    relieve(&host, &both(NOW + 2 * CONFIRM_MS - 1));
    assert_eq!(
        stops(&a_state),
        0,
        "no second stop before another confirm time"
    );
    clock.advance(1);
    relieve(&host, &both(NOW + 2 * CONFIRM_MS));
    assert_eq!(host.await_idle_action_ends_for_test(2, GATE_WAIT), Some(2));
    assert_eq!((stops(&a_state), stops(&b_state)), (1, 1), "then A's");
    assert_stop_told(&host, A, a, 4 * GIB, RELIEF, "idle");
    assert_eq!(
        relief_records(&host, HostCode::EmulatorStoppedCommitShort).len(),
        2
    );
}

// Instance A is held by a scheduling pause (a person's or the Lab's hold; a recording holds its
// instance the same way) and B's idle action is close_app, which may not stop its emulator. Below
// the line for the confirm time nothing is stopped and emulator_relief_unavailable is recorded
// once, with its values, under no instance; another confirm time adds nothing. Once A's pause is
// lifted, relief, which goes on looking, stops A at the next sample.
#[test]
fn memr_2_a_held_emulator_or_one_its_idle_plan_may_not_stop_is_never_stopped_unavailable_once() {
    let root = TempDir::new().expect("tempdir");
    let (a, b) = (instance_id(), instance_id());
    let (a_state, b_state) = (x_state(), x_state());
    let clock = Arc::new(ManualRuntimeClock::new(NOW, 0));
    let commit = commit_at(4 * GIB);
    let host = relief_host(
        &root,
        &clock,
        &commit,
        &[(A, a, &a_state, STOP), (B, b, &b_state, CLOSE)],
        json!({}),
    );
    pause(&host, instance_scope(A), 6_201);
    let both = |at: u64| plans(&[(A, idle_plan(at)), (B, idle_plan(at))]);

    relieve(&host, &both(NOW));
    clock.advance(CONFIRM_MS);
    relieve(&host, &both(NOW + CONFIRM_MS));
    clock.advance(CONFIRM_MS);
    relieve(&host, &both(NOW + 2 * CONFIRM_MS));
    assert_eq!(
        (stops(&a_state), stops(&b_state)),
        (0, 0),
        "nothing stopped"
    );
    let unavailable = relief_records(&host, HostCode::EmulatorReliefUnavailable);
    let [record] = &unavailable[..] else {
        panic!("one emulator_relief_unavailable");
    };
    assert_eq!(record.instance, None, "under the system links");
    assert_eq!(record.severity, EventSeverity::Warning);
    assert_eq!(
        record.outcome.value("commit_available_bytes"),
        Some(&json!(4 * GIB))
    );
    assert_eq!(
        record.outcome.value("commit_limit_bytes"),
        Some(&json!(LIMIT))
    );
    assert_eq!(
        record.outcome.value("commit_relief_bytes"),
        Some(&json!(RELIEF))
    );
    assert_eq!(relief_count(&host), 1, "nothing else told");

    // Relief goes on looking at every sample: once A is free (its resume's own work, if any, done),
    // the samples, below the line all along, stop it.
    resume(&host, instance_scope(A), 6_202);
    wait_until("relief stops A once it is free", || {
        relieve(&host, &both(NOW + 2 * CONFIRM_MS));
        stops(&a_state) == 1
    });
    assert_eq!(host.await_idle_action_ends_for_test(1, GATE_WAIT), Some(1));
    assert_eq!(
        (stops(&a_state), stops(&b_state)),
        (1, 0),
        "A once it is free"
    );
    assert_stop_told(&host, A, a, 4 * GIB, RELIEF, "idle");
}

// Relief stops B's emulator; B owes its wake, which is due, and the wake's configured start is an
// automatic start: the start gate holds it with emulator_autostart_commit_short (idle_action
// stop_emulator). The commit back at 10 GiB, at and above the line but below the reserve, ends the
// episode, told once with emulator_relief_ended, while the gate still holds B's start at its next
// read; at the reserve B starts, with emulator_autostart_commit_ready.
//
// Fix round 1 (ruling 1): the first CI round's red was this test's second wait, for the started
// line. A wake's claim is the watch's kind (`request_watch_autostart`, `watch`): once the gate lets
// it go it reads the emulator's status once more just before its Start
// (`watch_start_unneeded`), and the scripted controller answers a status read only from its script,
// failing one with none left. The test gave none, so the claim ended there
// (emulator_autostart_failed) after the gate's ready line, and no Start came. The stopped status is
// now scripted before the wake, as the asleep gates script it for theirs.
#[test]
fn memr_3_the_stopped_instances_wake_waits_at_the_start_gate_until_the_reserve_the_end_told_once() {
    let root = TempDir::new().expect("tempdir");
    let b = instance_id();
    let b_state = x_state();
    let clock = Arc::new(ManualRuntimeClock::new(NOW, 0));
    let commit = commit_at(4 * GIB);
    let host = relief_host(&root, &clock, &commit, &[(B, b, &b_state, STOP)], json!({}));

    relieve(&host, &plans(&[(B, idle_plan(NOW))]));
    clock.advance(CONFIRM_MS);
    relieve(&host, &plans(&[(B, idle_plan(NOW + CONFIRM_MS))]));
    assert_eq!(host.await_idle_action_ends_for_test(1, GATE_WAIT), Some(1));
    assert_eq!(stops(&b_state), 1);
    assert_stop_told(&host, B, b, 4 * GIB, RELIEF, "idle");

    // B's wake is due: its configured start waits at the gate. Its claim's one status read, just
    // before its Start, finds the emulator stopped.
    b_state.emulator.script_read(stopped_state());
    host.check_idle_instances_for_test(&plans(&[(B, due_plan(NOW + CONFIRM_MS))]))
        .expect("the idle check");
    let lines = await_lines(&host, "the gate's short line of B's wake", |lines| {
        lines
            .iter()
            .any(|line| of_alias(line, HostCode::EmulatorAutostartCommitShort, B))
    });
    let short = lines
        .iter()
        .find(|line| line.is(HostCode::EmulatorAutostartCommitShort))
        .expect("the gate's short line");
    assert_eq!(short.value("idle_action"), Some(&json!("stop_emulator")));
    assert_eq!(short.value("commit_available_bytes"), Some(&json!(4 * GIB)));
    assert_eq!(emulator_starts(&b_state), 0, "held at the gate");

    // At 10 GiB the episode ends, told once; the gate still holds B's start.
    commit.available.store(10 * GIB, Ordering::Release);
    relieve(&host, &plans(&[(B, due_plan(NOW + CONFIRM_MS))]));
    relieve(&host, &plans(&[(B, due_plan(NOW + CONFIRM_MS))]));
    let ended = relief_records(&host, HostCode::EmulatorReliefEnded);
    let [record] = &ended[..] else {
        panic!("one emulator_relief_ended");
    };
    assert_eq!(record.instance, None, "under the system links");
    assert_eq!(record.severity, EventSeverity::Info);
    assert_eq!(record.outcome.value("elapsed_ms"), Some(&json!(CONFIRM_MS)));
    assert_eq!(
        record.outcome.value("commit_available_bytes"),
        Some(&json!(10 * GIB))
    );
    assert_eq!(
        record.outcome.value("commit_relief_bytes"),
        Some(&json!(RELIEF))
    );
    let before = reads(&commit);
    clock.advance(GATE_READ_MS);
    wait_until("the gate reads the commit again", || {
        reads(&commit) > before
    });
    assert_eq!(emulator_starts(&b_state), 0, "still held below the reserve");

    // At the reserve the start goes on.
    commit.available.store(RESERVE, Ordering::Release);
    clock.advance(GATE_READ_MS);
    let lines = await_lines(&host, "B's start at the reserve", |lines| {
        lines
            .iter()
            .any(|line| of_alias(line, HostCode::EmulatorAutostartStarted, B))
    });
    assert!(
        lines
            .iter()
            .any(|line| of_alias(line, HostCode::EmulatorAutostartCommitReady, B)),
        "{lines:?}"
    );
    assert_eq!(emulator_starts(&b_state), 1);
    assert_eq!(
        relief_records(&host, HostCode::EmulatorReliefEnded).len(),
        1,
        "the end told once"
    );
}

// Relief off (`relief_commit_bytes` 0) and the gate off (`start_commit_reserve_bytes` 0): with the
// commit at 1 GiB for two confirm times nothing is read, stopped or told. A file that names neither
// key acts at the defaults: at exactly 6 GiB nothing, at 6 GiB less a byte the emulator is stopped
// after 30 s, not 1 ms sooner.
#[test]
fn memr_4_relief_off_and_the_gate_off_change_nothing_a_file_without_the_keys_has_the_defaults() {
    for (what, section) in [
        ("relief off", json!({"relief_commit_bytes": 0})),
        ("the gate off", json!({"start_commit_reserve_bytes": 0})),
    ] {
        let root = TempDir::new().expect("tempdir");
        let a = instance_id();
        let a_state = x_state();
        let clock = Arc::new(ManualRuntimeClock::new(NOW, 0));
        let commit = commit_at(GIB);
        let host = relief_host(&root, &clock, &commit, &[(A, a, &a_state, STOP)], section);
        relieve(&host, &plans(&[(A, idle_plan(NOW))]));
        clock.advance(CONFIRM_MS);
        relieve(&host, &plans(&[(A, idle_plan(NOW + CONFIRM_MS))]));
        clock.advance(CONFIRM_MS);
        relieve(&host, &plans(&[(A, idle_plan(NOW + 2 * CONFIRM_MS))]));
        assert_eq!(reads(&commit), 0, "{what}: nothing read");
        assert_eq!(stops(&a_state), 0, "{what}: nothing stopped");
        assert_eq!(relief_count(&host), 0, "{what}: nothing told");
    }

    let root = TempDir::new().expect("tempdir");
    let a = instance_id();
    let a_state = x_state();
    let clock = Arc::new(ManualRuntimeClock::new(NOW, 0));
    let commit = commit_at(RELIEF);
    let host = relief_host(&root, &clock, &commit, &[(A, a, &a_state, STOP)], json!({}));
    relieve(&host, &plans(&[(A, idle_plan(NOW))]));
    clock.advance(CONFIRM_MS);
    relieve(&host, &plans(&[(A, idle_plan(NOW + CONFIRM_MS))]));
    assert!(reads(&commit) >= 2, "the defaults read the commit");
    assert_eq!(stops(&a_state), 0, "at the line nothing");
    commit.available.store(RELIEF - 1, Ordering::Release);
    relieve(&host, &plans(&[(A, idle_plan(NOW + CONFIRM_MS))]));
    clock.advance(CONFIRM_MS - 1);
    relieve(&host, &plans(&[(A, idle_plan(NOW + 2 * CONFIRM_MS - 1))]));
    assert_eq!(stops(&a_state), 0, "not before the default confirm time");
    clock.advance(1);
    relieve(&host, &plans(&[(A, idle_plan(NOW + 2 * CONFIRM_MS))]));
    assert_eq!(host.await_idle_action_ends_for_test(1, GATE_WAIT), Some(1));
    assert_eq!(stops(&a_state), 1);
    assert_stop_told(&host, A, a, RELIEF - 1, RELIEF, "idle");
}

// A relief line above the reserve acts at the reserve: with `relief_commit_bytes` 32 GiB and the
// default reserve of 16 GiB, 20 GiB is above the line in effect and stops nothing; 16 GiB less a
// byte stops the emulator after the confirm time, told with the reserve as its line.
#[test]
fn memr_5_a_relief_line_above_the_reserve_acts_at_the_reserve() {
    let root = TempDir::new().expect("tempdir");
    let a = instance_id();
    let a_state = x_state();
    let clock = Arc::new(ManualRuntimeClock::new(NOW, 0));
    let commit = commit_at(20 * GIB);
    let host = relief_host(
        &root,
        &clock,
        &commit,
        &[(A, a, &a_state, STOP)],
        json!({"relief_commit_bytes": 32 * GIB}),
    );
    relieve(&host, &plans(&[(A, idle_plan(NOW))]));
    clock.advance(CONFIRM_MS);
    relieve(&host, &plans(&[(A, idle_plan(NOW + CONFIRM_MS))]));
    assert_eq!(stops(&a_state), 0, "above the reserve nothing");
    commit.available.store(RESERVE - 1, Ordering::Release);
    relieve(&host, &plans(&[(A, idle_plan(NOW + CONFIRM_MS))]));
    clock.advance(CONFIRM_MS);
    relieve(&host, &plans(&[(A, idle_plan(NOW + 2 * CONFIRM_MS))]));
    assert_eq!(host.await_idle_action_ends_for_test(1, GATE_WAIT), Some(1));
    assert_eq!(stops(&a_state), 1);
    assert_stop_told(&host, A, a, RESERVE - 1, RESERVE, "idle");
}

// Both keys set through the path a person uses (`ConfigureSettings`, as the Lab's `config set`
// and the Lab's `config set` send it) take effect at the next sample: with the line at 2 GiB the
// commit at 4 GiB stops nothing for a confirm time; with the line at 8 GiB and the confirm time 0
// the next sample stops the emulator, told with 8 GiB.
#[test]
fn memr_6_both_keys_set_by_an_instruction_take_effect_at_the_next_sample() {
    let root = TempDir::new().expect("tempdir");
    let a = instance_id();
    let a_state = x_state();
    let clock = Arc::new(ManualRuntimeClock::new(NOW, 0));
    let commit = commit_at(4 * GIB);
    let host = relief_host(&root, &clock, &commit, &[(A, a, &a_state, STOP)], json!({}));
    configure_key(&host, RELIEF_COMMIT_BYTES, json!(2 * GIB), 6_601);
    relieve(&host, &plans(&[(A, idle_plan(NOW))]));
    clock.advance(CONFIRM_MS);
    relieve(&host, &plans(&[(A, idle_plan(NOW + CONFIRM_MS))]));
    assert_eq!(stops(&a_state), 0, "4 GiB is above a 2 GiB line");
    assert_eq!(relief_count(&host), 0);

    configure_key(&host, RELIEF_COMMIT_BYTES, json!(8 * GIB), 6_602);
    configure_key(&host, RELIEF_CONFIRM_MS, json!(0), 6_603);
    relieve(&host, &plans(&[(A, idle_plan(NOW + CONFIRM_MS))]));
    assert_eq!(host.await_idle_action_ends_for_test(1, GATE_WAIT), Some(1));
    assert_eq!(stops(&a_state), 1, "at the first sample below 8 GiB");
    assert_stop_told(&host, A, a, 4 * GIB, 8 * GIB, "idle");
}

// The planner lets relief take the idle plan's stop only on an instance whose idle action may stop
// its emulator (stop_emulator that can bring it back, or auto that allows that tier), whose
// emulator runs, on which nothing runs or is held, with a plan, and that is active; once relief
// takes it the instance is acting and then idle, never taken again.
#[test]
fn memr_7_the_planner_lets_relief_stop_only_a_free_emulator_its_idle_plan_may_stop() {
    let at = NOW;
    let stop = IdleConfig {
        action: IdleAction::StopEmulator,
        min_gap_ms: 30 * MINUTE_MS,
        close_app_wake_lead_ms: 5 * MINUTE_MS,
        stop_emulator_wake_lead_ms: 5 * MINUTE_MS,
    };
    let auto = IdleConfig {
        action: IdleAction::Auto(AutoGaps {
            return_home_min_gap_ms: 10 * MINUTE_MS,
            stop_emulator_min_gap_ms: 120 * MINUTE_MS,
        }),
        ..stop
    };
    let close = IdleConfig {
        action: IdleAction::CloseApp,
        ..stop
    };
    let none = IdleConfig {
        action: IdleAction::None,
        ..stop
    };
    let free = IdleView {
        emulator_on: true,
        app_wakeable: true,
        emulator_wakeable: true,
        ..IdleView::default()
    };
    let plan = Some(idle_plan(at));
    let mut planner = IdlePlanner::default();
    assert!(
        planner.may_relieve("x", &stop, free, plan, at),
        "stop_emulator"
    );
    assert!(planner.may_relieve("x", &auto, free, plan, at), "auto");
    for (what, idle_keys, view, given) in [
        ("close_app", close, free, plan),
        ("none", none, free, plan),
        (
            "no configured emulator start",
            stop,
            IdleView {
                emulator_wakeable: false,
                ..free
            },
            plan,
        ),
        (
            "auto without its stop tier",
            auto,
            IdleView {
                emulator_wakeable: false,
                ..free
            },
            plan,
        ),
        (
            "a lease (a run, a session, a recorded press)",
            stop,
            IdleView {
                leased: true,
                ..free
            },
            plan,
        ),
        (
            "a queued request",
            stop,
            IdleView {
                queued: true,
                ..free
            },
            plan,
        ),
        (
            "keyless work (a Lab look, a ladder)",
            stop,
            IdleView {
                manual: true,
                ..free
            },
            plan,
        ),
        (
            "a pause (a person's or the Lab's hold, a recording)",
            stop,
            IdleView {
                paused: true,
                ..free
            },
            plan,
        ),
        (
            "an automatic start held",
            stop,
            IdleView {
                start_held: true,
                ..free
            },
            plan,
        ),
        (
            "a dispatch in flight",
            stop,
            IdleView {
                run_uncounted: true,
                ..free
            },
            plan,
        ),
        (
            "the emulator off",
            stop,
            IdleView {
                emulator_on: false,
                ..free
            },
            plan,
        ),
        ("no plan", stop, free, None),
    ] {
        assert!(
            !planner.may_relieve("x", &idle_keys, view, given, at),
            "{what}"
        );
    }

    // Fix round 1 (ruling 3): the conditions relief shares with the idle check's own action
    // (`settled`, one function for both). A check that found the instance in use leaves a plan
    // made before it unread by both, and one made at or after it read.
    assert_eq!(
        planner.check(
            "x",
            &stop,
            IdleView {
                leased: true,
                ..free
            },
            plan,
            at
        ),
        None,
        "in use: the check takes nothing"
    );
    assert!(
        !planner.may_relieve("x", &stop, free, Some(idle_plan(at - 1)), at),
        "a plan made before the check that found it in use"
    );
    assert!(
        planner.may_relieve("x", &stop, free, Some(idle_plan(at)), at),
        "a plan made at that check"
    );
    // A wake that started the instance's emulator and that no run answered withholds its stop
    // from both: the idle check, under a gap that would not stop it anyway, takes nothing, and
    // relief does not take it either.
    assert!(planner.relieve("y", Some(at)));
    planner.finished("y", IdleEnd::Done);
    assert!(
        matches!(
            planner.check(
                "y",
                &stop,
                IdleView {
                    emulator_on: false,
                    ..free
                },
                Some(due_plan(at)),
                at
            ),
            Some(IdleStep::Wake { .. })
        ),
        "the due task wakes it"
    );
    planner.wake_started_emulator("y");
    assert_eq!(
        planner.check("y", &stop, free, Some(idle_plan(at + 1)), at + 1),
        None,
        "awake, the gap keeps it"
    );
    assert!(
        !planner.may_relieve("y", &stop, free, Some(idle_plan(at + 1)), at + 1),
        "the unanswered wake withholds relief's stop"
    );

    assert!(planner.relieve("x", Some(at)));
    assert!(planner.acting("x"), "acting on its stop");
    assert!(
        !planner.may_relieve("x", &stop, free, plan, at),
        "not while acting"
    );
    assert!(!planner.relieve("x", Some(at)), "not taken twice");
    assert!(planner.emulator_held_stopped("x"));
    planner.finished("x", IdleEnd::Done);
    assert!(!planner.acting("x"));
    assert!(planner.emulator_held_stopped("x"), "idle, owing its wake");
    assert!(
        !planner.may_relieve("x", &stop, free, plan, at),
        "not while idle"
    );
}

// Fix round 1 (ruling 4): once relief's stop holds the instance's key, just before the stop, the
// commit is read once more with the gate's read. Back at the line there (6 GiB), or with that read
// failing, the stop is abandoned as an idle action abandoned on its key: nothing is stopped and
// nothing of relief is told. The instance is free again, so relief, the samples still below the
// line, stops it after another whole confirm time, told with the reading taken on that stop's key
// (5 GiB), not the sample's (4 GiB). Each read follows the one before it: the stop's read on its
// key comes after the sample that chose it, and the next sample's after the test saw that stop end.
#[test]
fn memr_8_relief_reads_the_commit_again_on_the_key_and_back_at_the_line_or_unread_stops_nothing() {
    for (what, on_key) in [
        ("back at the line", Some(RELIEF)),
        ("the read failing", None),
    ] {
        let root = TempDir::new().expect("tempdir");
        let a = instance_id();
        let a_state = x_state();
        let clock = Arc::new(ManualRuntimeClock::new(NOW, 0));
        // Two samples, the first stop's read on its key; two samples, the second stop's.
        let commit = commit_scripted(
            vec![
                Some(4 * GIB),
                Some(4 * GIB),
                on_key,
                Some(4 * GIB),
                Some(4 * GIB),
                Some(5 * GIB),
            ],
            4 * GIB,
        );
        let host = relief_host(&root, &clock, &commit, &[(A, a, &a_state, STOP)], json!({}));
        relieve(&host, &plans(&[(A, idle_plan(NOW))]));
        clock.advance(CONFIRM_MS);
        relieve(&host, &plans(&[(A, idle_plan(NOW + CONFIRM_MS))]));
        assert_eq!(
            host.await_idle_action_ends_for_test(1, GATE_WAIT),
            Some(1),
            "{what}: the stop's claim ended"
        );
        assert_eq!(reads(&commit), 3, "{what}: read once more on the key");
        assert_eq!(stops(&a_state), 0, "{what}: nothing stopped");
        assert_eq!(relief_count(&host), 0, "{what}: nothing told");

        relieve(&host, &plans(&[(A, idle_plan(NOW + CONFIRM_MS))]));
        clock.advance(CONFIRM_MS);
        relieve(&host, &plans(&[(A, idle_plan(NOW + 2 * CONFIRM_MS))]));
        assert_eq!(
            host.await_idle_action_ends_for_test(2, GATE_WAIT),
            Some(2),
            "{what}: the second stop's claim ended"
        );
        assert_eq!(reads(&commit), 6, "{what}: the second stop read on its key");
        assert_eq!(
            stops(&a_state),
            1,
            "{what}: free again, stopped after another confirm time"
        );
        assert_stop_told(&host, A, a, 5 * GIB, RELIEF, "idle");
        assert_eq!(relief_count(&host), 1, "{what}: that stop alone told");
    }
}

// Fix round 1 (ruling 5): with no emulator on of an instance the idle check plans for (a person
// stopped A's by hand), the commit below the line for two confirm times tells nothing:
// emulator_relief_unavailable means that emulators are on and none can be stopped. The episode,
// which told nothing, ends at a sample at or above the line without emulator_relief_ended.
#[test]
fn memr_9_with_no_emulator_on_nothing_is_told_and_the_episode_ends_without_a_word() {
    let root = TempDir::new().expect("tempdir");
    let a = instance_id();
    let a_state = x_state();
    let clock = Arc::new(ManualRuntimeClock::new(NOW, 0));
    let commit = commit_at(4 * GIB);
    let host = relief_host(&root, &clock, &commit, &[(A, a, &a_state, STOP)], json!({}));
    // The stop a second after the start, as a person's comes.
    clock.advance(1_000);
    let at = NOW + 1_000;
    super::gate_369_s6c::stop(&host, A, 6_901);
    assert_eq!(stops(&a_state), 1, "A's emulator stopped by hand");

    relieve(&host, &plans(&[(A, idle_plan(at))]));
    clock.advance(CONFIRM_MS);
    relieve(&host, &plans(&[(A, idle_plan(at + CONFIRM_MS))]));
    clock.advance(CONFIRM_MS);
    relieve(&host, &plans(&[(A, idle_plan(at + 2 * CONFIRM_MS))]));
    assert_eq!(reads(&commit), 3, "relief judged every sample");
    assert_eq!(stops(&a_state), 1, "nothing more stopped");
    assert_eq!(relief_count(&host), 0, "nothing told below the line");

    commit.available.store(10 * GIB, Ordering::Release);
    relieve(&host, &plans(&[(A, idle_plan(at + 2 * CONFIRM_MS))]));
    assert_eq!(reads(&commit), 4);
    assert_eq!(relief_count(&host), 0, "the episode ends without a word");
}
