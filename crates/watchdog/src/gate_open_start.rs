// SPDX-License-Identifier: AGPL-3.0-only

// A start that outlives the tick that made it (since 0.12.193; contracts/runtime-watchdog.md, "Gap
// grace", "Budget" and "Start"). Task Scheduler ends a tick after five minutes, a start may take
// the start window, fifteen by default. On production (12-27) a start took 5 min 48 s and failed:
// its tick was ended before it could write that, and the next tick, which found the last recorded
// end of a tick more than 90 s old, opened the five-minute grace meant for a logon. Now a task tick
// stops waiting a minute before its limit and leaves the start open; the tick that sees how the
// start ended writes it; and a gap that is only an ended tick's own start opens no grace.
//
// Whole `run-once --from-task` ticks over the real A/B root of `gate_382_a4` (its owner journal's
// last record is active while nothing holds the owner lock, so a tick considers a start), on a
// scripted machine whose clock moves only when the test moves it or a readiness poll pauses. The
// owner lock is the root's own file, held by the test where a starting Runtime holds it; a Runtime
// that answers a whole tick's observation is a Runtime host in this process, whose Runtime clock
// stands at a constant (`HostClock`). No test here reads the real clock, and nothing sleeps.

use super::decide::{LiveOwner, RuntimeProcess};
use super::gate_382_a4::install_root;
use super::observe::HostProbe;
use super::start::{Attempt, StartedProcess, StartedState, Target, TickSeams};
use super::state::{self, Recorded, StartRecord, WatchdogState};
use super::{Report, run_once_with, task};
use crate::codes::ActingctlCode;
use crate::no_instance_runtime::{NoInstances, TEST_SALT};
use actingcommand_contract::outcome::{Detail, Outcome};
use actingcommand_runtime_host::{
    RuntimeClock, RuntimeClockSample, RuntimeHost, RuntimeHostConfig, RuntimeHostResult,
};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tempfile::TempDir;

// The first tick's wall clock.
const T0: u64 = 1_800_000_000_000;
const MINUTE_MS: u64 = 60_000;
const DAY_MS: u64 = 24 * 60 * MINUTE_MS;
// #411 A66: the start window by default (`watchdog.start_window_ms`).
const START_WINDOW_MS: u64 = 900_000;
const STARTED_PID: u32 = 4242;
const STARTED_EPOCH: &str = "epoch_started";
// When the Runtime of a start made at `T0` records its own start: a few seconds after the spawn.
const HOST_STARTED_AT: u64 = T0 + 5_000;
const PENDING_LINE: &str = " INFO watchdog_start_pending ";
const FAILED_LINE: &str = " ERROR watchdog_start_failed ";
const STARTED_LINE: &str = " WARN watchdog_started_runtime ";
const EXHAUSTED_LINE: &str = " ERROR watchdog_budget_exhausted ";

// --- the tests ---

// The incident: a tick is ended in the middle of its start, so the state holds what it saved before
// the spawn, an open start and no end of its own; the start then fails. The next tick, six minutes
// after that one began, starts the Runtime at once (before 0.12.193 it was `watchdog_grace`) and
// writes the failure of the ended tick's start, which nobody wrote before: its ERROR line, with the
// start it is about and the last line of that start's log, and its result in its record.
#[test]
fn open_start_after_a_tick_ended_in_the_middle_of_its_start_the_next_starts_at_once_and_writes_the_failure()
 {
    let base = TempDir::new().expect("tempdir");
    let root = install_root(base.path());
    ticked_before(&root, T0, Vec::new());
    let machine = Machine::new(T0, [Start::RunsOn, Start::Answers]);
    run_once_with(&machine, &root, true);
    machine.end_the_tick_in_the_middle_of_its_start(&root);
    assert_eq!(result(&root, 0), "watchdog_start_pending");
    machine.the_start_fails();

    machine.at(T0 + 6 * MINUTE_MS);
    let next = run_once_with(&machine, &root, true);

    assert_code(&next, "watchdog_started_runtime");
    assert_eq!(machine.spawns.get(), 2);
    let failed = lines(&root, FAILED_LINE);
    assert_eq!(failed.len(), 1, "{failed:?}");
    for part in [
        "failure_code=exited_during_startup".to_owned(),
        format!("start_at_unix_ms={T0} "),
        "ledger_failure".to_owned(),
    ] {
        assert!(failed[0].contains(&part), "{part}: {failed:?}");
    }
    assert_eq!(result(&root, 0), "exited_during_startup");
    assert_eq!(result(&root, 1), "watchdog_started_runtime");
}

