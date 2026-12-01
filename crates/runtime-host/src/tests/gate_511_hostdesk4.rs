// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #511 HOSTDESK-4 (0.12.116; `contracts/emulator-control.md`, "Where the emulator host
//! runs", "The placement"): the first launch after a placement is its check. When the vendor's
//! command line refuses the Start's launch of the instance whose start decision placed the host
//! program, the Runtime withdraws that host program through the provider, records
//! `emulator_host_placement_failed` with `placement_failure` `not_taking_commands` under the
//! instance, and dispatches the launch once more in the same start; a second refusal fails the
//! start as before, with no third launch. A refused launch after a decision that placed nothing
//! ends nothing, and a launch that succeeds leaves everything as before. The withdrawal is an
//! attempt, so a start within `placement_spacing_ms` places nothing. On HOSTDESK-3's host
//! (`gate_511_hostdesk3`): scripted reads, placements and launches, every request and withdrawal
//! recorded, the manual clock, no commit seam.

use super::emulator_controller::ScriptedControl;
use super::gate_369_s6c::{control, stop};
use super::gate_511_hostdesk3::{
    A, DEFAULT, LATER_MS, SPACING_MS, hostdesk_host, idle_host, placement_records, placements,
    request, requests,
};
use super::gate_idle1p::{emulator_starts, x_state};
use super::*;
use crate::codes::HostCode;
use actingcommand_contract::EmulatorInstanceAction;
use actingcommand_device::codes::DeviceStage;
use actingcommand_device::{HostPlacementReport, StartedProcess};
use serde_json::json;

const START: EmulatorInstanceAction = EmulatorInstanceAction::Start;
/// The host program the scripted placements start: its id and its creation time.
const PLACED: StartedProcess = StartedProcess {
    process_id: 1_000,
    created: Some(1_000),
};

/// The scripted placement that started `PLACED` in place of the host program 10.
fn replaced() -> HostPlacementReport {
    HostPlacementReport::Replaced {
        process_id: PLACED.process_id,
        created: PLACED.created,
        replaced: 10,
        helpers_ended: 1,
        helpers_left: 0,
        elapsed: Duration::from_millis(2_000),
    }
}

/// A launch the vendor's command line refused, exiting with `exit_code`.
fn refused(exit_code: i32) -> ScriptedControl {
    ScriptedControl::Failed {
        stage: DeviceStage::MumuManagerControlExit.location(),
        exit_code: Some(exit_code),
        last_state: None,
        device_process_present: None,
    }
}

/// The host programs the provider was asked to withdraw, in order.
fn withdrawn(script: &FakeHostPlacementScript) -> Vec<StartedProcess> {
    script
        .lock()
        .expect("the placement script")
        .withdrawn
        .clone()
}

