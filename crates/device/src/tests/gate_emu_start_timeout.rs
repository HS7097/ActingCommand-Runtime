// SPDX-License-Identifier: AGPL-3.0-only

//! Since 0.12.205 (`contracts/emulator-control.md`, "Tool dispatch, timeouts and wait criteria"):
//! a launch that passed the vendor tool's own bound. The tool notes its launch time-out and keeps
//! it, and from then on denies that Android started, while the virtual machine goes on and comes
//! up. A Start waits on to the end of its one wait and ends when the tool's own state says that the
//! start finished; a Stop reads no launch error at all. Replayed over the injected vendor surface
//! (EXEC-I1) on the replay's own clock: the launch and a sleep advance it, nothing waits.

use crate::discovery::DeviceDiscoveryProcess;
use crate::mumu_manager::{
    DeviceProcessPresence, EmulatorControlOutcome, EmulatorControlResult, InstanceState,
    MUMU_MANAGER_STATE_WAIT_START, MUMU_MANAGER_STATE_WAIT_STOP, MumuControlOutput,
    MumuManagerRunner, MumuManagerSource, MumuManagerVersion, ResolvedMumuManager,
    control_instance_with, parse_instance, parse_instance_document,
};
use crate::{DeviceError, DeviceResult};
use actingcommand_contract::EmulatorInstanceAction;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::time::Duration;

/// The code the vendor's tool notes at its own bound of a launch.
const TOOL_TIMEOUT: i64 = -30105;
const PORT: u16 = 40001;

/// The vendor surface: `control` answers exit 0 and `{"errcode": 0}` after 1 s; an `info` read
/// answers the latest state of the timeline, whose times are seconds since `control` returned.
struct Replay {
    clock: Duration,
    returned: Duration,
    timeline: Vec<(u64, InstanceState)>,
    controls: Vec<String>,
}

impl Replay {
    fn run(
        timeline: Vec<(u64, InstanceState)>,
        action: EmulatorInstanceAction,
    ) -> (EmulatorControlResult<EmulatorControlOutcome>, Vec<String>) {
        let mut replay = Self {
            clock: Duration::ZERO,
            returned: Duration::ZERO,
            timeline,
            controls: Vec::new(),
        };
        let wait = match action {
            EmulatorInstanceAction::Stop => MUMU_MANAGER_STATE_WAIT_STOP,
            _ => MUMU_MANAGER_STATE_WAIT_START,
        };
        let ended = control_instance_with(&mut replay, 0, action, wait);
        (ended, replay.controls)
    }
}

impl MumuManagerRunner for Replay {
    fn control(&mut self, args: &[&str]) -> DeviceResult<MumuControlOutput> {
        self.controls.push(args.join(" "));
        self.clock += Duration::from_secs(1);
        self.returned = self.clock;
        Ok(MumuControlOutput {
            exit_code: Some(0),
            status: "exit code: 0".to_owned(),
            stdout: br#"{"errcode": 0, "errmsg": ""}"#.to_vec(),
            stderr: Vec::new(),
        })
    }

    fn read_state(&mut self, instance_index: u16) -> DeviceResult<InstanceState> {
        assert_eq!(instance_index, 0);
        let since = (self.clock - self.returned).as_secs();
        let (_, state) = self
            .timeline
            .iter()
            .rev()
            .find(|(from, _)| *from <= since)
            .expect("the timeline begins at 0");
        Ok(state.clone())
    }

    fn list_processes(&mut self, _bound: Duration) -> DeviceResult<Vec<DeviceDiscoveryProcess>> {
        Ok(Vec::new())
    }

    fn now(&mut self) -> Duration {
        self.clock
    }

    fn sleep(&mut self, duration: Duration) {
        self.clock += duration;
    }
}

/// A launched instance still on its way up.
fn coming_up() -> InstanceState {
    InstanceState {
        process_started: true,
        android_started: false,
        adb_port: None,
        player_state: Some("starting_rom".to_owned()),
        launch_err_code: 0,
        launch_err_msg: String::new(),
        instance_name: Some("fixture".to_owned()),
    }
}

/// The same once the tool has passed its own bound.
fn given_up() -> InstanceState {
    InstanceState {
        launch_err_code: TOOL_TIMEOUT,
        launch_err_msg: "fixture launch time-out".to_owned(),
        ..coming_up()
    }
}

/// An instance that came up after that: the tool still denies it.
fn up_but_denied() -> InstanceState {
    InstanceState {
        adb_port: Some(PORT),
        player_state: Some("start_finished".to_owned()),
        ..given_up()
    }
}