// What the exemption may not take away: the machine booted after the ended tick's start, so its
// logon starter may be at work, and the next tick opens the grace and starts nothing (as before
// 0.12.193). The start the reboot cut is written as failed there too (new).
#[test]
fn open_start_a_boot_after_the_ended_ticks_start_still_opens_the_grace() {
    let base = TempDir::new().expect("tempdir");
    let root = install_root(base.path());
    ticked_before(&root, T0, Vec::new());
    let machine = Machine::new(T0, [Start::RunsOn]);
    run_once_with(&machine, &root, true);
    machine.end_the_tick_in_the_middle_of_its_start(&root);
    machine.booted_unix_ms.set(T0 + 2 * MINUTE_MS);

    machine.at(T0 + 3 * MINUTE_MS);
    let next = run_once_with(&machine, &root, true);

    assert_code(&next, "watchdog_grace");
    assert_eq!(machine.spawns.get(), 1, "nothing starts in the grace");
    assert_eq!(lines(&root, FAILED_LINE).len(), 1);
    assert_eq!(result(&root, 0), "exited_during_startup");
}

// A start that takes longer than a tick may run, and fails: its own tick stops waiting inside its
// time limit, `watchdog_start_pending`, and ends by itself, its end saved (before 0.12.193 it waited
// for the whole window and was ended). The tick a minute later finds the owner lock held without an
// answer: still starting, nothing is written about the start and nothing else starts. The next one
// finds the lock free and no process: it writes the failure and starts the Runtime at once.
#[test]
fn open_start_a_start_longer_than_a_tick_may_run_that_fails_is_recorded_and_made_again_at_once() {
    let base = TempDir::new().expect("tempdir");
    let root = install_root(base.path());
    ticked_before(&root, T0, Vec::new());
    let machine = Machine::new(T0, [Start::RunsOn, Start::Answers]);

    let first = run_once_with(&machine, &root, true);
    assert_code(&first, "watchdog_start_pending");
    assert_eq!(first.exit_code(), 0);
    assert!(
        machine.elapsed.get() < Duration::from_millis(task::TIME_LIMIT_MS),
        "the tick ends by itself before Task Scheduler ends it: {:?}",
        machine.elapsed.get()
    );
    assert_eq!(result(&root, 0), "watchdog_start_pending");
    assert_eq!(
        saved_state(&root)["last_task_tick_end_unix_ms"],
        json!(machine.now_unix_ms())
    );
    assert_eq!(lines(&root, PENDING_LINE).len(), 1);

    machine.at(T0 + 5 * MINUTE_MS);
    let owner = hold_owner_lock(&root);
    let starting = run_once_with(&machine, &root, true);
    drop(owner);
    assert_code(&starting, "watchdog_owner_lock_held");
    assert_eq!(result(&root, 0), "watchdog_start_pending");
    assert_eq!(lines(&root, FAILED_LINE), Vec::<String>::new());

    machine.the_start_fails();
    machine.at(T0 + 6 * MINUTE_MS);
    let after = run_once_with(&machine, &root, true);

    assert_code(&after, "watchdog_started_runtime");
    assert_eq!(machine.spawns.get(), 2);
    let failed = lines(&root, FAILED_LINE);
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert!(
        failed[0].contains(&format!("start_at_unix_ms={T0} ")),
        "{failed:?}"
    );
    assert_eq!(result(&root, 0), "exited_during_startup");
    assert_eq!(result(&root, 1), "watchdog_started_runtime");
}