// A person's start whose decision started the host program in place of another, and whose launch
// the vendor's command line refused (-502), withdraws that host program once and launches once
// more in the same start, which succeeds: two launches, the start completed. The withdrawal is one
// warning under the instance naming the step, the desktop, the withdrawn and the replaced host
// program, the launch's exit code and that nothing was left. A start 1 s later may not attempt
// and is told `emulator_host_placement_spaced` with what is left of the spacing; its launch
// succeeds and nothing more is withdrawn.
#[test]
fn hostdesk4_a_refused_first_launch_withdraws_the_placed_host_program_and_launches_once_more() {
    let root = TempDir::new().expect("tempdir");
    let a = instance_id();
    let a_state = x_state();
    let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
    let reads = Arc::new(std::sync::Mutex::new(VecDeque::from([idle_host()])));
    let script = placements(vec![replaced(), HostPlacementReport::Spaced]);
    let host = hostdesk_host(&root, a, &a_state, &clock, &reads, &script);
    stop(&host, A, 7_101);
    a_state.emulator.script_control(START, refused(-502));

    let withdrawn_at = clock.monotonic_ms();
    let first = control(&host, A, START, 7_102);
    assert_eq!(first.state(), RuntimeReceiptState::Completed, "{first:?}");
    assert_eq!(emulator_starts(&a_state), 2);
    assert_eq!(withdrawn(&script), vec![PLACED]);
    clock.advance(LATER_MS);
    stop(&host, A, 7_103);
    let spaced_at = clock.monotonic_ms();
    let second = control(&host, A, START, 7_104);
    assert_eq!(second.state(), RuntimeReceiptState::Completed, "{second:?}");
    assert_eq!(emulator_starts(&a_state), 3);
    assert_eq!(withdrawn(&script), vec![PLACED]);
    assert_eq!(requests(&script), vec![request(true), request(false)]);

    let records = placement_records(&host);
    let [
        (_, _, placed),
        (withdrawn_instance, withdrawn_severity, withdrawal),
        (_, _, spaced),
    ] = &records[..]
    else {
        panic!("a replacement, a withdrawal and a spaced record: {records:?}");
    };
    assert!(placed.is(HostCode::EmulatorHostReplaced), "{placed:?}");
    assert!(
        withdrawal.is(HostCode::EmulatorHostPlacementFailed),
        "{withdrawal:?}"
    );
    assert_eq!(
        (*withdrawn_instance, *withdrawn_severity),
        (Some(a), EventSeverity::Warning)
    );
    assert_eq!(withdrawal.value("alias"), Some(&json!(A)));
    assert_eq!(withdrawal.value("desktop"), Some(&json!(DEFAULT)));
    assert_eq!(
        withdrawal.value("placement_failure"),
        Some(&json!("not_taking_commands"))
    );
    assert_eq!(withdrawal.value("pid"), Some(&json!(1_000)));
    assert_eq!(withdrawal.value("replaced_pid"), Some(&json!(10)));
    assert_eq!(withdrawal.value("exit_code"), Some(&json!(-502)));
    assert_eq!(withdrawal.value("remaining_count"), Some(&json!(0)));
    assert_eq!(withdrawal.value("os_error"), None);
    assert!(
        spaced.is(HostCode::EmulatorHostPlacementSpaced),
        "{spaced:?}"
    );
    assert_eq!(
        spaced.value("retry_after_ms"),
        Some(&json!(withdrawn_at + SPACING_MS - spaced_at))
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// When the launch after the withdrawal is refused too, the start fails as a refused launch always
// did (`emulator_control_failed`), after two launches and one withdrawal: no third launch.
#[test]
fn hostdesk4_a_second_refused_launch_fails_the_start_as_before_with_no_third() {
    let root = TempDir::new().expect("tempdir");
    let a = instance_id();
    let a_state = x_state();
    let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
    let reads = Arc::new(std::sync::Mutex::new(VecDeque::from([idle_host()])));
    let script = placements(vec![replaced()]);
    let host = hostdesk_host(&root, a, &a_state, &clock, &reads, &script);
    stop(&host, A, 7_201);
    a_state.emulator.script_control(START, refused(-502));
    a_state.emulator.script_control(START, refused(-502));

    let start = control(&host, A, START, 7_202);
    assert_eq!(start.state(), RuntimeReceiptState::Failed, "{start:?}");
    assert!(
        start.outcome().is(HostCode::EmulatorControlFailed),
        "{start:?}"
    );
    assert_eq!(emulator_starts(&a_state), 2);
    assert_eq!(withdrawn(&script), vec![PLACED]);
    let records = placement_records(&host);
    let [(_, _, placed), (_, _, withdrawal)] = &records[..] else {
        panic!("a replacement and a withdrawal: {records:?}");
    };
    assert!(placed.is(HostCode::EmulatorHostReplaced), "{placed:?}");
    assert_eq!(
        withdrawal.value("placement_failure"),
        Some(&json!("not_taking_commands"))
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// A placement whose launch succeeds is as before: one launch, the start completed, no withdrawal,
// one `emulator_host_started`. The next start's decision places nothing (within the spacing), and
// its launch, refused (exit 1), fails the start as before with one launch and nothing withdrawn:
// a refused launch ends nothing that its own start decision did not place.
#[test]
fn hostdesk4_a_refused_launch_without_its_own_placement_ends_nothing() {
    let root = TempDir::new().expect("tempdir");
    let a = instance_id();
    let a_state = x_state();
    let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
    let reads = Arc::new(std::sync::Mutex::new(VecDeque::from([idle_host()])));
    let script = placements(vec![
        HostPlacementReport::Started {
            process_id: PLACED.process_id,
            created: PLACED.created,
            elapsed: Duration::from_millis(2_000),
        },
        HostPlacementReport::Untouched,
    ]);
    let host = hostdesk_host(&root, a, &a_state, &clock, &reads, &script);
    stop(&host, A, 7_301);

    let placed = control(&host, A, START, 7_302);
    assert_eq!(placed.state(), RuntimeReceiptState::Completed, "{placed:?}");
    assert_eq!(emulator_starts(&a_state), 1);
    stop(&host, A, 7_303);
    a_state.emulator.script_control(START, refused(1));
    let start = control(&host, A, START, 7_304);
    assert_eq!(start.state(), RuntimeReceiptState::Failed, "{start:?}");
    assert!(
        start.outcome().is(HostCode::EmulatorControlFailed),
        "{start:?}"
    );
    assert_eq!(emulator_starts(&a_state), 2);
    assert!(withdrawn(&script).is_empty());
    assert_eq!(requests(&script), vec![request(true), request(false)]);
    let records = placement_records(&host);
    let [(_, _, started)] = &records[..] else {
        panic!("one placement record: {records:?}");
    };
    assert!(started.is(HostCode::EmulatorHostStarted), "{started:?}");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}
