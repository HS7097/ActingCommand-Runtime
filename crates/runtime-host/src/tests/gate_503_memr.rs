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
//! idle action the test names, no stuck recovery, the emulator watch off). Relief is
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
//!
//! Relief's last resort (0.12.195, the owner's ruling of 12-27; tests 10 to 15): an emulator whose
//! idle action (`none`, `return_home`, fix round 1 `close_app`) keeps it always on is stopped once no
//! emulator an idle action may stop is left to stop, on the same conditions, told `always_on`, and its
//! instance sleeps, across a restart too, until its next due task starts it again.
//!
//! Its fix round 1 (rd-1123/brief-emu-relief-always-on-fix1-1227.md; tests 16 to 21): the last resort
//! always waits another whole confirm time; an instance asleep with its emulator on (its application
//! closed by its idle action) is taken as an awake one, before the last resort when its idle action
//! may stop its emulator, and sleeps on as before when the stop is not carried out; and a wake no run
//! answered withholds relief for its hold from the wake on, said once.

use super::emulator_controller::stopped_state;
use super::gate_369_s6c::{GATE_WAIT, connectivity, instance_scope, pause, resume, send};
use super::gate_idle1p::{emulator_starts, kept_rows, stops, x_state};
use super::instance_workers::{all_events, phases, wait_until};
use super::*;
use crate::codes::{HostCode, IdleCode, IdleWakeCause};
use crate::host::{CommitReadForTest, CommitSampleForTest};
use crate::idle_action::{
    IdleEnd, IdlePlan, IdlePlanner, IdleStep, IdleView, KeptIdle, WithheldStop,
};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    ConfigSettingChange, FactScalar, InstanceStuckRecovery, RuntimeConfigManifest,
    RuntimeLifecyclePhase, RuntimePayload,
};
use actingcommand_host_metrics::{CommitSample, HostMetricsCode, NetworkConnectivity};
use actingcommand_runtime_config::emulator_control::{RELIEF_COMMIT_BYTES, RELIEF_CONFIRM_MS};
use actingcommand_runtime_config::{
    AutoGaps, DefaultsFile, IdleAction, IdleConfig, START_EMULATOR, annotate_settable,
    instance_key, mechanism_rows, render_parameters,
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
const AUTO: &str = "auto";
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
// instance the same way) and B's idle action is close_app, which may not stop its emulator, with its
// configured emulator start off, so that no wake could bring it back either (since the fix round 1 of
// relief's last resort close_app alone does not keep relief from it). Below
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
    configure_key(
        &host,
        &instance_key(&id_text(b), START_EMULATOR),
        json!(false),
        6_203,
    );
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

/// Relief's last resort (0.12.195): the idle actions that keep an instance's emulator on (fix round
/// 1: `close_app` among them, which closes the application alone).
const ALWAYS_ON: [&str; 3] = ["none", "return_home", CLOSE];

/// `alias`'s row of `host.idle_state` while it sleeps after `action`, owing its wake at `wake`, not
/// woken.
fn asleep_row(alias: &str, action: &str, wake: u64) -> BTreeMap<String, FactScalar> {
    BTreeMap::from([
        (
            "instance_alias".to_owned(),
            FactScalar::String(alias.to_owned()),
        ),
        ("action".to_owned(), FactScalar::String(action.to_owned())),
        ("wake_at_unix_ms".to_owned(), FactScalar::TimestampMs(wake)),
    ])
}

/// [`asleep_row`] after a stop relief took as its last resort.
fn always_on_row(alias: &str, wake: u64) -> BTreeMap<String, FactScalar> {
    let mut row = asleep_row(alias, STOP, wake);
    row.insert("always_on".to_owned(), FactScalar::Boolean(true));
    row
}

/// The planner tests' idle keys under `action`.
const fn idle_keys(action: IdleAction) -> IdleConfig {
    IdleConfig {
        action,
        min_gap_ms: 30 * MINUTE_MS,
        close_app_wake_lead_ms: 5 * MINUTE_MS,
        stop_emulator_wake_lead_ms: 5 * MINUTE_MS,
    }
}

/// The planner tests' `auto`.
const AUTO_ACTION: IdleAction = IdleAction::Auto(AutoGaps {
    return_home_min_gap_ms: 10 * MINUTE_MS,
    stop_emulator_min_gap_ms: 120 * MINUTE_MS,
});

/// What a free instance shows, its emulator running and every wake able to bring it back.
fn free_view() -> IdleView {
    IdleView {
        emulator_on: true,
        app_wakeable: true,
        emulator_wakeable: true,
        ..IdleView::default()
    }
}

/// [`free_view`] with the emulator off.
fn off_view() -> IdleView {
    IdleView {
        emulator_on: false,
        ..free_view()
    }
}

// Relief's last resort (0.12.195, the owner's ruling of 12-27). A's idle action keeps its emulator
// on, B's is stop_emulator; both are free, and A comes first by every other rule: it is blocked at
// its entry and first by alias. At the confirm time B's emulator alone is stopped; with the commit
// still at 4 GiB A's is stopped after another whole confirm time and not 1 ms sooner, told
// always_on, and nothing is told unavailable.
#[test]
fn memr_10_an_always_on_emulator_is_stopped_only_once_none_an_idle_action_may_stop_is_left() {
    for action in ALWAYS_ON {
        let root = TempDir::new().expect("tempdir");
        let (a, b) = (instance_id(), instance_id());
        let (a_state, b_state) = (x_state(), x_state());
        let clock = Arc::new(ManualRuntimeClock::new(NOW, 0));
        let commit = commit_at(4 * GIB);
        let host = relief_host(
            &root,
            &clock,
            &commit,
            &[(A, a, &a_state, action), (B, b, &b_state, STOP)],
            json!({}),
        );
        host.block_entry_for_test(A, "memr.task.a", NOW)
            .expect("A blocked at its entry");
        let both = |at: u64| plans(&[(A, idle_plan(at)), (B, idle_plan(at))]);

        relieve(&host, &both(NOW));
        clock.advance(CONFIRM_MS);
        relieve(&host, &both(NOW + CONFIRM_MS));
        assert_eq!(host.await_idle_action_ends_for_test(1, GATE_WAIT), Some(1));
        assert_eq!(
            (stops(&a_state), stops(&b_state)),
            (0, 1),
            "{action}: B's alone"
        );
        assert_stop_told(&host, B, b, 4 * GIB, RELIEF, "idle");

        relieve(&host, &both(NOW + CONFIRM_MS));
        clock.advance(CONFIRM_MS - 1);
        relieve(&host, &both(NOW + 2 * CONFIRM_MS - 1));
        assert_eq!(
            stops(&a_state),
            0,
            "{action}: not before another confirm time"
        );
        clock.advance(1);
        relieve(&host, &both(NOW + 2 * CONFIRM_MS));
        assert_eq!(host.await_idle_action_ends_for_test(2, GATE_WAIT), Some(2));
        assert_eq!(
            (stops(&a_state), stops(&b_state)),
            (1, 1),
            "{action}: then A's"
        );
        assert_stop_told(&host, A, a, 4 * GIB, RELIEF, "always_on");
        assert_eq!(relief_count(&host), 2, "{action}: the two stops alone told");
    }
}

// Relief's last resort: with only always-on emulators on, A's under none and B's under close_app (the
// defaults file's own action), relief told one emulator_relief_unavailable before; now it stops them,
// each told always_on, and nothing is told unavailable. Fix round 1: the first not at the confirm time
// but one whole confirm time after it, not 1 ms sooner; the second one confirm time after the first.
#[test]
fn memr_11_with_only_always_on_emulators_on_relief_stops_one_at_a_time_and_warns_of_none() {
    let root = TempDir::new().expect("tempdir");
    let (a, b) = (instance_id(), instance_id());
    let (a_state, b_state) = (x_state(), x_state());
    let clock = Arc::new(ManualRuntimeClock::new(NOW, 0));
    let commit = commit_at(4 * GIB);
    let host = relief_host(
        &root,
        &clock,
        &commit,
        &[(A, a, &a_state, "none"), (B, b, &b_state, CLOSE)],
        json!({}),
    );
    let both = |at: u64| plans(&[(A, idle_plan(at)), (B, idle_plan(at))]);

    relieve(&host, &both(NOW));
    clock.advance(CONFIRM_MS);
    relieve(&host, &both(NOW + CONFIRM_MS));
    clock.advance(CONFIRM_MS - 1);
    relieve(&host, &both(NOW + 2 * CONFIRM_MS - 1));
    assert_eq!(
        (stops(&a_state), stops(&b_state), relief_count(&host)),
        (0, 0, 0),
        "nothing stopped or told before another confirm time"
    );
    clock.advance(1);
    relieve(&host, &both(NOW + 2 * CONFIRM_MS));
    assert_eq!(host.await_idle_action_ends_for_test(1, GATE_WAIT), Some(1));
    assert_eq!((stops(&a_state), stops(&b_state)), (1, 0), "one alone");
    assert_stop_told(&host, A, a, 4 * GIB, RELIEF, "always_on");

    relieve(&host, &both(NOW + 2 * CONFIRM_MS));
    clock.advance(CONFIRM_MS);
    relieve(&host, &both(NOW + 3 * CONFIRM_MS));
    assert_eq!(host.await_idle_action_ends_for_test(2, GATE_WAIT), Some(2));
    assert_eq!((stops(&a_state), stops(&b_state)), (1, 1), "then the other");
    assert_stop_told(&host, B, b, 4 * GIB, RELIEF, "always_on");
    assert_eq!(relief_count(&host), 2, "the two stops alone told");
}

// Relief's last resort stops no emulator the rules of before keep on. A, the one emulator on, is
// always on and in turn leased (as a run or a client's session holds it), under keyless work (its
// admission guard) and paused by a person: each time nothing is stopped and one
// emulator_relief_unavailable is told for the episode, which a sample at 10 GiB ends. Once the pause
// is lifted, relief stops A.
#[test]
fn memr_12_an_always_on_emulator_that_runs_or_is_held_is_not_stopped_and_relief_warns_as_before() {
    for action in ALWAYS_ON {
        let root = TempDir::new().expect("tempdir");
        let a = instance_id();
        let a_state = x_state();
        let clock = Arc::new(ManualRuntimeClock::new(NOW, 0));
        let commit = commit_at(4 * GIB);
        let host = relief_host(
            &root,
            &clock,
            &commit,
            &[(A, a, &a_state, action)],
            json!({"relief_confirm_ms": 0}),
        );
        let idle = plans(&[(A, idle_plan(NOW))]);
        let warned = |times: usize, what: &str| {
            relieve(&host, &idle);
            assert_eq!(stops(&a_state), 0, "{action}, {what}: nothing stopped");
            assert_eq!(
                relief_records(&host, HostCode::EmulatorReliefUnavailable).len(),
                times,
                "{action}, {what}: told once"
            );
            commit.available.store(10 * GIB, Ordering::Release);
            relieve(&host, &idle);
            commit.available.store(4 * GIB, Ordering::Release);
        };

        let mut client = TestClient::connect(&host);
        let (_, token) = client.acquire(A);
        warned(1, "leased");
        let release = client.request(RuntimeOperation::ReleaseLease { token });
        assert_eq!(
            client.send(&release).state(),
            RuntimeReceiptState::Completed
        );

        let admission = host
            .instance_admission_for_test(A)
            .expect("A's admission guard");
        {
            let _work = admission.lock().expect("hold A's admission guard");
            warned(2, "under keyless work");
        }

        pause(&host, instance_scope(A), 6_211);
        warned(3, "paused");

        resume(&host, instance_scope(A), 6_212);
        wait_until("relief stops A once it is free", || {
            relieve(&host, &idle);
            stops(&a_state) == 1
        });
        assert_eq!(host.await_idle_action_ends_for_test(1, GATE_WAIT), Some(1));
        assert_stop_told(&host, A, a, 4 * GIB, RELIEF, "always_on");
    }
}

// Relief's last resort, the planner. Under none, return_home and (fix round 1) close_app it is allowed
// on every condition memr_7 asks of the others, and refused as soon as one fails; never under
// stop_emulator or auto. The sleep it leaves is no switched action while the action in effect is one
// of the three (nothing wakes the instance before a wake is due); a sleep stop_emulator left is one
// under none and under close_app as it was. Fix round 1: a wake no scheduled run answered withholds
// relief's next stop, of either kind, for its hold of ten minutes from the wake on, whether relief
// looked meanwhile or first six hours later, told once with that end, and no check's warning is due.
#[test]
fn memr_13_the_planner_asks_of_an_always_on_instance_what_it_asks_of_the_others_and_keeps_it_asleep()
 {
    let at = NOW;
    let always_on = [
        IdleAction::None,
        IdleAction::ReturnHome(10 * MINUTE_MS),
        IdleAction::CloseApp,
    ];
    let (free, off) = (free_view(), off_view());
    let plan = Some(idle_plan(at));

    let planner = IdlePlanner::default();
    for action in always_on {
        let (config, name) = (idle_keys(action), action.as_str());
        assert!(
            planner.may_relieve_always_on("x", &config, free, plan, at),
            "{name}"
        );
        assert!(
            !planner.may_relieve("x", &config, free, plan, at),
            "{name}: its idle action may not stop it"
        );
        for (what, view, given) in [
            (
                "no wake could start it again",
                IdleView {
                    emulator_wakeable: false,
                    ..free
                },
                plan,
            ),
            (
                "a lease",
                IdleView {
                    leased: true,
                    ..free
                },
                plan,
            ),
            (
                "a queued request",
                IdleView {
                    queued: true,
                    ..free
                },
                plan,
            ),
            (
                "keyless work",
                IdleView {
                    manual: true,
                    ..free
                },
                plan,
            ),
            (
                "a pause",
                IdleView {
                    paused: true,
                    ..free
                },
                plan,
            ),
            (
                "an automatic start held",
                IdleView {
                    start_held: true,
                    ..free
                },
                plan,
            ),
            (
                "a dispatch in flight",
                IdleView {
                    run_uncounted: true,
                    ..free
                },
                plan,
            ),
            (
                "the emulator off",
                IdleView {
                    emulator_on: false,
                    ..free
                },
                plan,
            ),
            ("no plan", free, None),
        ] {
            assert!(
                !planner.may_relieve_always_on("x", &config, view, given, at),
                "{name}: {what}"
            );
        }
    }
    for action in [IdleAction::StopEmulator, AUTO_ACTION] {
        assert!(
            !planner.may_relieve_always_on("x", &idle_keys(action), free, plan, at),
            "{}",
            action.as_str()
        );
    }

    let asleep = |last_resort: bool| {
        let mut planner = IdlePlanner::default();
        let wake = Some(at + 5 * MINUTE_MS);
        let taken = if last_resort {
            planner.relieve_always_on("x", wake)
        } else {
            planner.relieve("x", wake)
        };
        assert!(taken, "relief takes the stop");
        planner.finished("x", IdleEnd::Done);
        planner
    };
    for action in always_on {
        let (config, name) = (idle_keys(action), action.as_str());
        let mut planner = asleep(true);
        for given in [None, plan] {
            assert_eq!(
                planner.check("x", &config, off, given, at),
                None,
                "{name}: asleep, no switch"
            );
        }
        assert!(planner.emulator_held_stopped("x"), "{name}");
        assert!(
            matches!(
                planner.check("x", &config, off, Some(due_plan(at)), at),
                Some(IdleStep::Wake { .. })
            ),
            "{name}: the due task wakes it"
        );
        assert_eq!(planner.woken_by("x"), Some(IdleWakeCause::TaskDue));
    }
    for action in [IdleAction::None, IdleAction::CloseApp] {
        let mut planner = asleep(false);
        assert!(
            matches!(
                planner.check("x", &idle_keys(action), off, plan, at),
                Some(IdleStep::Wake { .. })
            ),
            "{}: a switched action",
            action.as_str()
        );
        assert_eq!(planner.woken_by("x"), Some(IdleWakeCause::ActionChanged));
    }

    // Awake again, its wake at `at` unanswered; its next task, five minutes ahead, is too close for a
    // check to take or withhold anything, whichever action is in effect.
    let unanswered = |last_resort: bool, config: &IdleConfig| {
        let mut planner = asleep(last_resort);
        assert!(matches!(
            planner.check("x", config, off, Some(due_plan(at)), at),
            Some(IdleStep::Wake { .. })
        ));
        planner.wake_started_emulator("x");
        let close = IdlePlan {
            next_wake_unix_ms: Some(at + 5 * MINUTE_MS),
            ..idle_plan(at + 1)
        };
        assert_eq!(
            planner.check("x", config, free, Some(close), at + 1),
            None,
            "awake again, its wake unanswered"
        );
        planner
    };
    let held_through = at + 10 * MINUTE_MS;
    for (last_resort, action) in [
        (true, IdleAction::None),
        (true, IdleAction::CloseApp),
        (false, IdleAction::StopEmulator),
        (false, AUTO_ACTION),
    ] {
        let (config, name) = (idle_keys(action), action.as_str());
        // Whether relief may stop it at `now`, and whether that wake alone keeps relief from it.
        let looked = |planner: &IdlePlanner, now: u64| {
            let plan = Some(idle_plan(now));
            let may = if last_resort {
                planner.may_relieve_always_on("x", &config, free, plan, now)
            } else {
                planner.may_relieve("x", &config, free, plan, now)
            };
            (may, planner.relief_withheld("x", &config, free, plan, now))
        };
        let mut planner = unanswered(last_resort, &config);
        for (now, expected) in [
            (at + 1, (false, true)),
            (held_through, (false, true)),
            (held_through + 1, (true, false)),
        ] {
            assert_eq!(
                looked(&planner, now),
                expected,
                "{name} at {now}, the hold ends at {held_through}"
            );
        }
        let told = WithheldStop {
            cause: IdleWakeCause::TaskDue,
            task_id: None,
            woken_at_unix_ms: at,
        };
        assert_eq!(
            planner.take_relief_withheld("x"),
            Some((told, held_through)),
            "{name}"
        );
        assert_eq!(planner.take_relief_withheld("x"), None, "{name}: once");
        assert_eq!(
            planner.take_withheld_stop("x"),
            None,
            "{name}: no check's warning is due"
        );

        let six_hours_later = at + 360 * MINUTE_MS;
        assert_eq!(
            looked(&unanswered(last_resort, &config), six_hours_later),
            (true, false),
            "{name}: relief's first look long after the wake finds nothing withheld"
        );
    }
}

// Relief's last resort: the instance it stopped sleeps on. With the commit back at the reserve and
// nothing due, an idle check leaves it asleep, owing the wake its stop took from the plan (its idle
// action in effect is no switch), and its emulator off; its next due task wakes it, and its
// configured start, an automatic start as any wake's, starts the emulator.
#[test]
fn memr_14_an_always_on_instance_relief_stopped_sleeps_until_its_next_due_task_starts_it_again() {
    for action in ALWAYS_ON {
        let root = TempDir::new().expect("tempdir");
        let a = instance_id();
        let a_state = x_state();
        let clock = Arc::new(ManualRuntimeClock::new(NOW, 0));
        let commit = commit_at(4 * GIB);
        let host = relief_host(
            &root,
            &clock,
            &commit,
            &[(A, a, &a_state, action)],
            json!({"relief_confirm_ms": 0}),
        );
        relieve(&host, &plans(&[(A, idle_plan(NOW))]));
        assert_eq!(host.await_idle_action_ends_for_test(1, GATE_WAIT), Some(1));
        assert_eq!(stops(&a_state), 1, "{action}");
        assert_stop_told(&host, A, a, 4 * GIB, RELIEF, "always_on");

        commit.available.store(RESERVE, Ordering::Release);
        host.check_idle_instances_for_test(&plans(&[(A, idle_plan(NOW))]))
            .expect("an idle check with nothing due");
        assert_eq!(
            kept_rows(&host),
            Some(vec![always_on_row(A, NOW + 5 * MINUTE_MS)]),
            "{action}: asleep, not woken"
        );
        assert_eq!(emulator_starts(&a_state), 0, "{action}: left off");

        a_state.emulator.script_read(stopped_state());
        host.check_idle_instances_for_test(&plans(&[(A, due_plan(NOW))]))
            .expect("an idle check with a task due");
        await_lines(&host, "A's start for its due task", |lines| {
            lines
                .iter()
                .any(|line| of_alias(line, HostCode::EmulatorAutostartStarted, A))
        });
        assert_eq!(emulator_starts(&a_state), 1, "{action}: started again");
    }
}

// Relief's last resort across a restart: the kept row says it, so the restart's first check, nothing
// due, leaves the instance asleep with the wake it owed, and (fix round 1) the daemon start's
// configured starts leave its emulator off; its next due task starts it.
#[test]
fn memr_15_a_restart_keeps_an_always_on_instance_relief_stopped_asleep_until_its_next_due_task() {
    for action in ALWAYS_ON {
        let root = TempDir::new().expect("tempdir");
        let a = instance_id();
        let clock = Arc::new(ManualRuntimeClock::new(NOW, 0));
        let commit = commit_at(4 * GIB);
        let section = json!({"relief_confirm_ms": 0});
        let state = x_state();
        let first = relief_host(
            &root,
            &clock,
            &commit,
            &[(A, a, &state, action)],
            section.clone(),
        );
        relieve(&first, &plans(&[(A, idle_plan(NOW))]));
        assert_eq!(first.await_idle_action_ends_for_test(1, GATE_WAIT), Some(1));
        assert_eq!(stops(&state), 1, "{action}");
        first.close().expect("close the first host");

        let restarted_at = NOW + MINUTE_MS;
        clock.set_unix_ms(restarted_at);
        commit.available.store(RESERVE, Ordering::Release);
        let state = x_state();
        state.emulator.rebind(None);
        state.refuse_pending_opens.store(true, Ordering::Release);
        let host = relief_host(&root, &clock, &commit, &[(A, a, &state, action)], section);
        host.check_idle_instances_for_test(&plans(&[(A, idle_plan(restarted_at))]))
            .expect("the restart's first check, nothing due");
        assert_eq!(
            kept_rows(&host),
            Some(vec![always_on_row(A, NOW + 5 * MINUTE_MS)]),
            "{action}: still asleep, not woken"
        );
        assert_eq!(
            host.enqueue_emulator_autostart()
                .expect("the daemon start's configured starts"),
            0,
            "{action}: none for it"
        );
        assert_eq!(emulator_starts(&state), 0, "{action}: left off");

        state.emulator.script_read(stopped_state());
        host.check_idle_instances_for_test(&plans(&[(A, due_plan(restarted_at))]))
            .expect("an idle check with a task due");
        await_lines(&host, "A's start after the restart", |lines| {
            lines
                .iter()
                .any(|line| of_alias(line, HostCode::EmulatorAutostartStarted, A))
        });
        assert_eq!(emulator_starts(&state), 1, "{action}: started again");
        host.close().expect("close the restarted host");
    }
}

// Fix round 1, item 3: every emulator an idle action may stop is in use (B's admission guard is held,
// as keyless work holds it), and A's, always on, is free. At the confirm time nothing is stopped and
// nothing told; A's is stopped another whole confirm time later and not 1 ms sooner.
#[test]
fn memr_16_the_last_resort_waits_another_confirm_time_while_every_other_emulator_is_in_use() {
    for action in ALWAYS_ON {
        let root = TempDir::new().expect("tempdir");
        let (a, b) = (instance_id(), instance_id());
        let (a_state, b_state) = (x_state(), x_state());
        let clock = Arc::new(ManualRuntimeClock::new(NOW, 0));
        let commit = commit_at(4 * GIB);
        let host = relief_host(
            &root,
            &clock,
            &commit,
            &[(A, a, &a_state, action), (B, b, &b_state, STOP)],
            json!({}),
        );
        let both = |at: u64| plans(&[(A, idle_plan(at)), (B, idle_plan(at))]);
        let admission = host
            .instance_admission_for_test(B)
            .expect("B's admission guard");
        let _work = admission.lock().expect("hold B's admission guard");

        relieve(&host, &both(NOW));
        clock.advance(CONFIRM_MS);
        relieve(&host, &both(NOW + CONFIRM_MS));
        clock.advance(CONFIRM_MS - 1);
        relieve(&host, &both(NOW + 2 * CONFIRM_MS - 1));
        assert_eq!(
            (stops(&a_state), stops(&b_state), relief_count(&host)),
            (0, 0, 0),
            "{action}: nothing stopped or told before another confirm time"
        );
        clock.advance(1);
        relieve(&host, &both(NOW + 2 * CONFIRM_MS));
        assert_eq!(host.await_idle_action_ends_for_test(1, GATE_WAIT), Some(1));
        assert_eq!((stops(&a_state), stops(&b_state)), (1, 0), "{action}: A's");
        assert_stop_told(&host, A, a, 4 * GIB, RELIEF, "always_on");
        assert_eq!(relief_count(&host), 1, "{action}: that stop alone told");
    }
}

// Fix round 1, item 3: the last resort's wait holds only while the commit stays below the line, and
// gives way to any other emulator free by then. B's is in use as A's wait begins; a sample at 10 GiB
// ends it, so that one confirm time after the commit fell again A's wait only begins anew and nothing
// is stopped; with B free by its end B's is stopped, not A's, which follows after another confirm
// time.
#[test]
fn memr_17_the_last_resorts_wait_ends_with_the_shortage_and_gives_way_to_another_emulator() {
    let root = TempDir::new().expect("tempdir");
    let (a, b) = (instance_id(), instance_id());
    let (a_state, b_state) = (x_state(), x_state());
    let clock = Arc::new(ManualRuntimeClock::new(NOW, 0));
    let commit = commit_at(4 * GIB);
    let host = relief_host(
        &root,
        &clock,
        &commit,
        &[(A, a, &a_state, "none"), (B, b, &b_state, STOP)],
        json!({}),
    );
    let both = |at: u64| plans(&[(A, idle_plan(at)), (B, idle_plan(at))]);
    let admission = host
        .instance_admission_for_test(B)
        .expect("B's admission guard");
    {
        let _work = admission.lock().expect("hold B's admission guard");
        relieve(&host, &both(NOW));
        clock.advance(CONFIRM_MS);
        relieve(&host, &both(NOW + CONFIRM_MS));
        commit.available.store(10 * GIB, Ordering::Release);
        relieve(&host, &both(NOW + CONFIRM_MS));
        commit.available.store(4 * GIB, Ordering::Release);
        relieve(&host, &both(NOW + CONFIRM_MS));
        clock.advance(CONFIRM_MS);
        relieve(&host, &both(NOW + 2 * CONFIRM_MS));
        assert_eq!(
            (stops(&a_state), stops(&b_state), relief_count(&host)),
            (0, 0, 0),
            "A's wait begins anew after the commit was back"
        );
    }
    clock.advance(CONFIRM_MS);
    relieve(&host, &both(NOW + 3 * CONFIRM_MS));
    assert_eq!(host.await_idle_action_ends_for_test(1, GATE_WAIT), Some(1));
    assert_eq!((stops(&a_state), stops(&b_state)), (0, 1), "B's, free now");
    assert_stop_told(&host, B, b, 4 * GIB, RELIEF, "idle");

    relieve(&host, &both(NOW + 3 * CONFIRM_MS));
    clock.advance(CONFIRM_MS);
    relieve(&host, &both(NOW + 4 * CONFIRM_MS));
    assert_eq!(host.await_idle_action_ends_for_test(2, GATE_WAIT), Some(2));
    assert_eq!((stops(&a_state), stops(&b_state)), (1, 1), "then A's");
    assert_stop_told(&host, A, a, 4 * GIB, RELIEF, "always_on");
}

// Fix round 1, item 1: B is under auto, which closed its application and left its emulator on: it
// sleeps, owing its wake. A's idle action keeps its emulator on, and A comes first by every other
// rule (blocked at its entry, first by alias). At the confirm time B's emulator is stopped, not A's,
// and B sleeps on as after stop_emulator, its wake no later than the one it owed; A's follows after
// another confirm time.
#[test]
fn memr_18_an_emulator_left_on_with_its_application_closed_is_stopped_before_any_always_on_one() {
    for action in ALWAYS_ON {
        let root = TempDir::new().expect("tempdir");
        let (a, b) = (instance_id(), instance_id());
        let (a_state, b_state) = (x_state(), x_state());
        let clock = Arc::new(ManualRuntimeClock::new(NOW, 0));
        let commit = commit_at(4 * GIB);
        let host = relief_host(
            &root,
            &clock,
            &commit,
            &[(A, a, &a_state, action), (B, b, &b_state, AUTO)],
            json!({}),
        );
        host.block_entry_for_test(A, "memr.task.a", NOW)
            .expect("A blocked at its entry");
        let owed = NOW + 4 * MINUTE_MS;
        host.close_application_by_idle_for_test(B, owed)
            .expect("B asleep, its application closed");
        let both = |at: u64| plans(&[(A, idle_plan(at)), (B, idle_plan(at))]);

        relieve(&host, &both(NOW));
        clock.advance(CONFIRM_MS);
        relieve(&host, &both(NOW + CONFIRM_MS));
        assert_eq!(host.await_idle_action_ends_for_test(1, GATE_WAIT), Some(1));
        assert_eq!(
            (stops(&a_state), stops(&b_state)),
            (0, 1),
            "{action}: B's alone"
        );
        assert_stop_told(&host, B, b, 4 * GIB, RELIEF, "idle");
        assert_eq!(
            kept_rows(&host),
            Some(vec![asleep_row(B, STOP, owed)]),
            "{action}: B sleeps on, its wake no later than it was"
        );

        relieve(&host, &both(NOW + CONFIRM_MS));
        clock.advance(CONFIRM_MS);
        relieve(&host, &both(NOW + 2 * CONFIRM_MS));
        assert_eq!(host.await_idle_action_ends_for_test(2, GATE_WAIT), Some(2));
        assert_eq!(
            (stops(&a_state), stops(&b_state)),
            (1, 1),
            "{action}: then A's"
        );
        assert_stop_told(&host, A, a, 4 * GIB, RELIEF, "always_on");
    }
}

// Fix round 1, items 1 and 2: A, under close_app, sleeps with its application closed and its emulator
// on. A stop of it given up on its key (the commit back at the line there) leaves it asleep after
// close_app, owing the same wake, with nothing told; the next one is carried out as the last resort
// and it sleeps on as after stop_emulator, marked always_on, owing that wake still.
#[test]
fn memr_19_a_closed_application_whose_emulators_stop_is_given_up_sleeps_on_owing_the_same_wake() {
    let root = TempDir::new().expect("tempdir");
    let a = instance_id();
    let a_state = x_state();
    let clock = Arc::new(ManualRuntimeClock::new(NOW, 0));
    // A sample and the first stop's read on its key; every later read below the line.
    let commit = commit_scripted(vec![Some(4 * GIB), Some(RELIEF)], 4 * GIB);
    let host = relief_host(
        &root,
        &clock,
        &commit,
        &[(A, a, &a_state, CLOSE)],
        json!({"relief_confirm_ms": 0}),
    );
    let owed = NOW + 4 * MINUTE_MS;
    host.close_application_by_idle_for_test(A, owed)
        .expect("A asleep, its application closed");
    let idle = plans(&[(A, idle_plan(NOW))]);

    relieve(&host, &idle);
    assert_eq!(host.await_idle_action_ends_for_test(1, GATE_WAIT), Some(1));
    assert_eq!((stops(&a_state), relief_count(&host)), (0, 0), "given up");
    assert_eq!(
        kept_rows(&host),
        Some(vec![asleep_row(A, CLOSE, owed)]),
        "asleep as before, owing the same wake"
    );

    relieve(&host, &idle);
    assert_eq!(host.await_idle_action_ends_for_test(2, GATE_WAIT), Some(2));
    assert_eq!(stops(&a_state), 1);
    assert_stop_told(&host, A, a, 4 * GIB, RELIEF, "always_on");
    assert_eq!(kept_rows(&host), Some(vec![always_on_row(A, owed)]));
}

// Fix round 1, item 1, the planner. An instance asleep after close_app with its emulator on is
// relief's to stop, under auto as any other and under close_app as the last resort. Its wake is then
// no later than the one it owes, and its application counts as held closed until the stop has ended.
// Given up or not performed the stop leaves it asleep as it was, owing the same wake (never active,
// with a closed application), and one not performed holds the next one back for its hold; done, it
// sleeps on as after stop_emulator and is not taken again. A wake the start owes names no planned
// time. An instance rested as relief took it is rested still when the stop is given up.
#[test]
fn memr_20_the_planner_takes_a_closed_application_from_its_sleep_and_gives_it_back_as_it_was() {
    let at = NOW;
    let (free, off) = (free_view(), off_view());
    let closed = KeptIdle {
        action: IdleAction::CloseApp,
        wake_at_unix_ms: Some(at + 4 * MINUTE_MS),
        woken: false,
        always_on: false,
    };
    let planned = Some(at + 5 * MINUTE_MS);
    for (action, last_resort) in [(AUTO_ACTION, false), (IdleAction::CloseApp, true)] {
        let (config, name) = (idle_keys(action), action.as_str());
        let may = |planner: &IdlePlanner, now: u64| {
            let plan = Some(idle_plan(now));
            (
                planner.may_relieve("x", &config, free, plan, now),
                planner.may_relieve_always_on("x", &config, free, plan, now),
            )
        };
        let allowed = (!last_resort, last_resort);
        let take = |planner: &mut IdlePlanner| {
            let wake = planner.relief_wake("x", planned);
            assert_eq!(wake, closed.wake_at_unix_ms, "{name}: the wake it owes");
            let taken = if last_resort {
                planner.relieve_always_on("x", wake)
            } else {
                planner.relieve("x", wake)
            };
            assert!(taken && planner.acting("x"), "{name}: taken");
            assert!(
                planner.applications_held_closed().contains("x"),
                "{name}: closed while its stop is under way"
            );
        };
        let kept = |planner: &IdlePlanner| planner.closed().get("x").copied();

        let mut planner = IdlePlanner::default();
        planner.restore("x", closed);
        assert_eq!(may(&planner, at), allowed, "{name}");
        take(&mut planner);
        planner.abandoned("x");
        assert_eq!(kept(&planner), Some(closed), "{name}: given up");

        take(&mut planner);
        planner.finished_at("x", IdleEnd::NotPerformed, at);
        assert_eq!(kept(&planner), Some(closed), "{name}: not performed");
        let held_through = at + 10 * MINUTE_MS;
        assert_eq!(
            may(&planner, held_through),
            (false, false),
            "{name}: the failed stop's hold"
        );
        assert_eq!(may(&planner, held_through + 1), allowed, "{name}: past it");

        take(&mut planner);
        planner.finished("x", IdleEnd::Done);
        assert_eq!(
            kept(&planner),
            Some(KeptIdle {
                action: IdleAction::StopEmulator,
                always_on: last_resort,
                ..closed
            }),
            "{name}: done"
        );
        assert!(!planner.applications_held_closed().contains("x"), "{name}");
        assert_eq!(
            planner.check("x", &config, off, Some(idle_plan(at)), at),
            None,
            "{name}: sleeps on"
        );
        assert_eq!(may(&planner, at), (false, false), "{name}: not taken again");
    }

    let mut planner = IdlePlanner::default();
    planner.restore_owed("x", IdleAction::CloseApp, at);
    assert_eq!(planner.relief_wake("x", planned), planned, "the start's");

    let home = idle_keys(IdleAction::ReturnHome(10 * MINUTE_MS));
    let plan = Some(idle_plan(at));
    let mut planner = IdlePlanner::default();
    assert!(matches!(
        planner.check("x", &home, free, plan, at),
        Some(IdleStep::Rest { .. })
    ));
    planner.finished("x", IdleEnd::Done);
    assert!(planner.relieve_always_on("x", planned));
    planner.abandoned("x");
    assert!(planner.rested("x"), "rested still");
    assert_eq!(
        planner.check("x", &home, free, plan, at),
        None,
        "no second rest in the stretch"
    );
}

/// The `instance_idle_stop_withheld` records of the ledger, in order.
fn stop_withheld_records(host: &RuntimeHost) -> Vec<Outcome> {
    let events = all_events(host);
    phases(&events)
        .into_iter()
        .filter_map(|(_, phase)| match phase {
            RuntimeLifecyclePhase::DeviceStateObserved { outcome }
                if outcome.is(IdleCode::StopWithheld) =>
            {
                Some(outcome)
            }
            _ => None,
        })
        .collect()
}

// Fix round 1, item 4, through the host. Relief stops A, always on; its due task wakes it and its
// emulator is started again, but no run is admitted. With the commit short again relief leaves A's
// emulator on until ten minutes after the wake, and says so once: one instance_idle_stop_withheld with
// relief_cause always_on and that end. One millisecond past it relief stops A's emulator again.
#[test]
fn memr_21_a_wake_no_run_answered_withholds_relief_for_its_hold_from_the_wake_and_is_told_once() {
    let root = TempDir::new().expect("tempdir");
    let a = instance_id();
    let a_state = x_state();
    let clock = Arc::new(ManualRuntimeClock::new(NOW, 0));
    let commit = commit_at(4 * GIB);
    let host = relief_host(
        &root,
        &clock,
        &commit,
        &[(A, a, &a_state, "none")],
        json!({"relief_confirm_ms": 0}),
    );
    let idle = |at: u64| plans(&[(A, idle_plan(at))]);
    relieve(&host, &idle(NOW));
    assert_eq!(host.await_idle_action_ends_for_test(1, GATE_WAIT), Some(1));
    assert_eq!(stops(&a_state), 1);

    commit.available.store(RESERVE, Ordering::Release);
    a_state.emulator.script_read(stopped_state());
    host.check_idle_instances_for_test(&plans(&[(A, due_plan(NOW))]))
        .expect("an idle check with a task due");
    await_lines(&host, "A's start for its due task", |lines| {
        lines
            .iter()
            .any(|line| of_alias(line, HostCode::EmulatorAutostartStarted, A))
    });

    // Once the wake's claims (its startup package) have ended, only the wake keeps relief from A.
    commit.available.store(4 * GIB, Ordering::Release);
    wait_until("relief is kept from A by its wake alone", || {
        host.check_idle_instances_for_test(&idle(NOW))
            .expect("an idle check with nothing due");
        relieve(&host, &idle(NOW));
        !stop_withheld_records(&host).is_empty()
    });
    let held_through = NOW + 10 * MINUTE_MS;
    clock.advance(10 * MINUTE_MS);
    relieve(&host, &idle(held_through));
    assert_eq!(stops(&a_state), 1, "still held at the hold's end");
    let told = stop_withheld_records(&host);
    let [record] = &told[..] else {
        panic!("one instance_idle_stop_withheld: {told:?}");
    };
    for (key, expected) in [
        ("operation", json!("sample_performance")),
        ("alias", json!(A)),
        ("idle_action", json!(STOP)),
        ("idle_wake_cause", json!("task_due")),
        ("at_unix_ms", json!(NOW)),
        ("next_eligible_unix_ms", json!(held_through)),
        ("relief_cause", json!("always_on")),
    ] {
        assert_eq!(record.value(key), Some(&expected), "{key}");
    }

    clock.advance(1);
    relieve(&host, &idle(held_through + 1));
    assert_eq!(host.await_idle_action_ends_for_test(2, GATE_WAIT), Some(2));
    assert_eq!(stops(&a_state), 2, "stopped again past the hold");
    assert_eq!(stop_withheld_records(&host).len(), 1, "told once");
}
