// SPDX-License-Identifier: AGPL-3.0-only

//! EMU-HANG (0.12.139; the coordinator's rulings of 12-06; `contracts/emulator-control.md`,
//! "Restart" and "Rungs"; `contracts/runtime-config.md`, "What wakes an idle instance"). A hung
//! emulator the vendor's stop cannot stop: the idle action's Stop failed round after round, and a
//! fenced instance's ladder skipped its emulator restart for want of the commit that very emulator
//! held. Required state:
//! - 1 (H1): an idle `stop_emulator` whose readiness wait expired waits for the old emulator as a
//!   restart's Stop does, ends the instance's one own emulator process at the bound, reads it
//!   stopped and is done: the endpoint pending, the instance asleep owing its wake, no second Stop,
//!   and its wake is the configured start;
//! - 2 (H1, H2): ended nothing (several found, a command line that cannot be read, the switch
//!   off), the Stop fails as before saying why, and the idle check holds the next Stop back for the
//!   hold ASLEEP-3's rule gives, told once per failure, doubled for a second failure in a row; the
//!   planner alone: doubled up to two hours, every tier and relief held, and a stop done ends the
//!   streak;
//! - 3: a person's single `stop` that cannot stop ends nothing;
//! - 4: a healthy idle Stop records what it recorded before;
//! - 5: another instance is neither held nor ended;
//! - 6 (H3): the rung of an instance no wake can bring back, its emulator running and the commit a
//!   share short, passes by the commit its own Stop frees, says so, restarts, and while it is under
//!   way no other start passes;
//! - 7 (H3): the share not enough, the emulator read stopped or unknown: the rung is held as
//!   before; another start holding the turn held short, the share not enough either (H8: the rung
//!   is not behind it and is held by its own read, short);
//! - 8 (H4): a person's control refused before its key leaves the watch's count; one granted clears
//!   it;
//! - 9 (H4): the watch's recognition of a running emulator whose self-check passes is told
//!   `emulator_autostart_recognized`, and no `emulator_autostart_skipped` is on that path;
//! - fix round 1: 10 (H5), a last status read at the wait's bound that takes 9.9 s still lets the
//!   end and the Stop through; 11 and 12 (H6), a pause that came since the Stop ends nothing and
//!   the Stop fails `instance_held`, and without it the same Stop ends the process; 13 (H7), a rung
//!   the credit lets through while the spacing holds is held behind another start, not short.
//! - H8 (the coordinator's rulings of 12-07): with C's automatic start holding the turn, held short,
//!   14, B's rung counting its own Stop goes ahead of C and restarts; 15, C is then held by the
//!   rung's mark until B's Start returns and starts 30 s after it; 16, a pass only by the credit
//!   names C (`commit_stop_credit_overtaken_alias`), none with no holder, and a read enough by
//!   itself passes with no record; 17, C passed and about to start is not gone ahead of; 18, nor is
//!   C held by where the emulator host program runs; 19, nor with B read stopped or unknown, or the
//!   credit 0; 20 (H8-6), a claim that panics holding the turn gives it back to the next one.
//!
//! Tests 10 to 12 run the idle host on a step clock that, armed at the wait's bound, moves on by a
//! read's time or holds the waiting worker there for the test.
//! Test 9's host is `gate_emu_bind`'s: one instance the Runtime holds pending, its emulator running.
//! The idle hosts (1 to 5, 8) are `gate_idle1_host`'s two instances on the Runtime's manual clock,
//! whose waits move it: X, whose idle action is `stop_emulator` (its configured emulator start and
//! a startup package), discovery-bound to the scripted emulator with the process table of
//! `gate_503_emu_unstop`, and Y, a direct-run instance; the scheduler's plan for X is a fixed input.
//! The ladder hosts (6, 7) are `gate_503_mem3`'s, with `emulator_control.start_ramp_reserve_bytes`
//! 6 GiB, reached by a person's device drill. So are H8's (14 to 20), B with no idle action and C,
//! the share 6 GiB unless a cell says otherwise; 18's provider also answers `gate_511_hostdesk2`'s
//! scripted reads of where the emulator host program runs. Every wait returns as soon as what it
//! waits for has happened; `GATE_WAIT` only bounds a broken run.

use super::emulator_controller::{
    EmulatorCall, FAKE_EMULATOR_PORT, FakeEmulatorController, ScriptedControl, running_state,
    stopped_state,
};
use super::gate_369_s6c::{GATE_WAIT, connectivity, control, head, instance_status, pause, stop};
use super::gate_403::status_fence;
use super::gate_503_emu_unstop::{
    CREATED_BEFORE, ROOT, instance_zero, one_record, records, stop_wait_expired, table,
    virtual_machine, vm_shaped_device,
};
use super::gate_503_mem3::{
    B, C, Commit, GATE_READ_MS, GIB, LATER_MS, LIMIT, NOW, RESERVE, SPACING_MS,
    assert_behind_a_start_under_way, assert_commit_short, automatic_start_held,
    automatic_start_spaced_from_the_rung, await_started, commit_at, drill, drill_ended, drill_sent,
    gate_count, gate_records, held_before_the_stop, hold_rung_before, mem3_host,
    mem3_host_providing, reads, restarted, stamp,
};
use super::gate_511_hostdesk2::{answer, script, split, together};
use super::gate_idle1p::{
    NOW_UNIX_MS, WAKE_UNIX_MS, X_ALIAS, emulator_starts, idle_records, kept_rows, stops,
    wake_records, x_plan_at, x_row, x_state,
};
use super::instance_workers::{all_events, phases, wait_until};
use super::*;
use crate::codes::{HostCode, IdleCode, IdleLocation, InstanceProcessProblem};
use crate::idle_action::{FailedStopHold, IdleEnd, IdlePlan, IdlePlanner, IdleStep, IdleView};
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    EmulatorHostPlace, EmulatorHostPlacement, EmulatorHostSide, EmulatorInstanceAction,
    EmulatorRunningState, InstanceStuckRecovery, RuntimeConfigManifest, RuntimeLifecyclePhase,
    RuntimePayload, SchedulingPauseScope,
};
use actingcommand_device::DeviceProcessPresence;
use actingcommand_device::codes::DeviceStage;
use actingcommand_host_metrics::NetworkConnectivity;
use actingcommand_runtime_config::{
    AutoGaps, DefaultsFile, IdleAction, IdleConfig, annotate_settable, mechanism_rows,
    render_parameters,
};
use serde_json::{Value, json};

const STOP: EmulatorInstanceAction = EmulatorInstanceAction::Stop;
const Y_ALIAS: &str = "emu_hang.instance.y";
const MINUTE: u64 = 60_000;
const HOUR: u64 = 60 * MINUTE;
/// The hold after a first failed idle stop under the factory lead of 5 minutes: 10 minutes.
const FIRST_HOLD_MS: u64 = 10 * MINUTE;
/// The commit the rung counts its own Stop to free: `start_ramp_reserve_bytes` of the ladder hosts.
const CREDIT: u64 = 6 * GIB;
/// The ladder hosts' available commit: below the 16 GiB reserve, at it with the credit.
const SHORT_BY_A_SHARE: u64 = 12 * GIB;
/// Tests 10 to 12: `emulator_control.restart_exit_wait_ms`, the bound of the wait for the old
/// emulator.
const EXIT_WAIT_MS: u64 = 5_000;
/// Test 10: how long the last status read at that bound takes, short of its own 10 s bound.
const SLOW_LAST_READ_MS: u64 = 9_900;

fn id_text(instance: InstanceId) -> String {
    match serde_json::to_value(instance).expect("instance id encodes") {
        Value::String(text) => text,
        other => panic!("an instance id is a string: {other}"),
    }
}

/// The configuration actingd assembles over the defaults file: X's entry names `start_emulator`
/// and the idle action `stop_emulator`; the `emulator_control` section names the watch off and the
/// members of `section`.
fn hang_manifest(x: InstanceId, section: Value) -> RuntimeConfigManifest {
    let id = id_text(x);
    let mut emulator_control = section;
    emulator_control["watch_enabled"] = json!(false);
    let file = json!({
        "instances": [{
            "instance_id": id,
            "start_emulator": true,
            "idle": {"action": "stop_emulator"}
        }],
        "emulator_control": emulator_control,
    });
    let (_, defaults) = DefaultsFile::shipped().expect("the defaults file parses");
    let mut parameters = render_parameters(
        &mechanism_rows(),
        std::slice::from_ref(&id),
        &defaults,
        &file,
        &|_| None,
    )
    .expect("the sections resolve");
    annotate_settable(&mut parameters).expect("every key is in the key table");
    RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters,
    }
}

struct Hang {
    host: RuntimeHost,
    x: InstanceId,
    x_state: Arc<FakeState>,
    y_package: String,
    clock: Arc<ManualRuntimeClock>,
    _root: TempDir,
}

/// X (its process table `processes`; none: the provider reads none) and Y, on the manual clock,
/// X's stuck recovery off so no ladder acts on it, `section` added to `emulator_control`.
fn hang_host(processes: Option<Arc<FakeInstanceProcesses>>, section: Value) -> Hang {
    let clock = Arc::new(ManualRuntimeClock::new(NOW_UNIX_MS, 0));
    let started = start_hang(processes, section, clock.clone());
    Hang {
        host: started.host,
        x: started.x,
        x_state: started.x_state,
        y_package: started.y_package,
        clock,
        _root: started.root,
    }
}