// The same start, and it comes up: the tick that finds its owner answering is `watchdog_alive`, and
// writes the start's success, its line and its result with the owner in its record (before 0.12.193
// the ended tick wrote neither, and the later ones only the epoch).
#[test]
fn open_start_a_start_longer_than_a_tick_may_run_is_recorded_by_the_tick_that_sees_it_answer() {
    let base = TempDir::new().expect("tempdir");
    let root = install_root(base.path());
    ticked_before(&root, T0, Vec::new());
    let machine = Machine::new(T0, [Start::RunsOn]);
    assert_code(
        &run_once_with(&machine, &root, true),
        "watchdog_start_pending",
    );
    let state_root = root.join("state");
    fs::remove_file(state_root.join("owner.lock")).expect("clear the fixture's owner journal");
    let host = RuntimeHost::start(
        RuntimeHostConfig::new(state_root, TEST_SALT).with_runtime_clock(Arc::new(HostClock)),
        Arc::new(NoInstances),
    )
    .expect("the started Runtime comes up on the root's state root");

    machine.at(T0 + 6 * MINUTE_MS);
    let seen = run_once_with(&machine, &root, true);
    host.close().expect("the Runtime closes");

    assert_code(&seen, "watchdog_alive");
    let state = saved_state(&root);
    assert_eq!(result(&root, 0), "watchdog_started_runtime");
    assert_eq!(
        Some(&state["starts"][0]["owner_epoch"]),
        seen.outcome.value("owner_epoch"),
        "{state}"
    );
    let started = lines(&root, STARTED_LINE);
    assert_eq!(started.len(), 1, "{started:?}");
    assert!(
        started[0].contains(&format!("start_at_unix_ms={T0} ")),
        "{started:?}"
    );
    assert_eq!(lines(&root, FAILED_LINE), Vec::<String>::new());
    assert_eq!(machine.spawns.get(), 1);
}

// A start that never answers keeps its whole window although its tick stops waiting: a minute
// before the window ends its process, still there, leaves it open; when the window has passed the
// tick writes `start_timeout`, once, and starts nothing beside the process.
#[test]
fn open_start_a_start_that_never_answers_is_a_timeout_only_after_its_whole_window() {
    let base = TempDir::new().expect("tempdir");
    let root = install_root(base.path());
    ticked_before(&root, T0, Vec::new());
    let machine = Machine::new(T0, [Start::RunsOn]);
    run_once_with(&machine, &root, true);
    machine.process_runs.set(true);

    machine.at(T0 + START_WINDOW_MS - MINUTE_MS);
    let inside = run_once_with(&machine, &root, true);
    assert_code(&inside, "watchdog_runtime_process_present");
    assert_eq!(result(&root, 0), "watchdog_start_pending");

    for minutes in 0..2 {
        machine.at(T0 + START_WINDOW_MS + minutes * MINUTE_MS);
        let past = run_once_with(&machine, &root, true);
        assert_code(&past, "watchdog_runtime_process_present");
        assert_eq!(result(&root, 0), "start_timeout");
        let failed = lines(&root, FAILED_LINE);
        assert_eq!(failed.len(), 1, "{failed:?}");
        assert!(
            failed[0].contains("failure_code=start_timeout"),
            "{failed:?}"
        );
    }
    assert_eq!(machine.spawns.get(), 1);
}

// The budget stays three starts in thirty minutes and stays run out for good (as before); its one
// line now says which starts ran it out, each with its result and the terminal outcome of its own
// log, and what ends the hold. An older start the state still keeps is not counted among them
// (before 0.12.193 `starts` counted it: four).
#[test]
fn open_start_a_run_out_budget_names_the_starts_that_ran_it_out_and_what_ends_it() {
    let base = TempDir::new().expect("tempdir");
    let root = install_root(base.path());
    ticked_before(
        &root,
        T0,
        vec![StartRecord {
            at_unix_ms: T0 - 40 * MINUTE_MS,
            start_result: Recorded::of(&Outcome::new(ActingctlCode::WatchdogStartedRuntime)),
            ..StartRecord::default()
        }],
    );
    let machine = Machine::new(T0, [Start::Exits, Start::Exits, Start::Exits]);
    for minute in 0..3 {
        machine.at(T0 + minute * MINUTE_MS);
        assert_code(
            &run_once_with(&machine, &root, true),
            "watchdog_start_failed",
        );
    }

    for minute in [3, 4, 45] {
        machine.at(T0 + minute * MINUTE_MS);
        assert_code(
            &run_once_with(&machine, &root, true),
            "watchdog_budget_exhausted",
        );
    }

    assert_eq!(machine.spawns.get(), 3, "nothing starts any more");
    let exhausted = lines(&root, EXHAUSTED_LINE);
    assert_eq!(exhausted.len(), 1, "{exhausted:?}");
    assert!(exhausted[0].contains(" starts=3 "), "{exhausted:?}");
    assert_eq!(
        exhausted[0]
            .matches("Z exited_during_startup (ledger_failure)")
            .count(),
        3,
        "{exhausted:?}"
    );
    assert!(exhausted[0].contains(" next=\""), "{exhausted:?}");
}