fn stage(error: &DeviceError) -> Option<&str> {
    error
        .diagnostic()
        .map(|diagnostic| diagnostic.stage().as_str())
}

// The tool gives the launch up after 30 s and the instance comes up at 50 s: the Start ends then as
// running on the reported port, with the tool's code for the caller to ask ADB for, and the launch
// was sent once. Goes red when the code ends the wait, or when the tool's `is_android_started`
// alone decides.
#[test]
fn emu_start_timeout_a_start_that_came_up_late_is_taken_as_up() {
    let (ended, controls) = Replay::run(
        vec![(0, coming_up()), (30, given_up()), (50, up_but_denied())],
        EmulatorInstanceAction::Start,
    );
    let outcome = ended.expect("the Start that came up late");
    assert!(outcome.process_started && outcome.running);
    assert_eq!(outcome.adb_port, Some(PORT));
    assert_eq!(outcome.launch_err_code, TOOL_TIMEOUT);
    assert_eq!(outcome.instance_name.as_deref(), Some("fixture"));
    assert_eq!(outcome.elapsed_ms, 51_000);
    assert_eq!(controls, ["control -v 0 launch"]);
}

// It never comes up, or never says so whole (no port, no finished start): the Start fails only at
// the end of its wait, for the launch error, with the tool's code and the time it waited. Goes red
// when the failure comes at the tool's own bound, or says only that the wait expired.
#[test]
fn emu_start_timeout_a_start_that_never_came_up_fails_at_the_end_of_its_wait() {
    let without_port = InstanceState {
        adb_port: None,
        ..up_but_denied()
    };
    let unfinished = InstanceState {
        adb_port: Some(PORT),
        ..given_up()
    };
    for last in [given_up(), without_port, unfinished] {
        let (ended, controls) = Replay::run(
            vec![(0, coming_up()), (30, last.clone())],
            EmulatorInstanceAction::Start,
        );
        let failure = ended.expect_err("the Start that never came up");
        assert_eq!(stage(&failure.error), Some("mumu_manager_launch_error"));
        assert_eq!(failure.elapsed_ms, 121_000, "{last:?}");
        assert_eq!(failure.exit_code, Some(0));
        assert!(
            failure.output_summary.contains("launch_err_code=-30105"),
            "{}",
            failure.output_summary
        );
        assert_eq!(failure.last_state, Some(last));
        assert_eq!(controls, ["control -v 0 launch"]);
    }
}

// Another launch error ends a Start at once as before, and an instance the tool says runs carries no
// code whatever it notes.
#[test]
fn emu_start_timeout_every_other_answer_to_a_start_is_read_as_before() {
    let refused = InstanceState {
        launch_err_code: 3,
        ..coming_up()
    };
    let (ended, _) = Replay::run(vec![(0, refused)], EmulatorInstanceAction::Start);
    let failure = ended.expect_err("a launch error");
    assert_eq!(stage(&failure.error), Some("mumu_manager_launch_error"));
    assert_eq!(failure.elapsed_ms, 1_000);

    for launch_err_code in [0, TOOL_TIMEOUT] {
        let running = InstanceState {
            android_started: true,
            launch_err_code,
            ..up_but_denied()
        };
        let (ended, _) = Replay::run(
            vec![(0, coming_up()), (9, running)],
            EmulatorInstanceAction::Start,
        );
        let outcome = ended.expect("the Start");
        assert!(outcome.running);
        assert_eq!((outcome.launch_err_code, outcome.elapsed_ms), (0, 10_000));
    }
}

// The answers during a Stop still carry the code of the launch before it: the Stop is confirmed once
// the instance is gone, its shutdown sent once, and one that never goes is an expired wait, not a
// launch error. Goes red when a Stop that worked is told as a failed control.
#[test]
fn emu_start_timeout_a_stop_reads_no_launch_error_of_the_launch_before_it() {
    let gone = InstanceState {
        process_started: false,
        adb_port: None,
        player_state: None,
        ..up_but_denied()
    };
    let (ended, controls) = Replay::run(
        vec![(0, up_but_denied()), (11, gone)],
        EmulatorInstanceAction::Stop,
    );
    let outcome = ended.expect("the Stop that worked");
    assert!(!outcome.process_started && !outcome.running);
    assert_eq!(
        outcome.device_process_present,
        Some(DeviceProcessPresence::Absent)
    );
    assert_eq!((outcome.launch_err_code, outcome.elapsed_ms), (0, 12_000));
    assert_eq!(controls, ["control -v 0 shutdown"]);

    let (ended, controls) = Replay::run(vec![(0, up_but_denied())], EmulatorInstanceAction::Stop);
    let failure = ended.expect_err("the Stop that did nothing");
    assert_eq!(stage(&failure.error), Some("mumu_manager_wait_timeout"));
    assert_eq!(controls, ["control -v 0 shutdown"]);
}