/// A started host of [`hang_host`]'s instances, on any Runtime clock.
struct Started {
    host: RuntimeHost,
    x: InstanceId,
    x_state: Arc<FakeState>,
    y_package: String,
    root: TempDir,
}

/// [`hang_host`]'s host on `clock`.
fn start_hang(
    processes: Option<Arc<FakeInstanceProcesses>>,
    section: Value,
    clock: Arc<dyn RuntimeClock>,
) -> Started {
    let root = TempDir::new().expect("tempdir");
    let x_state = x_state();
    *x_state
        .instance_processes
        .lock()
        .expect("the process table slot") = processes;
    let y_state = Arc::new(FakeState::default());
    let y_package = super::gate_369s5::direct_run_package(&root, &y_state);
    let package_path = root.path().join("emu-hang-startup-package.zip");
    fs::write(&package_path, neutral_contained_task_package(true)).expect("write startup package");
    let startup = ContainedTaskRequest::new(package_path.to_string_lossy().into_owned())
        .and_then(|request| request.with_response_deadline_ms(60_000))
        .expect("startup package request");
    let x = instance_id();
    let (read, _reads) = connectivity(Vec::new(), NetworkConnectivity::Internet);
    let host = RuntimeHost::start(
        config(&root)
            .with_runtime_clock(clock)
            .with_stuck_recovery(BTreeMap::from([(
                X_ALIAS.to_owned(),
                InstanceStuckRecovery {
                    enabled: false,
                    cooldown_secs: 600,
                },
            )]))
            .with_emulator_autostart(vec![X_ALIAS.to_owned()])
            .with_network_connectivity_for_test(read)
            .with_startup_packages(BTreeMap::from([(X_ALIAS.to_owned(), startup)]))
            .with_config_manifest(hang_manifest(x, section)),
        Arc::new(FakeProvider::from_entries([
            (X_ALIAS.to_owned(), x, Arc::clone(&x_state)),
            (Y_ALIAS.to_owned(), instance_id(), y_state),
        ])),
    )
    .expect("runtime host");
    Started {
        host,
        x,
        x_state,
        y_package,
        root,
    }
}

/// The Runtime clock of tests 10 to 12: as the manual clock (a wait moves it on by the wait and
/// returns at once), and, once armed, the wait that brings its monotonic reading to the armed time
/// or past it also moves it on by the armed step and then runs the armed hook: a last status read
/// at the bound that took that long, or what happens meanwhile.
struct StepClock {
    unix_ms: AtomicU64,
    monotonic_ms: AtomicU64,
    at_ms: AtomicU64,
    step_ms: AtomicU64,
    hook: std::sync::Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl StepClock {
    fn new() -> Self {
        Self {
            unix_ms: AtomicU64::new(NOW_UNIX_MS),
            monotonic_ms: AtomicU64::new(0),
            at_ms: AtomicU64::new(u64::MAX),
            step_ms: AtomicU64::new(0),
            hook: std::sync::Mutex::new(None),
        }
    }

    /// Arms the step `after_ms` from now on the monotonic clock: `step_ms` more, then `hook`.
    fn arm(&self, after_ms: u64, step_ms: u64, hook: Option<Box<dyn FnOnce() + Send>>) {
        *self.hook.lock().expect("the step's hook") = hook;
        self.step_ms.store(step_ms, Ordering::SeqCst);
        let now = self.monotonic_ms.load(Ordering::SeqCst);
        self.at_ms
            .store(now.saturating_add(after_ms), Ordering::SeqCst);
    }

    /// Whether the armed step was taken.
    fn stepped(&self) -> bool {
        self.at_ms.load(Ordering::SeqCst) == u64::MAX
    }
}

impl RuntimeClock for StepClock {
    fn sample(&self) -> RuntimeHostResult<RuntimeClockSample> {
        Ok(RuntimeClockSample {
            unix_ms: self.unix_ms.load(Ordering::SeqCst),
            monotonic_ms: self.monotonic_ms.load(Ordering::SeqCst),
        })
    }

