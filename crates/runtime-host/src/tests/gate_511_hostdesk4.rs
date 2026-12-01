// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #511 HOSTDESK-4 (0.12.116; `contracts/emulator-control.md`, "Where the emulator host
//! runs", "The placement"): a placement whose started host program took no commands of the
//! vendor's command line and was withdrawn holds no start: the start goes on (the vendor's command
//! line brings the host program up its own way), the withdrawal is one warning
//! `emulator_host_placement_failed` with `placement_failure` `not_taking_commands` under the
//! instance, and it is an attempt like any other, so a start within `placement_spacing_ms` places
//! nothing. On HOSTDESK-3's host (`gate_511_hostdesk3`): scripted reads and placements, each
//! request recorded, the manual clock, no commit seam.

use super::gate_369_s6c::{control, stop};
use super::gate_511_hostdesk3::{
    A, DEFAULT, LATER_MS, SPACING_MS, hostdesk_host, idle_host, placement_records, placements,
    request, requests,
};
use super::gate_idle1p::{emulator_starts, x_state};
use super::*;
use crate::codes::HostCode;
use actingcommand_contract::EmulatorInstanceAction;
use actingcommand_device::HostPlacementReport;
use serde_json::json;

// A person's start whose placement started the host program in place of another, then withdrew it
// because the vendor's command line did not answer through it, starts the emulator all the same,
// with one warning under the instance naming the step, the desktop, the withdrawn host program,
// the replaced one and that nothing was left; a start 1 s later may not attempt and is told
// `emulator_host_placement_spaced` with what is left of the spacing since the withdrawal.
#[test]
fn hostdesk4_a_start_goes_on_after_its_host_program_took_no_commands_and_the_next_is_spaced() {
    let root = TempDir::new().expect("tempdir");
    let a = instance_id();
    let a_state = x_state();
    let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
    let reads = Arc::new(std::sync::Mutex::new(VecDeque::from([idle_host()])));
    let script = placements(vec![
        HostPlacementReport::NotTakingCommands {
            process_id: 1_000,
            replaced: Some(10),
            left: 0,
            os_error: None,
        },
        HostPlacementReport::Spaced,
    ]);
    let host = hostdesk_host(&root, a, &a_state, &clock, &reads, &script);
    stop(&host, A, 7_101);

    let attempted_at = clock.monotonic_ms();
    let first = control(&host, A, EmulatorInstanceAction::Start, 7_102);
    assert_eq!(first.state(), RuntimeReceiptState::Completed, "{first:?}");
    assert_eq!(emulator_starts(&a_state), 1);
    clock.advance(LATER_MS);
    stop(&host, A, 7_103);
    let spaced_at = clock.monotonic_ms();
    let second = control(&host, A, EmulatorInstanceAction::Start, 7_104);
    assert_eq!(second.state(), RuntimeReceiptState::Completed, "{second:?}");
    assert_eq!(emulator_starts(&a_state), 2);
    assert_eq!(requests(&script), vec![request(true), request(false)]);

    let records = placement_records(&host);
    let [
        (withdrawn_instance, withdrawn_severity, withdrawn),
        (spaced_instance, _, spaced),
    ] = &records[..]
    else {
        panic!("a withdrawal and a spaced record: {records:?}");
    };
    assert!(
        withdrawn.is(HostCode::EmulatorHostPlacementFailed),
        "{withdrawn:?}"
    );
    assert_eq!(
        (*withdrawn_instance, *withdrawn_severity),
        (Some(a), EventSeverity::Warning)
    );
    assert_eq!(withdrawn.value("alias"), Some(&json!(A)));
    assert_eq!(withdrawn.value("desktop"), Some(&json!(DEFAULT)));
    assert_eq!(
        withdrawn.value("placement_failure"),
        Some(&json!("not_taking_commands"))
    );
    assert_eq!(withdrawn.value("pid"), Some(&json!(1_000)));
    assert_eq!(withdrawn.value("replaced_pid"), Some(&json!(10)));
    assert_eq!(withdrawn.value("remaining_count"), Some(&json!(0)));
    assert_eq!(withdrawn.value("os_error"), None);
    assert!(
        spaced.is(HostCode::EmulatorHostPlacementSpaced),
        "{spaced:?}"
    );
    assert_eq!(*spaced_instance, Some(a));
    assert_eq!(
        spaced.value("retry_after_ms"),
        Some(&json!(attempted_at + SPACING_MS - spaced_at))
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}