// --- helpers ---

// The state before the first tick, which begins at `first_tick`: the task tick before it ended a
// minute earlier, as every minute, and the starts the state still keeps.
fn ticked_before(root: &Path, first_tick: u64, starts: Vec<StartRecord>) {
    let directory = root.join("watchdog");
    fs::create_dir_all(&directory).expect("create the watchdog directory");
    let mut state = WatchdogState::fresh("fixture");
    state.last_task_tick_end_unix_ms = Some(first_tick - MINUTE_MS);
    state.starts = starts;
    state::save(&directory, &state).expect("save the state before the first tick");
}

fn saved_state(root: &Path) -> Value {
    let bytes = fs::read(root.join("watchdog").join("state.json")).expect("the saved state");
    serde_json::from_slice(&bytes).expect("the state is JSON")
}

// The result the state keeps for its start `index`, oldest first.
fn result(root: &Path, index: usize) -> String {
    let state = saved_state(root);
    state["starts"][index]["start_result"]["code"]
        .as_str()
        .unwrap_or_else(|| panic!("start {index} has a result: {state}"))
        .to_owned()
}

// The lines of `watchdog.log` that hold `marker`.
fn lines(root: &Path, marker: &str) -> Vec<String> {
    fs::read_to_string(root.join("watchdog").join("watchdog.log"))
        .unwrap_or_default()
        .lines()
        .filter(|line| line.contains(marker))
        .map(str::to_owned)
        .collect()
}

fn assert_code(report: &Report, code: &str) {
    assert_eq!(
        report.outcome.code().as_str(),
        code,
        "{}",
        report
            .line(Detail::Full)
            .map_or_else(|error| error.to_string(), |line| line.to_string())
    );
}

// The owner lock as a starting Runtime holds it: no runtime-info answers beside it.
fn hold_owner_lock(root: &Path) -> File {
    let owner = File::options()
        .read(true)
        .write(true)
        .open(root.join("state").join("owner.lock"))
        .expect("open the owner journal");
    owner.lock().expect("hold the owner lock");
    owner
}

// The last daemon lines of a start that the Runtime refused with an error.
fn refused_start_log() -> String {
    let envelope = json!({
        "schema_version": "actingcommand.outcome.v1",
        "code": "ledger_failure",
        "category": "error",
        "values": { "operation": "reconcile_policy_outcomes" },
    });
    format!("ERROR actingd: ledger_failure\nOUTCOME actingd: {envelope}\n")
}

// The Runtime clock of the host in this process: it stands at the time that host records as its own
// start, in its owner record and its runtime-info, which the watchdog compares with its start's.
struct HostClock;

impl RuntimeClock for HostClock {
    fn sample(&self) -> RuntimeHostResult<RuntimeClockSample> {
        Ok(RuntimeClockSample {
            unix_ms: HOST_STARTED_AT,
            monotonic_ms: 0,
        })
    }
}

// --- the scripted machine ---

// How a started process behaves while its tick waits for it.
#[derive(Debug, Clone, Copy)]
enum Start {
    // Its owner answers at the first health poll.
    Answers,
    // It is refused with an error and exits at its first state check.
    Exits,
    // It runs on and does not answer.
    RunsOn,
}

struct Machine {
    wall_unix_ms: Cell<u64>,
    elapsed: Cell<Duration>,
    booted_unix_ms: Cell<u64>,
    // Whether the process probe finds a Runtime process under the root.
    process_runs: Cell<bool>,
    starts: RefCell<VecDeque<Start>>,
    spawns: Cell<u32>,
    answering: Cell<bool>,
    // The log given to the last start.
    start_log: RefCell<PathBuf>,
    // `state.json` and `watchdog.log` as they were when the last start was spawned.
    state_at_spawn: RefCell<Vec<u8>>,
    lines_at_spawn: RefCell<Vec<u8>>,
}