    fn pause(&self, duration: Duration) {
        let duration_ms = u64::try_from(duration.as_millis()).unwrap_or(u64::MAX);
        self.unix_ms.fetch_add(duration_ms, Ordering::SeqCst);
        let now = self
            .monotonic_ms
            .fetch_add(duration_ms, Ordering::SeqCst)
            .saturating_add(duration_ms);
        if now >= self.at_ms.load(Ordering::SeqCst)
            && self.at_ms.swap(u64::MAX, Ordering::SeqCst) != u64::MAX
        {
            let step_ms = self.step_ms.load(Ordering::SeqCst);
            self.unix_ms.fetch_add(step_ms, Ordering::SeqCst);
            self.monotonic_ms.fetch_add(step_ms, Ordering::SeqCst);
            let hook = self.hook.lock().expect("the step's hook").take();
            if let Some(hook) = hook {
                hook();
            }
        }
    }
}

/// The manual clock's Unix reading now.
fn unix_now(clock: &ManualRuntimeClock) -> u64 {
    clock.sample().expect("the manual clock").unix_ms
}

/// One idle check at `at` (the clock set there) with X's plan evaluated then.
fn check_at(hang: &Hang, at: u64) {
    hang.clock.set_unix_ms(at);
    hang.host
        .check_idle_instances_for_test(&x_plan_at(at))
        .expect("the idle check");
}

/// X's idle stop: a check now, its action awaited (the `ended`-th to end); returns the clock's
/// readings before the check and after the action's end, between which its end was reported.
fn idle_stop(hang: &Hang, ended: u64) -> (u64, u64) {
    let from = unix_now(&hang.clock);
    hang.host
        .check_idle_instances_for_test(&x_plan_at(from))
        .expect("the idle check");
    assert_eq!(
        hang.host.await_idle_action_ends_for_test(ended, GATE_WAIT),
        Some(ended),
        "X's idle action ended"
    );
    (from, unix_now(&hang.clock))
}

/// A check at `at` while the test holds X's admission guard, as work on X does: X, failed, is
/// active again.
fn work_on_x(hang: &Hang, at: u64) {
    let admission = hang
        .host
        .instance_admission_for_test(X_ALIAS)
        .expect("X's admission guard");
    let _held = admission.lock().expect("hold X's admission guard");
    check_at(hang, at);
}

/// The codes of the `runtime.failed` records under `x` after `after`, in ledger order.
fn failed_codes(host: &RuntimeHost, x: InstanceId, after: u64) -> Vec<String> {
    all_events(host)
        .iter()
        .filter(|event| event.sequence() > after && event.links().instance_id() == Some(&x))
        .filter_map(|event| match event.payload() {
            EventPayload::Runtime(RuntimePayload::Failed(record)) => {
                Some(record.outcome().code().as_str().to_owned())
            }
            _ => None,
        })
        .collect()
}

/// How many events of `event_type` are recorded under `x` after `after`.
fn under_x(host: &RuntimeHost, x: InstanceId, after: u64, event_type: EventType) -> usize {
    all_events(host)
        .iter()
        .filter(|event| {
            event.sequence() > after
                && event.links().instance_id() == Some(&x)
                && event.event_type() == event_type
        })
        .count()
}

/// X's `instance_idle_held_after_failed_stop` records, in order.
fn held_records(host: &RuntimeHost, x: InstanceId) -> Vec<Outcome> {
    let events = all_events(host);
    phases(&events)
        .into_iter()
        .filter(|(event, _)| event.links().instance_id() == Some(&x))
        .filter_map(|(_, phase)| match phase {
            RuntimeLifecyclePhase::DeviceStateObserved { outcome }
                if outcome.code().as_str() == IdleCode::HeldAfterFailedStop.as_str() =>
            {
                Some(outcome)
            }
            _ => None,
        })
        .collect()
}

/// The one record of X's action done.
fn action_done() -> Vec<String> {
    vec![format!(
        "{} {}",
        IdleCode::Taken.as_str(),
        IdleLocation::Action.as_str()
    )]
}

/// The emulator calls after `mark` that read its status.
fn status_reads(state: &FakeState, mark: usize) -> usize {
    state.emulator.calls()[mark..]
        .iter()
        .filter(|call| **call == EmulatorCall::ReadState)
        .count()
}

fn value(outcome: &Outcome, key: &str) -> Option<Value> {
    outcome.value(key).cloned()
}

// 1 (H1): X's idle Stop exits and its readiness wait expires while the old emulator runs on. At
// emulator_control.restart_exit_wait_ms its own emulator process (4100) is ended, the status reads
// stopped and the Stop counts as stopped: no failure pair, the endpoint pending, its process read,
// its end and emulator_stop_process_unverified in that order, one command.validated, the action
// done and X kept asleep with its wake. A later check sends no second Stop; at the wake the
// configured start starts the emulator.
#[test]
fn emu_hang_1_an_idle_stop_that_cannot_stop_ends_the_process_reads_stopped_and_sleeps() {
    let processes = instance_zero(true);
    let hang = hang_host(Some(Arc::clone(&processes)), json!({}));
    stop_wait_expired(&hang.x_state);
    let before = head(&hang.host);

    idle_stop(&hang, 1);

    assert_eq!(stops(&hang.x_state), 1, "one Stop");
    assert_eq!(processes.ended(), vec![4_100], "its own process alone");
    assert_eq!(
        hang.x_state.emulator.bound_port(),
        None,
        "the endpoint pending"
    );
    assert!(
        records(&hang.host, HostCode::EmulatorControlWaitTimeout).is_empty(),
        "the Stop did not fail"
    );
    assert_eq!(
        under_x(&hang.host, hang.x, before, EventType::CommandRejected),
        0
    );
    assert_eq!(
        under_x(&hang.host, hang.x, before, EventType::CommandValidated),
        1
    );
    let codes = failed_codes(&hang.host, hang.x, before);
    let at = |code: HostCode| {
        codes
            .iter()
            .position(|seen| seen == code.as_str())
            .unwrap_or_else(|| panic!("{}: {codes:?}", code.as_str()))
    };
    assert!(
        at(HostCode::EmulatorInstanceProcessesRead) < at(HostCode::EmulatorInstanceProcessEnded)
            && at(HostCode::EmulatorInstanceProcessEnded)
                < at(HostCode::EmulatorStopProcessUnverified),
        "{codes:?}"
    );
    let (severity, ended) = one_record(&hang.host, HostCode::EmulatorInstanceProcessEnded);
    assert_eq!(severity, EventSeverity::Warning);
    assert_eq!(value(&ended, "pid"), Some(json!(4_100)));
    let (_, unverified) = one_record(&hang.host, HostCode::EmulatorStopProcessUnverified);
    assert_eq!(
        value(&unverified, "device_process_present"),
        Some(json!(DeviceProcessPresence::Unknown.as_str()))
    );
    assert_eq!(idle_records(&hang.host, hang.x, before), action_done());
    assert_eq!(
        kept_rows(&hang.host),
        Some(vec![x_row(Some(WAKE_UNIX_MS))]),
        "X asleep with its wake"
    );

    // A later check: no second Stop.
    check_at(&hang, NOW_UNIX_MS + 30 * MINUTE);
    assert_eq!(stops(&hang.x_state), 1, "no second Stop");

    // The wake: the configured start (its claim reads the status once and finds it stopped).
    let asleep = head(&hang.host);
    hang.x_state.emulator.script_read(stopped_state());
    check_at(&hang, WAKE_UNIX_MS);
    assert_eq!(idle_records(&hang.host, hang.x, asleep), wake_records());
    wait_until("the wake's configured start", || {
        emulator_starts(&hang.x_state) == 1
    });
    assert!(hang.host.fatal_error().expect("runtime health").is_none());
    let Hang { host, .. } = hang;
    host.close().expect("close the host");
}

// 2 (H1, H2): nothing ends the old emulator: two own processes (several_found), one whose command
// line cannot be read (command_line_unreadable), end_unstoppable_instance false (unread). Each
// time X's idle Stop fails as before, emulator_control_wait_timeout naming why and no end, and the
// action is not done. Work on X makes it active again; the next check holds its Stop back, once
// recorded (stop_emulator, attempts 1, the hold's end 10 minutes after the failure), still at that
// end. Two own processes: just after the end the Stop is sent again and fails again; held again,
// now 20 minutes, attempts 2.
#[test]
fn emu_hang_2_an_idle_stop_that_cannot_end_fails_with_why_and_holds_the_next_stop() {
    let mut unreadable = vm_shaped_device(4_100, ROOT, 0, CREATED_BEFORE, true);
    unreadable.command_line = None;
    let cases = [
        (
            InstanceProcessProblem::SeveralFound,
            table(
                0,
                vec![
                    vm_shaped_device(4_100, ROOT, 0, CREATED_BEFORE, true),
                    vm_shaped_device(4_101, ROOT, 0, CREATED_BEFORE, true),
                    virtual_machine(4_200, "12.0", 0),
                ],
                true,
            ),
            json!({}),
        ),
        (
            InstanceProcessProblem::CommandLineUnreadable,
            table(0, vec![unreadable, virtual_machine(4_200, "12.0", 0)], true),
            json!({}),
        ),
        (
            InstanceProcessProblem::Unread,
            instance_zero(true),
            json!({"end_unstoppable_instance": false}),
        ),
    ];
    for (problem, processes, section) in cases {
        let what = problem.as_str();
        let hang = hang_host(Some(Arc::clone(&processes)), section);
        stop_wait_expired(&hang.x_state);
        let before = head(&hang.host);

        let (from, until) = idle_stop(&hang, 1);

        assert_eq!(stops(&hang.x_state), 1, "{what}");
        assert!(processes.ended().is_empty(), "{what}: nothing ended");
        let failures = records(&hang.host, HostCode::EmulatorControlWaitTimeout);
        let [(_, failure)] = &failures[..] else {
            panic!("{what}: one failed Stop: {failures:?}");
        };
        assert_eq!(
            value(failure, "instance_process_problem"),
            Some(json!(what)),
            "{what}"
        );
        assert_eq!(value(failure, "ended_process_count"), None, "{what}");
        assert!(
            idle_records(&hang.host, hang.x, before).is_empty(),
            "{what}: not done"
        );

        // Work on X, then a check: the Stop is held back, recorded once.
        work_on_x(&hang, until + MINUTE);
        check_at(&hang, until + 2 * MINUTE);
        let held = held_records(&hang.host, hang.x);
        let [record] = &held[..] else {
            panic!("{what}: one hold record: {held:?}");
        };
        assert_eq!(
            value(record, "idle_action"),
            Some(json!(IdleAction::StopEmulator.as_str()))
        );
        assert_eq!(value(record, "attempts"), Some(json!(1)), "{what}");
        let end = value(record, "next_eligible_unix_ms")
            .and_then(|end| end.as_u64())
            .expect("the hold's end");
        assert!(
            (from..=until).contains(&(end - FIRST_HOLD_MS)),
            "{what}: 10 minutes from the failure"
        );
        check_at(&hang, end);
        assert_eq!(stops(&hang.x_state), 1, "{what}: held at its end");
        assert_eq!(held_records(&hang.host, hang.x).len(), 1, "{what}: once");

        if problem == InstanceProcessProblem::SeveralFound {
            // Just after the end: sent again, failed again, held twice as long.
            stop_wait_expired(&hang.x_state);
            hang.clock.set_unix_ms(end + 1);
            let (from, until) = idle_stop(&hang, 2);
            assert_eq!(stops(&hang.x_state), 2, "sent again after the hold");
            work_on_x(&hang, until + MINUTE);
            check_at(&hang, until + 2 * MINUTE);
            let held = held_records(&hang.host, hang.x);
            let [_, second] = &held[..] else {
                panic!("two hold records: {held:?}");
            };
            assert_eq!(value(second, "attempts"), Some(json!(2)));
            let second_end = value(second, "next_eligible_unix_ms")
                .and_then(|end| end.as_u64())
                .expect("the second hold's end");
            assert!(
                (from..=until).contains(&(second_end - 2 * FIRST_HOLD_MS)),
                "20 minutes from the second failure"
            );
            assert_eq!(stops(&hang.x_state), 2, "held again");
        }
        assert!(hang.host.fatal_error().expect("runtime health").is_none());
        let Hang { host, .. } = hang;
        host.close().expect("close the host");
    }
}

// 2 (H2), the planner: an instance free, its emulator running, a task four hours away. Each idle
// stop that fails in a row holds the next one back from its failure, 10, 20, 40, 80, then 120
// minutes and no longer, relief's stop too, recorded once each, still held at the hold's end and
// taken just after it. Under auto the tier the gap gives (close_app) is held back as well. A stop
// done ends the streak: the next failure holds 10 minutes again.
#[test]
fn emu_hang_2_the_hold_doubles_up_to_two_hours_holds_every_tier_and_a_stop_done_ends_it() {
    const NODE: &str = "node-a";
    const T0: u64 = 1_800_000_000_000;
    const STOP_CONFIG: IdleConfig = IdleConfig {
        action: IdleAction::StopEmulator,
        min_gap_ms: 30 * MINUTE,
        close_app_wake_lead_ms: 5 * MINUTE,
        stop_emulator_wake_lead_ms: 5 * MINUTE,
    };
    let free = IdleView {
        emulator_on: true,
        app_wakeable: true,
        emulator_wakeable: true,
        ..IdleView::default()
    };
    let busy = IdleView {
        leased: true,
        ..free
    };
    let plan = |at: u64, next: u64| {
        Some(IdlePlan {
            evaluated_at_unix_ms: at,
            due_now: false,
            next_wake_unix_ms: Some(next),
            reading_due_unix_ms: None,
        })
    };
    let far = |at: u64| plan(at, at + 4 * HOUR);
    let stop_step = |at: u64| {
        Some(IdleStep::Act {
            action: IdleAction::StopEmulator,
            next_due_unix_ms: Some(at + 4 * HOUR),
            wake_at_unix_ms: Some(at + 4 * HOUR - 5 * MINUTE),
        })
    };
    // A failed stop at `failed_at`, then work and a free check: held, its record once.
    let failed_and_held = |planner: &mut IdlePlanner, failed_at: u64| {
        planner.finished_at(NODE, IdleEnd::NotPerformed, failed_at);
        assert_eq!(
            planner.check(NODE, &STOP_CONFIG, busy, far(failed_at + 1), failed_at + 1),
            None
        );
        let now = failed_at + 2;
        assert_eq!(
            planner.check(NODE, &STOP_CONFIG, free, far(now), now),
            None,
            "held"
        );
        assert!(
            !planner.may_relieve(NODE, &STOP_CONFIG, free, far(now), now),
            "relief held too"
        );
        let record = planner.take_failed_stop_hold(NODE, &STOP_CONFIG);
        assert_eq!(
            planner.take_failed_stop_hold(NODE, &STOP_CONFIG),
            None,
            "once"
        );
        record
    };

    let mut planner = IdlePlanner::default();
    let mut now = T0;
    for (failures, hold_minutes) in [(1, 10), (2, 20), (3, 40), (4, 80), (5, 120), (6, 120)] {
        assert_eq!(
            planner.check(NODE, &STOP_CONFIG, free, far(now), now),
            stop_step(now),
            "{failures}: the stop"
        );
        let end = now + hold_minutes * MINUTE;
        assert_eq!(
            failed_and_held(&mut planner, now),
            Some(FailedStopHold {
                action: IdleAction::StopEmulator.as_str(),
                failures,
                next_eligible_unix_ms: end,
            }),
            "{failures}"
        );
        assert_eq!(
            planner.check(NODE, &STOP_CONFIG, free, far(end), end),
            None,
            "{failures}: held at its end"
        );
        assert_eq!(planner.take_failed_stop_hold(NODE, &STOP_CONFIG), None);
        assert!(
            planner.may_relieve(NODE, &STOP_CONFIG, free, far(end + 1), end + 1),
            "{failures}: relief may stop it after the hold"
        );
        now = end + 1;
    }

    // A stop done ends the streak; woken again, the next failure holds 10 minutes.
    assert_eq!(
        planner.check(NODE, &STOP_CONFIG, free, far(now), now),
        stop_step(now)
    );
    planner.finished_at(NODE, IdleEnd::Done, now);
    let stopped = IdleView {
        emulator_on: false,
        ..free
    };
    let woken = now + MINUTE;
    let due = Some(IdlePlan {
        evaluated_at_unix_ms: woken,
        due_now: true,
        next_wake_unix_ms: None,
        reading_due_unix_ms: None,
    });
    assert!(matches!(
        planner.check(NODE, &STOP_CONFIG, stopped, due, woken),
        Some(IdleStep::Wake { .. })
    ));
    let free_again = woken + MINUTE;
    assert_eq!(
        planner.check(NODE, &STOP_CONFIG, free, far(free_again), free_again),
        stop_step(free_again)
    );
    assert_eq!(
        failed_and_held(&mut planner, free_again),
        Some(FailedStopHold {
            action: IdleAction::StopEmulator.as_str(),
            failures: 1,
            next_eligible_unix_ms: free_again + FIRST_HOLD_MS,
        }),
        "the streak starts over"
    );

    // Under auto: the gap of three hours stops the emulator; that failed, the gap of an hour, which
    // would close the application, is held back too.
    let auto = IdleConfig {
        action: IdleAction::Auto(AutoGaps {
            return_home_min_gap_ms: 5 * MINUTE,
            stop_emulator_min_gap_ms: 2 * HOUR,
        }),
        ..STOP_CONFIG
    };
    let mut planner = IdlePlanner::default();
    assert_eq!(
        planner.check(NODE, &auto, free, plan(T0, T0 + 3 * HOUR), T0),
        Some(IdleStep::Act {
            action: IdleAction::StopEmulator,
            next_due_unix_ms: Some(T0 + 3 * HOUR),
            wake_at_unix_ms: Some(T0 + 3 * HOUR - 5 * MINUTE),
        })
    );
    planner.finished_at(NODE, IdleEnd::NotPerformed, T0);
    assert_eq!(
        planner.check(NODE, &auto, busy, plan(T0 + 1, T0 + HOUR), T0 + 1),
        None
    );
    assert_eq!(
        planner.check(NODE, &auto, free, plan(T0 + 2, T0 + HOUR), T0 + 2),
        None,
        "close_app held"
    );
    assert_eq!(
        planner.take_failed_stop_hold(NODE, &auto),
        Some(FailedStopHold {
            action: IdleAction::CloseApp.as_str(),
            failures: 1,
            next_eligible_unix_ms: T0 + FIRST_HOLD_MS,
        })
    );
}

// 3: a person's single stop whose readiness wait expires while the emulator runs on ends nothing:
// it fails emulator_control_wait_timeout as before, without instance_process_problem, with one
// status read after it and no wait for the old emulator.
#[test]
fn emu_hang_3_a_persons_single_stop_still_ends_no_process() {
    let processes = instance_zero(true);
    let hang = hang_host(Some(Arc::clone(&processes)), json!({}));
    stop_wait_expired(&hang.x_state);
    let mark = hang.x_state.emulator.calls().len();

    let receipt = control(&hang.host, X_ALIAS, STOP, 9_301);

    assert_eq!(receipt.state(), RuntimeReceiptState::Failed, "{receipt:?}");
    assert!(
        receipt.outcome().is(HostCode::EmulatorControlWaitTimeout),
        "{receipt:?}"
    );
    assert_eq!(value(receipt.outcome(), "instance_process_problem"), None);
    assert!(processes.ended().is_empty(), "nothing ended");
    assert!(records(&hang.host, HostCode::EmulatorInstanceProcessEnded).is_empty());
    assert_eq!(
        status_reads(&hang.x_state, mark),
        1,
        "no wait for the old emulator"
    );
    assert!(hang.host.fatal_error().expect("runtime health").is_none());
    let Hang { host, .. } = hang;
    host.close().expect("close the host");
}

// 4: a healthy idle Stop (the vendor's stop confirmed) records as before: its process read alone,
// no status read, no end, no unverified stop, the action done.
#[test]
fn emu_hang_4_a_healthy_idle_stop_records_as_before() {
    // A changed name that cannot be confirmed sends no Stop and creates neither a wake
    // nor the failed-stop cooldown. The next check can stop the right emulator.
    {
        use super::emulator_controller::ScriptedName;
        let hang = hang_host(None, json!({}));
        hang.x_state
            .emulator
            .script_name(ScriptedName::Named("neutral-other"));
        hang.x_state.emulator.script_name(ScriptedName::Silent);
        let (_, at) = idle_stop(&hang, 1);
        assert_eq!(stops(&hang.x_state), 0);
        assert!(kept_rows(&hang.host).is_none_or(|rows| rows.is_empty()));
        hang.clock.set_unix_ms(at + MINUTE);
        idle_stop(&hang, 2);
        assert_eq!(stops(&hang.x_state), 1);
        assert!(held_records(&hang.host, hang.x).is_empty());
        hang.host.close().expect("close the host");
    }
    let processes = instance_zero(true);
    let hang = hang_host(Some(Arc::clone(&processes)), json!({}));
    let before = head(&hang.host);
    let mark = hang.x_state.emulator.calls().len();

    idle_stop(&hang, 1);

    assert_eq!(stops(&hang.x_state), 1);
    assert_eq!(status_reads(&hang.x_state, mark), 0, "no status read");
    assert_eq!(
        processes.reads.load(Ordering::Acquire),
        1,
        "one process read"
    );
    assert!(processes.ended().is_empty(), "nothing ended");
    assert_eq!(
        failed_codes(&hang.host, hang.x, before),
        [HostCode::EmulatorInstanceProcessesRead.as_str()]
    );
    assert_eq!(
        under_x(&hang.host, hang.x, before, EventType::CommandValidated),
        1
    );
    assert_eq!(idle_records(&hang.host, hang.x, before), action_done());
    assert_eq!(kept_rows(&hang.host), Some(vec![x_row(Some(WAKE_UNIX_MS))]));
    let Hang { host, .. } = hang;
    host.close().expect("close the host");
}

// 5: while X's idle Stop ends X's emulator process, instance 10's processes and X's virtual machine
// stay, and Y, another instance, is not fenced and runs: its direct run completes.
#[test]
fn emu_hang_5_another_instance_is_neither_held_nor_ended() {
    let processes = instance_zero(true);
    let hang = hang_host(Some(Arc::clone(&processes)), json!({}));
    stop_wait_expired(&hang.x_state);

    idle_stop(&hang, 1);

    assert_eq!(processes.ended(), vec![4_100]);
    let left = processes.left();
    for pid in [4_200, 4_110, 4_210] {
        assert!(left.contains(&pid), "{pid} stays: {left:?}");
    }
    assert_eq!(status_fence(&hang.host, Y_ALIAS), None, "Y is not fenced");
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let run = runtime_request(
        &ids,
        RuntimeOperation::run_contained_task(
            Y_ALIAS,
            ids.mint_holder_id().expect("holder"),
            ContainedTaskRequest::new(hang.y_package.clone()).expect("task request"),
        ),
    );
    let receipt = hang
        .host
        .process_request_for_test(&run, ConnectionId::new(9_501).expect("connection"))
        .expect("Y's run");
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    assert!(hang.host.fatal_error().expect("runtime health").is_none());
    let Hang { host, .. } = hang;
    host.close().expect("close the host");
}

// 6 (H3): B's idle wake cannot bring it back (no idle action), its emulator runs, the commit is
// 12 GiB, 4 GiB below the reserve and above it with B's share of 6 GiB. B's drill: its rung's ask
// before the Stop passes by that share, one recovery_emulator_start_stop_credited under B (the read,
// the limit, the reserve, the credit) and no short episode; it stops and is held before its Start.
// Meanwhile another rung's ask is behind it, and C's automatic start, the commit now 24 GiB, is
// held telling nothing. B's Start then returns and stamps the spacing; C starts 30 s after it.
#[test]
fn emu_hang_6_a_rung_passed_by_its_own_stop_restarts_and_holds_every_other_start() {
    let root = TempDir::new().expect("tempdir");
    let (b, c) = (instance_id(), instance_id());
    let (b_state, c_state) = (x_state(), x_state());
    let clock = Arc::new(ManualRuntimeClock::new(NOW, 0));
    let commit = commit_at(SHORT_BY_A_SHARE);
    let host = mem3_host(
        &root,
        &clock,
        &commit,
        &[(B, b, &b_state, None), (C, c, &c_state, None)],
        json!({"start_ramp_reserve_bytes": CREDIT}),
        |config| config,
    );
    clock.advance(LATER_MS);
    let (at, go) = hold_rung_before(&host, EmulatorInstanceAction::Start);
    let ladder = drill_sent(&host, B, 9_601);
    at.recv_timeout(GATE_WAIT)
        .expect("B's rung passed by its own Stop, stopped and is about to start");
    assert_eq!((stops(&b_state), emulator_starts(&b_state)), (1, 0));

    let credited = gate_records(&host, HostCode::RecoveryEmulatorStartStopCredited);
    let [record] = &credited[..] else {
        panic!("one recovery_emulator_start_stop_credited");
    };
    assert_eq!(record.instance, Some(b));
    for (key, expected) in [
        ("alias", json!(B)),
        ("commit_available_bytes", json!(SHORT_BY_A_SHARE)),
        ("commit_limit_bytes", json!(LIMIT)),
        ("commit_reserve_bytes", json!(RESERVE)),
        ("commit_stop_credit_bytes", json!(CREDIT)),
    ] {
        assert_eq!(value(&record.outcome, key), Some(expected), "{key}");
    }
    assert_eq!(gate_count(&host), 0, "no short episode");
    let behind = host
        .rung_start_held_for_test(C)
        .expect("another rung's ask")
        .expect("held");
    assert_behind_a_start_under_way(&behind);
    commit.available.store(24 * GIB, Ordering::Release);
    automatic_start_held(&host, &commit, &c_state, 9_602);

    go.send(()).expect("B's rung goes on");
    let events = drill_ended(&host, B, ladder);
    assert!(restarted(&events), "B's rung restarted");
    assert_eq!(emulator_starts(&b_state), 1, "B's Start");
    automatic_start_spaced_from_the_rung(&host, &clock, &commit, &c_state);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// 7 (H3): as before, B's rung is skipped before its Stop, stopping nothing and telling no credit:
// the commit 8 GiB (short with the share too: recovery_emulator_start_commit_short with 8 GiB);
// C's automatic start holding the turn, held short, the commit 8 GiB (H8: B's rung, its own Stop
// counted, is not behind C and is held by its own read, commit_short with 8 GiB); B's emulator
// stopped by a person, or its reading unknown after a person's Stop that failed with no read after
// it (commit_short with 12 GiB).
#[test]
fn emu_hang_7_without_the_credits_help_the_rung_is_held_as_before() {
    let (b, c) = (instance_id(), instance_id());
    let run = |what: &str, available: u64, before_the_drill: &dyn Fn(&RuntimeHost, &FakeState)| {
        let root = TempDir::new().expect("tempdir");
        let (b_state, c_state) = (x_state(), x_state());
        let clock = Arc::new(ManualRuntimeClock::new(NOW, 0));
        let commit = commit_at(available);
        let host = mem3_host(
            &root,
            &clock,
            &commit,
            &[(B, b, &b_state, None), (C, c, &c_state, None)],
            json!({"start_ramp_reserve_bytes": CREDIT}),
            |config| config,
        );
        clock.advance(LATER_MS);
        before_the_drill(&host, b_state.as_ref());
        let stops_before = stops(&b_state);
        let events = drill(&host, B, 9_701);
        assert_eq!(stops(&b_state), stops_before, "{what}: nothing stopped");
        assert_eq!(emulator_starts(&b_state), 0, "{what}: nothing started");
        assert!(
            gate_records(&host, HostCode::RecoveryEmulatorStartStopCredited).is_empty(),
            "{what}: no credit"
        );
        let held = held_before_the_stop(&events);
        assert!(host.fatal_error().expect("runtime health").is_none());
        host.close().expect("close host");
        held
    };

    let held = run("the share not enough", 8 * GIB, &|_, _| {});
    assert_commit_short(&held, 8 * GIB);

    let held = run(
        "another start holds the turn, held short",
        8 * GIB,
        &|host, _| {
            stop(host, C, 9_702);
            assert_eq!(host.enqueue_emulator_autostart().expect("enqueue"), 1);
            wait_until("C's short episode", || {
                !gate_records(host, HostCode::EmulatorAutostartCommitShort).is_empty()
            });
        },
    );
    assert_commit_short(&held, 8 * GIB);

    let held = run("B read stopped", SHORT_BY_A_SHARE, &|host, _| {
        stop(host, B, 9_703);
        assert!(matches!(
            instance_status(host, B).emulator_state(),
            EmulatorRunningState::Off { .. }
        ));
    });
    assert_commit_short(&held, SHORT_BY_A_SHARE);

    let held = run("B read unknown", SHORT_BY_A_SHARE, &|host, b_state| {
        b_state.emulator.script_control(
            STOP,
            ScriptedControl::Failed {
                stage: DeviceStage::MumuManagerControlExit.location(),
                exit_code: Some(1),
                last_state: None,
                device_process_present: Some(DeviceProcessPresence::Unknown),
            },
        );
        let failed = control(host, B, STOP, 9_704);
        assert_eq!(failed.state(), RuntimeReceiptState::Failed, "{failed:?}");
        assert_eq!(
            instance_status(host, B).emulator_state(),
            EmulatorRunningState::Unknown
        );
    });
    assert_commit_short(&held, SHORT_BY_A_SHARE);
}

// 8 (H4): the watch counts three restarts and two recognitions of X. A person's control of X that
// waits behind a client's lease is refused lease_queue_expired and leaves both counts; once the
// lease is released, a person's control granted its key clears both.
#[test]
fn emu_hang_8_a_refused_persons_control_leaves_the_watch_count() {
    let hang = hang_host(None, json!({}));
    hang.host
        .count_watch_requests_for_test(X_ALIAS, 3, 2)
        .expect("the watch's counts");
    let mut holder = TestClient::connect(&hang.host);
    let (_, token) = holder.acquire(X_ALIAS);

    let refused = control(&hang.host, X_ALIAS, STOP, 9_801);

    assert_eq!(refused.state(), RuntimeReceiptState::Denied, "{refused:?}");
    assert_eq!(
        refused.outcome().code().as_str(),
        SharedCode::LeaseQueueExpired.as_str(),
        "{refused:?}"
    );
    assert_eq!(
        hang.host.watch_requests_for_test(X_ALIAS).expect("counts"),
        (3, 2),
        "the refused control cleared nothing"
    );
    let release = holder.request(RuntimeOperation::ReleaseLease { token });
    assert_eq!(
        holder.send(&release).state(),
        RuntimeReceiptState::Completed
    );
    drop(holder);
    let granted = control(&hang.host, X_ALIAS, STOP, 9_802);
    assert_eq!(
        granted.state(),
        RuntimeReceiptState::Completed,
        "{granted:?}"
    );
    assert_eq!(
        hang.host.watch_requests_for_test(X_ALIAS).expect("counts"),
        (0, 0),
        "a granted control clears both"
    );
    let Hang { host, .. } = hang;
    host.close().expect("close the host");
}

// 9 (H4): an instance the Runtime holds pending (its emulator was stopped at the start) whose
// emulator runs, started outside the Runtime. The watch's first poll reads it running, the claim's
// read on its key and the recognition's own read too: the recognition binds the reported port and
// its self-check passes. Its report line is emulator_autostart_recognized (alias, watch_kind
// recognize); no emulator_autostart_skipped line is reported.
#[test]
fn emu_hang_9_a_recognition_that_passes_is_told_recognized_and_not_skipped() {
    const ALIAS: &str = "emu_hang.instance.pending";
    let root = TempDir::new().expect("tempdir");
    let state = Arc::new(FakeState {
        emulator: FakeEmulatorController::pending(),
        ..FakeState::default()
    });
    state.emulator_control.store(true, Ordering::Release);
    state.refuse_pending_opens.store(true, Ordering::Release);
    state.physical_task_geometry.store(true, Ordering::Release);
    state
        .transition_capture_after_input
        .store(true, Ordering::Release);
    state.observed_open.store(true, Ordering::Release);
    let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
    let host = RuntimeHost::start(
        config(&root).with_runtime_clock(clock.clone()),
        Arc::new(FakeProvider::one(ALIAS, instance_id(), Arc::clone(&state))),
    )
    .expect("runtime host started before its emulator");
    for _ in 0..3 {
        state
            .emulator
            .script_read(running_state(FAKE_EMULATOR_PORT));
    }

    host.start_emulator_watch().expect("the watch starts");
    clock.advance(MINUTE);
    host.await_emulator_watch_polls_for_test(1, GATE_WAIT)
        .expect("the first poll");
    let lines = host
        .emulator_autostart_reports()
        .await_lines_for_test(
            |lines| {
                lines
                    .iter()
                    .any(|line| line.is(HostCode::EmulatorAutostartRecognized))
            },
            GATE_WAIT,
        )
        .expect("the recognition's report line");

    let recognized = lines
        .iter()
        .filter(|line| line.is(HostCode::EmulatorAutostartRecognized))
        .collect::<Vec<_>>();
    let [line] = &recognized[..] else {
        panic!("one recognition: {lines:?}");
    };
    assert_eq!(value(line, "alias"), Some(json!(ALIAS)));
    assert_eq!(value(line, "watch_kind"), Some(json!("recognize")));
    assert!(
        !lines
            .iter()
            .any(|line| line.is(HostCode::EmulatorAutostartSkipped)),
        "no skipped line on the recognition's path: {lines:?}"
    );
    assert_eq!(state.emulator.bound_port(), Some(FAKE_EMULATOR_PORT));
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

/// X's idle Stop on `clock`, its wait for the old emulator `EXIT_WAIT_MS`, the step armed at that
/// bound: started, then the Stop's wait expired with the emulator running and its process table
/// `processes`.
fn stepped_stop(clock: &Arc<StepClock>, processes: &Arc<FakeInstanceProcesses>) -> Started {
    let started = start_hang(
        Some(Arc::clone(processes)),
        json!({"restart_exit_wait_ms": EXIT_WAIT_MS}),
        clock.clone(),
    );
    stop_wait_expired(&started.x_state);
    started
}

/// The step's hook, held at the bound of the wait for the old emulator until the test lets it go:
/// the first receiver says it got there, the sender lets it go.
fn hold_at_the_bound(clock: &StepClock) -> (mpsc::Receiver<()>, mpsc::Sender<()>) {
    let (at_tx, at_rx) = mpsc::channel::<()>();
    let (go_tx, go_rx) = mpsc::channel::<()>();
    clock.arm(
        EXIT_WAIT_MS,
        0,
        Some(Box::new(move || {
            let _ = at_tx.send(());
            let _ = go_rx.recv_timeout(GATE_WAIT);
        })),
    );
    (at_rx, go_tx)
}

/// X's idle check now, which asks for X's Stop.
fn stop_now(started: &Started) {
    started
        .host
        .check_idle_instances_for_test(&x_plan_at(NOW_UNIX_MS))
        .expect("the idle check");
}

// 10 (H5): X's idle Stop waits for its old emulator 5 s, and the last status read at that bound
// takes 9.9 s (a slow `info` on a loaded host): the key was renewed to cover the bound and that
// read, and again before the end, so no lapsed key stops it. 4100 is ended, the status reads
// stopped, the Stop is done: no failure, no refusal, the action done, the endpoint pending.
#[test]
fn emu_hang_10_a_last_status_read_near_its_bound_still_ends_the_process_and_the_stop_is_done() {
    // A changed name in the terminal status read, followed by an unanswered confirmation,
    // cannot be discarded as a missed sample. No forced end or subsequent launch.
    {
        let clock = Arc::new(StepClock::new());
        let processes = instance_zero(true);
        let started = stepped_stop(&clock, &processes);
        let state = Arc::clone(&started.x_state);
        let before = head(&started.host);
        clock.arm(
            EXIT_WAIT_MS,
            19_900,
            Some(Box::new(move || {
                let mut other = super::emulator_controller::running_state(
                    super::emulator_controller::FAKE_EMULATOR_PORT,
                );
                other.instance_name = Some("neutral-other".to_owned());
                state.emulator.script_read(other);
            })),
        );
        stop_now(&started);
        assert_eq!(
            started.host.await_idle_action_ends_for_test(1, GATE_WAIT),
            Some(1)
        );
        assert!(clock.stepped());
        assert!(processes.ended().is_empty());
        assert!(
            failed_codes(&started.host, started.x, before)
                .iter()
                .any(|code| code == HostCode::EmulatorStateReadFailed.as_str())
        );
        assert!(
            started
                .host
                .fatal_error()
                .expect("runtime health")
                .is_none()
        );
        started.host.close().expect("close the host");
    }
    let clock = Arc::new(StepClock::new());
    let processes = instance_zero(true);
    let started = stepped_stop(&clock, &processes);
    let before = head(&started.host);
    clock.arm(EXIT_WAIT_MS, SLOW_LAST_READ_MS, None);

    stop_now(&started);
    assert_eq!(
        started.host.await_idle_action_ends_for_test(1, GATE_WAIT),
        Some(1),
        "X's idle action ended"
    );

    assert!(clock.stepped(), "the last read at the bound took 9.9 s");
    assert_eq!(processes.ended(), vec![4_100]);
    assert!(
        failed_codes(&started.host, started.x, before)
            .iter()
            .all(|code| code != HostCode::EmulatorControlWaitTimeout.as_str()),
        "the Stop did not fail"
    );
    assert_eq!(
        under_x(&started.host, started.x, before, EventType::CommandRejected),
        0,
        "no refusal"
    );
    assert_eq!(
        idle_records(&started.host, started.x, before),
        action_done()
    );
    assert_eq!(started.x_state.emulator.bound_port(), None);
    assert!(
        started
            .host
            .fatal_error()
            .expect("runtime health")
            .is_none()
    );
    started.host.close().expect("close the host");
}

// 11 (H6): X's idle Stop waits for its old emulator; at the bound, before the end, a scheduling
// pause (the global one) has come to hold X. Nothing is ended: the Stop fails
// emulator_control_wait_timeout with instance_process_problem instance_held, no
// emulator_instance_process_ended, the action not done.
#[test]
fn emu_hang_11_a_pause_since_the_stop_ends_nothing_and_the_stop_fails_held() {
    let clock = Arc::new(StepClock::new());
    let processes = instance_zero(true);
    let started = stepped_stop(&clock, &processes);
    let before = head(&started.host);
    let (at, go) = hold_at_the_bound(&clock);

    stop_now(&started);
    at.recv_timeout(GATE_WAIT)
        .expect("X's Stop waits for its old emulator, at its bound");
    let paused = pause(&started.host, SchedulingPauseScope::Global, 9_111);
    assert_eq!(paused.state(), RuntimeReceiptState::Completed, "{paused:?}");
    go.send(()).expect("the wait goes on");
    assert_eq!(
        started.host.await_idle_action_ends_for_test(1, GATE_WAIT),
        Some(1),
        "X's idle action ended"
    );

    assert!(processes.ended().is_empty(), "nothing ended");
    assert!(records(&started.host, HostCode::EmulatorInstanceProcessEnded).is_empty());
    let failures = records(&started.host, HostCode::EmulatorControlWaitTimeout);
    let [(_, failure)] = &failures[..] else {
        panic!("one failed Stop: {failures:?}");
    };
    assert_eq!(
        value(failure, "instance_process_problem"),
        Some(json!(InstanceProcessProblem::InstanceHeld.as_str()))
    );
    assert_eq!(value(failure, "ended_process_count"), None);
    assert!(
        idle_records(&started.host, started.x, before).is_empty(),
        "not done"
    );
    assert!(
        started
            .host
            .fatal_error()
            .expect("runtime health")
            .is_none()
    );
    started.host.close().expect("close the host");
}

// 12 (H6): the same Stop and the same moment at the bound with no pause and no request: 4100 is
// ended, the status reads stopped and the Stop is done, as before.
#[test]
fn emu_hang_12_with_no_pause_the_same_stop_still_ends_the_process() {
    let clock = Arc::new(StepClock::new());
    let processes = instance_zero(true);
    let started = stepped_stop(&clock, &processes);
    let before = head(&started.host);
    let (at, go) = hold_at_the_bound(&clock);

    stop_now(&started);
    at.recv_timeout(GATE_WAIT)
        .expect("X's Stop waits for its old emulator, at its bound");
    go.send(()).expect("the wait goes on");
    assert_eq!(
        started.host.await_idle_action_ends_for_test(1, GATE_WAIT),
        Some(1),
        "X's idle action ended"
    );

    assert_eq!(processes.ended(), vec![4_100]);
    assert!(records(&started.host, HostCode::EmulatorControlWaitTimeout).is_empty());
    assert_eq!(
        idle_records(&started.host, started.x, before),
        action_done()
    );
    assert!(
        started
            .host
            .fatal_error()
            .expect("runtime health")
            .is_none()
    );
    started.host.close().expect("close the host");
}

// 13 (H7): a person started C 10 s ago (the spacing, 30 s, has 20 s left; C counts one share of
// 6 GiB). The commit is 18 GiB: below the reserve and C's share, 22 GiB, and above it with B's own
// Stop's share. B's drill: its rung is skipped before its Stop as behind another start
// (recovery_emulator_start_behind_another, retry_after_ms 20 000), not as short, and no short
// episode is opened; nothing is stopped and no credit told.
#[test]
fn emu_hang_13_a_rung_the_credit_lets_through_but_the_spacing_holds_is_behind_another() {
    let root = TempDir::new().expect("tempdir");
    let (b, c) = (instance_id(), instance_id());
    let (b_state, c_state) = (x_state(), x_state());
    let clock = Arc::new(ManualRuntimeClock::new(NOW, 0));
    let commit = commit_at(18 * GIB);
    let host = mem3_host(
        &root,
        &clock,
        &commit,
        &[(B, b, &b_state, None), (C, c, &c_state, None)],
        json!({"start_ramp_reserve_bytes": CREDIT}),
        |config| config,
    );
    clock.advance(LATER_MS);
    stop(&host, C, 9_131);
    let started_by_hand = control(&host, C, EmulatorInstanceAction::Start, 9_132);
    assert_eq!(
        started_by_hand.state(),
        RuntimeReceiptState::Completed,
        "{started_by_hand:?}"
    );
    clock.advance(10_000);

    let events = drill(&host, B, 9_133);

    assert_eq!(stops(&b_state), 0, "nothing stopped");
    let held = held_before_the_stop(&events);
    assert!(
        held.is(HostCode::RecoveryEmulatorStartBehindAnother),
        "{held:?}"
    );
    assert_eq!(
        value(&held, "retry_after_ms"),
        Some(json!(SPACING_MS - 10_000))
    );
    assert_eq!(gate_count(&host), 0, "no short episode");
    assert!(gate_records(&host, HostCode::RecoveryEmulatorStartStopCredited).is_empty());
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

/// H8: the value of `recovery_emulator_start_stop_credited` that names the start it went ahead of.
const OVERTAKEN: &str = "commit_stop_credit_overtaken_alias";

/// H8: the `emulator_control` section of the ladder hosts, the share 6 GiB.
fn credit_section() -> Value {
    json!({"start_ramp_reserve_bytes": CREDIT})
}

/// H8: B (no idle action, so no wake can bring it back; its emulator running) and C on
/// `gate_503_mem3`'s host, `section` added to `emulator_control` and the commit `available`. A
/// person stopped C's emulator; C's configured start, enqueued, holds the turn and was held short
/// at its first read, its `emulator_autostart_commit_short` told.
struct ShortHolder {
    host: RuntimeHost,
    clock: Arc<ManualRuntimeClock>,
    commit: Commit,
    b: InstanceId,
    b_state: Arc<FakeState>,
    c_state: Arc<FakeState>,
    _root: TempDir,
}

fn short_holder(available: u64, section: Value, connection: u64) -> ShortHolder {
    short_holder_providing(available, section, connection, |provider| provider)
}

/// [`short_holder`]'s host, its fake provider adjusted by `provide`.
fn short_holder_providing(
    available: u64,
    section: Value,
    connection: u64,
    provide: impl FnOnce(FakeProvider) -> FakeProvider,
) -> ShortHolder {
    let root = TempDir::new().expect("tempdir");
    let (b, c) = (instance_id(), instance_id());
    let (b_state, c_state) = (x_state(), x_state());
    let clock = Arc::new(ManualRuntimeClock::new(NOW, 0));
    let commit = commit_at(available);
    let host = mem3_host_providing(
        &root,
        &clock,
        &commit,
        &[(B, b, &b_state, None), (C, c, &c_state, None)],
        section,
        |config| config,
        provide,
    );
    clock.advance(LATER_MS);
    stop(&host, C, connection);
    assert_eq!(host.enqueue_emulator_autostart().expect("enqueue"), 1);
    wait_until("C's short episode", || {
        !gate_records(&host, HostCode::EmulatorAutostartCommitShort).is_empty()
    });
    ShortHolder {
        host,
        clock,
        commit,
        b,
        b_state,
        c_state,
        _root: root,
    }
}

/// H8: the next automatic start's claim, past the gate and its last checks with the turn in hand,
/// waits just before its Start until the test lets it go: the first receiver says it got there,
/// the sender lets it go.
fn hold_before_the_start(host: &RuntimeHost) -> (mpsc::Receiver<()>, mpsc::Sender<()>) {
    let (at_tx, at_rx) = mpsc::channel::<()>();
    let (go_tx, go_rx) = mpsc::channel::<()>();
    host.run_after_autostart_last_read_for_test(Box::new(move || {
        let _ = at_tx.send(());
        let _ = go_rx.recv_timeout(GATE_WAIT);
    }))
    .expect("the claim's hook");
    (at_rx, go_tx)
}

// 14 (H8): C's automatic start holds the turn, held short at 12 GiB against the 16 GiB reserve; B's
// emulator runs and its share is 6 GiB. B's drill: its rung, counting its own Stop, is not behind
// C: it passes by that share (one recovery_emulator_start_stop_credited) and stops and starts B's
// emulator. C, still short, has not started, and the one short episode is C's.
#[test]
fn emu_hang_14_a_rung_counting_its_own_stop_goes_ahead_of_a_start_held_short_and_restarts() {
    let held = short_holder(SHORT_BY_A_SHARE, credit_section(), 9_141);

    let events = drill(&held.host, B, 9_142);

    assert!(restarted(&events), "B's rung went ahead of C and restarted");
    assert_eq!(
        (stops(&held.b_state), emulator_starts(&held.b_state)),
        (1, 1),
        "B's Stop and Start"
    );
    assert_eq!(
        gate_records(&held.host, HostCode::RecoveryEmulatorStartStopCredited).len(),
        1,
        "passed by its own Stop"
    );
    assert_eq!(emulator_starts(&held.c_state), 0, "C, still short, waits");
    assert_eq!(
        gate_records(&held.host, HostCode::EmulatorAutostartCommitShort).len(),
        1,
        "C's short episode alone"
    );
    assert!(held.host.fatal_error().expect("runtime health").is_none());
    held.host.close().expect("close host");
}

// 15 (H8): as in 14, B's rung went ahead of C, stopped B's emulator and is held just before its
// Start (at 1 s). The commit is then 32 GiB and C's next read (at 6 s) finds it enough: the mark of
// B's Start under way holds C, telling nothing. B's Start returns at 6 s; C is held by the spacing
// at 29 999 ms after it (the commit enough with B's share too) and starts at 30 000 ms.
#[test]
fn emu_hang_15_the_start_gone_ahead_of_waits_for_the_rungs_start_and_then_the_spacing() {
    let held = short_holder(SHORT_BY_A_SHARE, credit_section(), 9_151);
    let (at, go) = hold_rung_before(&held.host, EmulatorInstanceAction::Start);
    let ladder = drill_sent(&held.host, B, 9_152);
    at.recv_timeout(GATE_WAIT)
        .expect("B's rung went ahead of C, stopped and is about to start");
    assert_eq!(
        (stops(&held.b_state), emulator_starts(&held.b_state)),
        (1, 0)
    );

    held.commit.available.store(32 * GIB, Ordering::Release);
    let before = reads(&held.commit);
    held.clock.advance(GATE_READ_MS);
    wait_until("C's read at 6 s", || reads(&held.commit) > before);
    assert_eq!(
        emulator_starts(&held.c_state),
        0,
        "C held while B's Start has not returned"
    );
    assert!(
        gate_records(&held.host, HostCode::EmulatorAutostartCommitReady).is_empty(),
        "held as the spacing holds: nothing told"
    );

    go.send(()).expect("B's rung goes on");
    let events = drill_ended(&held.host, B, ladder);
    assert!(restarted(&events), "B's rung restarted");
    let b_started = LATER_MS + GATE_READ_MS;
    assert_eq!(
        stamp(&held.host),
        Some(b_started),
        "B's Start returned at 6 s"
    );
    assert_eq!(emulator_starts(&held.c_state), 0, "C held by the spacing");
    let before = reads(&held.commit);
    held.clock.advance(SPACING_MS - 1);
    wait_until("C's read at 29 999 ms after B's Start", || {
        reads(&held.commit) > before
    });
    assert_eq!(emulator_starts(&held.c_state), 0, "held at 29 999 ms");
    held.clock.advance(1);
    await_started(&held.host, C);
    assert_eq!(emulator_starts(&held.c_state), 1, "C's Start");
    assert_eq!(
        stamp(&held.host),
        Some(b_started + SPACING_MS),
        "30 s after B's Start returned"
    );
    assert!(held.host.fatal_error().expect("runtime health").is_none());
    held.host.close().expect("close host");
}

// 16 (H8): B's rung passed by its own Stop's share ahead of C, held short at 12 GiB: its
// recovery_emulator_start_stop_credited, under B, names C (commit_stop_credit_overtaken_alias)
// beside the read, the reserve and the credit. With no start holding the turn the same pass names
// none. With C held short at its read of 12 GiB and the commit 20 GiB at B's own read, enough by
// itself, B's rung passes ahead of C and restarts with no such record.
#[test]
fn emu_hang_16_a_pass_only_by_the_credit_names_the_start_it_went_ahead_of_and_only_then() {
    let held = short_holder(SHORT_BY_A_SHARE, credit_section(), 9_161);
    drill(&held.host, B, 9_162);
    let credited = gate_records(&held.host, HostCode::RecoveryEmulatorStartStopCredited);
    let [record] = &credited[..] else {
        panic!("one recovery_emulator_start_stop_credited");
    };
    assert_eq!(record.instance, Some(held.b));
    for (key, expected) in [
        ("alias", json!(B)),
        ("commit_available_bytes", json!(SHORT_BY_A_SHARE)),
        ("commit_reserve_bytes", json!(RESERVE)),
        ("commit_stop_credit_bytes", json!(CREDIT)),
        (OVERTAKEN, json!(C)),
    ] {
        assert_eq!(value(&record.outcome, key), Some(expected), "{key}");
    }
    held.host.close().expect("close host");

    // No start holds the turn.
    let root = TempDir::new().expect("tempdir");
    let (b_state, c_state) = (x_state(), x_state());
    let clock = Arc::new(ManualRuntimeClock::new(NOW, 0));
    let commit = commit_at(SHORT_BY_A_SHARE);
    let host = mem3_host(
        &root,
        &clock,
        &commit,
        &[
            (B, instance_id(), &b_state, None),
            (C, instance_id(), &c_state, None),
        ],
        credit_section(),
        |config| config,
    );
    clock.advance(LATER_MS);
    drill(&host, B, 9_163);
    let credited = gate_records(&host, HostCode::RecoveryEmulatorStartStopCredited);
    let [record] = &credited[..] else {
        panic!("one recovery_emulator_start_stop_credited with no holder");
    };
    assert_eq!(value(&record.outcome, OVERTAKEN), None, "no start to name");
    host.close().expect("close host");

    // The read enough by itself.
    let held = short_holder(SHORT_BY_A_SHARE, credit_section(), 9_164);
    held.commit.available.store(20 * GIB, Ordering::Release);
    let events = drill(&held.host, B, 9_165);
    assert!(restarted(&events), "B's rung went ahead of C by its read");
    assert_eq!(
        (stops(&held.b_state), emulator_starts(&held.b_state)),
        (1, 1)
    );
    assert!(
        gate_records(&held.host, HostCode::RecoveryEmulatorStartStopCredited).is_empty(),
        "no record of a credit"
    );
    assert!(held.host.fatal_error().expect("runtime health").is_none());
    held.host.close().expect("close host");
}

// 17 (H8): C, held short at 12 GiB, reads 32 GiB at 6 s and passes the gate: with the turn in hand
// it is held just before its Start. The commit is then 12 GiB again; B's drill: its rung, counting
// its own Stop, is behind C, about to start (recovery_emulator_start_behind_another, no
// retry_after_ms), reading nothing, stopping nothing and telling no credit. C then starts.
#[test]
fn emu_hang_17_a_start_that_passed_and_is_about_to_start_is_not_gone_ahead_of() {
    let held = short_holder(SHORT_BY_A_SHARE, credit_section(), 9_171);
    let (passed, go) = hold_before_the_start(&held.host);
    held.commit.available.store(32 * GIB, Ordering::Release);
    held.clock.advance(GATE_READ_MS);
    passed
        .recv_timeout(GATE_WAIT)
        .expect("C passed the gate and is about to start");
    held.commit
        .available
        .store(SHORT_BY_A_SHARE, Ordering::Release);

    let before = reads(&held.commit);
    let events = drill(&held.host, B, 9_172);

    assert_eq!(reads(&held.commit), before, "the rung read nothing");
    assert_eq!(stops(&held.b_state), 0, "nothing stopped");
    assert_behind_a_start_under_way(&held_before_the_stop(&events));
    assert!(gate_records(&held.host, HostCode::RecoveryEmulatorStartStopCredited).is_empty());
    go.send(()).expect("C goes on");
    await_started(&held.host, C);
    assert_eq!(emulator_starts(&held.c_state), 1, "C's Start");
    assert!(held.host.fatal_error().expect("runtime health").is_none());
    held.host.close().expect("close host");
}

/// H8, 18: the one running emulator on `background` while the host program, beside which a new one
/// would land, is on `Default`: misplaced (the read `gate_511_hostdesk2`'s person's restart meets).
fn misplaced() -> EmulatorHostPlacement {
    EmulatorHostPlacement {
        host: EmulatorHostPlace::OnDesktop {
            desktop: "Default".to_owned(),
        },
        emulators: vec![EmulatorHostSide {
            desktop: "background".to_owned(),
            instance_indices: vec![2],
            unnumbered: 0,
        }],
        service_duplicated: false,
        runtime_desktop: Some("Default".to_owned()),
    }
}

// 18 (H8): the provider reads every emulator beside the host program. C, held short at 12 GiB,
// reads at 6 s the emulators split and is held there (emulator_autostart_host_split), before the
// gate; at 11 s it reads them misplaced and tells that change (emulator_autostart_host_misplaced).
// That record comes on a later tick of C's than the one the split first held, after that tick's
// end and after the 11 s read itself, so nothing of C's is under way when the test goes on. The
// danger is then gone for any new read, C keeping its own until 5 s have passed; B's drill: its
// rung, counting its own Stop, is behind C (recovery_emulator_start_behind_another, no
// retry_after_ms), reading nothing, stopping nothing and telling no credit.
#[test]
fn emu_hang_18_a_start_held_by_where_the_host_program_runs_is_not_gone_ahead_of() {
    let placements = script(vec![together()]);
    let placement_reads = Arc::new(AtomicUsize::new(0));
    let held = short_holder_providing(SHORT_BY_A_SHARE, credit_section(), 9_181, |provider| {
        provider.with_emulator_host_script(Arc::clone(&placements), Arc::clone(&placement_reads))
    });
    answer(&placements, vec![split()]);
    held.clock.advance(GATE_READ_MS);
    wait_until("C held by the split", || {
        !gate_records(&held.host, HostCode::EmulatorAutostartHostSplit).is_empty()
    });
    // The split's record is written before the tick that read it has ended; the change's record,
    // on C's next tick, only once that tick's read is done.
    answer(&placements, vec![misplaced()]);
    held.clock.advance(GATE_READ_MS);
    wait_until("C told the danger changed at 11 s", || {
        !gate_records(&held.host, HostCode::EmulatorAutostartHostMisplaced).is_empty()
    });
    answer(&placements, vec![together()]);

    let before = reads(&held.commit);
    let events = drill(&held.host, B, 9_182);

    assert_eq!(reads(&held.commit), before, "the rung read nothing");
    assert_eq!(stops(&held.b_state), 0, "nothing stopped");
    assert_behind_a_start_under_way(&held_before_the_stop(&events));
    assert!(gate_records(&held.host, HostCode::RecoveryEmulatorStartStopCredited).is_empty());
    assert_eq!(emulator_starts(&held.c_state), 0, "C held");
    assert!(held.host.fatal_error().expect("runtime health").is_none());
    held.host.close().expect("close host");
}

// 19 (H8): C's automatic start holds the turn, held short at 12 GiB, and B's rung counts nothing
// for its own Stop: B's emulator stopped by a person, its reading unknown after a person's Stop
// that failed, or start_ramp_reserve_bytes 0. Each: B's rung is behind C
// (recovery_emulator_start_behind_another, no retry_after_ms), reading nothing, stopping nothing
// and telling no credit.
#[test]
fn emu_hang_19_a_rung_whose_own_stop_counts_nothing_stays_behind_a_start_held_short() {
    let run = |what: &str, section: Value, before_the_drill: &dyn Fn(&RuntimeHost, &FakeState)| {
        let held = short_holder(SHORT_BY_A_SHARE, section, 9_191);
        before_the_drill(&held.host, held.b_state.as_ref());
        let (stops_before, reads_before) = (stops(&held.b_state), reads(&held.commit));

        let events = drill(&held.host, B, 9_192);

        assert_eq!(
            reads(&held.commit),
            reads_before,
            "{what}: the rung read nothing"
        );
        assert_eq!(
            stops(&held.b_state),
            stops_before,
            "{what}: nothing stopped"
        );
        assert!(
            gate_records(&held.host, HostCode::RecoveryEmulatorStartStopCredited).is_empty(),
            "{what}: no credit"
        );
        assert_behind_a_start_under_way(&held_before_the_stop(&events));
        assert!(held.host.fatal_error().expect("runtime health").is_none());
        held.host.close().expect("close host");
    };

    run("B read stopped", credit_section(), &|host, _| {
        stop(host, B, 9_193);
        assert!(matches!(
            instance_status(host, B).emulator_state(),
            EmulatorRunningState::Off { .. }
        ));
    });
    run("B read unknown", credit_section(), &|host, b_state| {
        b_state.emulator.script_control(
            STOP,
            ScriptedControl::Failed {
                stage: DeviceStage::MumuManagerControlExit.location(),
                exit_code: Some(1),
                last_state: None,
                device_process_present: Some(DeviceProcessPresence::Unknown),
            },
        );
        let failed = control(host, B, STOP, 9_194);
        assert_eq!(failed.state(), RuntimeReceiptState::Failed, "{failed:?}");
        assert_eq!(
            instance_status(host, B).emulator_state(),
            EmulatorRunningState::Unknown
        );
    });
    run("the credit 0", json!({}), &|_, _| {});
}

/// H8-6: the panic of an autostart claim with the start turn in hand (run by the hook just before
/// its Start).
fn panic_with_the_turn() {
    panic!("an autostart claim panics with the start turn in hand");
}

// 20 (H8-6): B and C, in that order, have their emulators started by the Runtime, both stopped by a
// person, the commit 32 GiB. Their configured starts are enqueued; B's claim takes the turn,
// passes the gate and, just before its Start, panics. Its worker catches the panic (panic_caught
// under B) and the turn is given back: C's claim takes it and starts C's emulator. B's is not
// started.
#[test]
fn emu_hang_20_a_claim_that_panics_holding_the_turn_gives_it_back() {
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
    stop(&host, B, 9_201);
    stop(&host, C, 9_202);
    host.run_after_autostart_last_read_for_test(Box::new(panic_with_the_turn))
        .expect("the claim's hook");

    assert_eq!(host.enqueue_emulator_autostart().expect("enqueue"), 2);
    await_started(&host, C);

    assert_eq!(emulator_starts(&c_state), 1, "C's Start");
    assert_eq!(
        emulator_starts(&b_state),
        0,
        "B's claim ended before its Start"
    );
    wait_until("B's panic recorded", || {
        failed_codes(&host, b, 0)
            .iter()
            .any(|code| code == "panic_caught")
    });
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}