// Only the whole contradiction counts: a process, a denied Android, a launch error, a port and the
// tool's own finished start.
#[test]
fn emu_start_timeout_an_answer_contradicts_itself_only_with_every_member() {
    assert!(up_but_denied().started_despite_launch_error());
    for state in [
        InstanceState {
            process_started: false,
            ..up_but_denied()
        },
        InstanceState {
            android_started: true,
            ..up_but_denied()
        },
        InstanceState {
            launch_err_code: 0,
            ..up_but_denied()
        },
        InstanceState {
            adb_port: None,
            ..up_but_denied()
        },
        InstanceState {
            player_state: Some("starting_rom".to_owned()),
            ..up_but_denied()
        },
        InstanceState {
            player_state: None,
            ..up_but_denied()
        },
    ] {
        assert!(!state.started_despite_launch_error(), "{state:?}");
    }
}

/// The tool's own answer for one index, with the members it gives for a started instance: one that came
/// up after the tool had given its launch up, with the two error codes as given.
fn answer(error_code: i64, launch_err_code: i64) -> Value {
    json!({
        "index": "0",
        "name": "fixture",
        "is_process_started": true,
        "is_android_started": false,
        "player_state": "start_finished",
        "error_code": error_code,
        "launch_err_code": launch_err_code,
        "launch_err_msg": "",
        "launch_time": 1,
        "adb_host_ip": "127.0.0.1",
        "adb_port": PORT,
        "pid": 1
    })
}

// The answer has two members for an error, and which of them carries the tool's launch time-out was not
// observed: in either one it is the instance's launch error, in both shapes of the document. Another
// `error_code` is none, as before. Goes red when one of the two members is not read, which leaves an
// instance that came up late taken as off.
#[test]
fn emu_start_timeout_the_tools_code_counts_in_either_member_of_the_answer() {
    for (error_code, launch_err_code, carried) in [
        (0, 0, 0),
        (TOOL_TIMEOUT, 0, TOOL_TIMEOUT),
        (0, TOOL_TIMEOUT, TOOL_TIMEOUT),
        (TOOL_TIMEOUT, TOOL_TIMEOUT, TOOL_TIMEOUT),
        (3, 0, 0),
        (0, 3, 3),
    ] {
        let flat = answer(error_code, launch_err_code);
        for document in [json!({ "0": flat }), flat] {
            let state = parse_instance_document(&document, 0).expect("a readable answer");
            assert_eq!(state.launch_err_code, carried, "{document}");
            assert_eq!(state.instance_name.as_deref(), Some("fixture"));
            assert_eq!(state.adb_port, Some(PORT));
            assert_eq!(
                state.started_despite_launch_error(),
                carried != 0,
                "{document}"
            );
        }
    }
}

// A listing of every instance tells the same denial by the tool's own finished start and the port; one
// that runs, is still starting or has no port is as the tool says.
#[test]
fn emu_start_timeout_a_listing_tells_an_instance_the_tool_denies() {
    let manager = ResolvedMumuManager {
        install_root: PathBuf::from("C:/fixture"),
        mumu_manager_path: PathBuf::from("C:/fixture/MuMuManager.exe"),
        adb_path: PathBuf::from("C:/fixture/adb.exe"),
        source: MumuManagerSource::ExplicitRoot,
        registry_display_version: None,
    };
    let with = |member: &str, value: Value| {
        let mut entry = answer(0, 0);
        entry[member] = value;
        entry
    };
    for (entry, denied) in [
        (answer(0, 0), true),
        (answer(0, TOOL_TIMEOUT), true),
        (with("is_android_started", json!(true)), false),
        (with("player_state", json!("starting_rom")), false),
        (with("adb_port", Value::Null), false),
    ] {
        let listed = parse_instance(
            Some("0"),
            entry.as_object().expect("an entry"),
            &manager,
            MumuManagerVersion::parse("6.5.7.0").expect("version"),
            &["info", "-v", "all"],
        )
        .expect("a listed instance");
        assert_eq!(listed.denied_although_started(), denied, "{entry}");
    }
}