impl Machine {
    fn new(now_unix_ms: u64, starts: impl IntoIterator<Item = Start>) -> Self {
        Self {
            wall_unix_ms: Cell::new(now_unix_ms),
            elapsed: Cell::new(Duration::ZERO),
            booted_unix_ms: Cell::new(now_unix_ms - DAY_MS),
            process_runs: Cell::new(false),
            starts: RefCell::new(starts.into_iter().collect()),
            spawns: Cell::new(0),
            answering: Cell::new(false),
            start_log: RefCell::new(PathBuf::new()),
            state_at_spawn: RefCell::new(Vec::new()),
            lines_at_spawn: RefCell::new(Vec::new()),
        }
    }

    // The next tick begins at `unix_ms`.
    fn at(&self, unix_ms: u64) {
        self.wall_unix_ms.set(unix_ms);
        self.answering.set(false);
    }

    // Task Scheduler ended the last tick while it waited for its start: its files hold what they
    // held at the spawn, whatever this process wrote after it.
    fn end_the_tick_in_the_middle_of_its_start(&self, root: &Path) {
        let directory = root.join("watchdog");
        fs::write(
            directory.join("state.json"),
            self.state_at_spawn.borrow().as_slice(),
        )
        .expect("put the state back");
        fs::write(
            directory.join("watchdog.log"),
            self.lines_at_spawn.borrow().as_slice(),
        )
        .expect("put the log back");
    }

    // The last start's Runtime is refused with an error, and its process is gone.
    fn the_start_fails(&self) {
        fs::write(self.start_log.borrow().as_path(), refused_start_log())
            .expect("write the start's last lines");
    }
}

impl TickSeams for Machine {
    fn now_unix_ms(&self) -> u64 {
        self.wall_unix_ms.get()
    }

    fn monotonic(&self) -> Duration {
        self.elapsed.get()
    }

    fn pause(&self, interval: Duration) {
        self.elapsed.set(self.elapsed.get() + interval);
        let interval_ms = u64::try_from(interval.as_millis()).expect("a poll interval");
        self.wall_unix_ms.set(self.wall_unix_ms.get() + interval_ms);
    }

    fn host_probe(&self, _root_plain: &Path) -> Result<HostProbe, Outcome> {
        let running = self.process_runs.get().then_some(RuntimeProcess {
            pid: STARTED_PID,
            path: None,
        });
        Ok(HostProbe {
            processes: running.into_iter().collect(),
            boot_unix_ms: Some(self.booted_unix_ms.get()),
        })
    }

    fn spawn(
        &self,
        _target: &Target<'_>,
        _entry: &Path,
        log_file: File,
        log: &Path,
        _from_task: bool,
    ) -> Result<(&'static str, Box<dyn StartedProcess>), Attempt> {
        drop(log_file);
        self.spawns.set(self.spawns.get() + 1);
        let start = self
            .starts
            .borrow_mut()
            .pop_front()
            .expect("a scripted start");
        let directory = log.parent().expect("the watchdog directory");
        *self.state_at_spawn.borrow_mut() =
            fs::read(directory.join("state.json")).expect("the state saved before the spawn");
        *self.lines_at_spawn.borrow_mut() =
            fs::read(directory.join("watchdog.log")).unwrap_or_default();
        *self.start_log.borrow_mut() = log.to_path_buf();
        if matches!(start, Start::Exits) {
            self.the_start_fails();
        }
        self.answering.set(matches!(start, Start::Answers));
        let process: Box<dyn StartedProcess> = Box::new(ScriptedProcess(start));
        Ok(("breakaway", process))
    }

    fn answering_owner(&self, _state_root: &Path) -> Option<LiveOwner> {
        self.answering.get().then(|| LiveOwner {
            pid: STARTED_PID,
            owner_epoch: STARTED_EPOCH.to_owned(),
            // The owner started after the spawn.
            started_at_unix_ms: self.wall_unix_ms.get() + 500,
        })
    }
}

struct ScriptedProcess(Start);

impl StartedProcess for ScriptedProcess {
    fn state(&mut self) -> Result<StartedState, Outcome> {
        Ok(match self.0 {
            Start::Exits => StartedState::Exited(Some(1)),
            Start::Answers | Start::RunsOn => StartedState::Running,
        })
    }
}
