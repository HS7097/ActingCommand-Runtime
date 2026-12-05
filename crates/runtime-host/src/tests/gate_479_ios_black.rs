// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #479 IOS-BLACK (since 0.12.135; the coordinator's rulings of 12-05;
// contracts/device-binding.md, "The black picture"). Seen on an iOS handset whose device group
// switches between applications: the startup package started the next application and its arrival
// wait took a first frame 3.7 s later, still the application's black start; the capture refused it
// as all black (`capture_backend_operation_failed` caused by `capture_frame_all_black`), the run
// failed and the switch with it (`application_switch_failed` at `startup_package`), the member
// cooling down.
//
// On `gate_479_ios_entry`'s instance alone on its device (a bound iOS handset on the host's fake
// provider, the neutral package its startup package: from any screen it restarts the application,
// to `home`), the fake answering the first captures after each application command with a picture
// its backend refuses as all black and keeps its session (`FrameRefusal::AllBlack`, holding
// nothing), as `acib`'s capture does:
//
// - h1: three of them, then the home: the switch's startup run waits across them and arrives, the
//   switch and the run succeed, no run ends failed and no switch failure is recorded; each black
//   picture is the failed capture it was before (its record caused by `capture_frame_all_black`).
// - h2: a whole window of them: the startup run's wait ends with its own `page_confirmation_failed`,
//   which names the black picture as its cause, and the switch fails with that code.
// - h3: a capture that fails for another cause after two of them ends the startup run with that
//   failure at once: the switch fails with `capture_backend_operation_failed`, naming no black
//   picture, and the device took no capture after it.

use super::gate_479_ios_entry::{
    Device, Lone, assert_switch_failed, completed_run, names_code, startup_scheduled,
};
use super::*;
use crate::codes::HostCode;
use actingcommand_contract::RuntimePayload;
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::Outcome;

const PAGE_NOT_CONFIRMED: &str =
    actingcommand_execution_kernel::ExecutionKernelCode::PageConfirmationFailed.as_str();

/// The cause of `outcome` linked `caused_by` whose code is `code`.
fn cause_named<'a>(outcome: &'a Outcome, code: &str) -> Option<&'a Outcome> {
    outcome
        .causes()
        .iter()
        .find(|link| {
            link.relation().as_str() == "caused_by" && link.outcome().code().as_str() == code
        })
        .map(|link| link.outcome())
}

/// The ruling's first case through the host: the startup run of the switch before a run waits
/// across three black pictures after its restart and arrives on the home; the switch and the run
/// succeed. No run ends failed, no switch failure is recorded and no cooldown runs. Ruling 4: each
/// black picture is recorded as the failed capture it was before, its cause
/// `capture_frame_all_black`, and nothing more.
#[test]
fn ios_black_h1_a_startup_run_waits_across_black_pictures_and_the_switch_succeeds() {
    let lone = Lone::start(Device::Ios, true, None);
    lone.state.black_pictures_after_application(3);
    let reads = lone.front(None);
    let receipt = lone.run(5_135);
    completed_run(&receipt);
    assert_eq!(reads.load(Ordering::Acquire), 1, "the switch's one read");
    assert_eq!(
        lone.actions(),
        [ApplicationLifecycleAction::Restart],
        "the startup run's restart only"
    );
    let events = lone.events();
    assert!(
        startup_scheduled(&events).is_some(),
        "the startup package ran"
    );
    assert_eq!(lone.cooldowns(), 0, "the switch did not fail");
    for event in &events {
        if let EventPayload::Task(TaskPayload::Semantic(payload)) = event.payload()
            && let TaskSemanticFact::TerminalCommitted { task_result, .. } = payload.fact()
        {
            assert_eq!(*task_result, TaskOutcome::Success, "no run ended failed");
        }
        if let EventPayload::Runtime(RuntimePayload::Failed(record)) = event.payload() {
            assert!(
                !names_code(record.outcome(), HostCode::ApplicationSwitchFailed.as_str()),
                "no switch failure: {record:?}"
            );
        }
    }
    let failed_captures = events
        .iter()
        .filter_map(|event| match event.payload() {
            EventPayload::Capture(CapturePayload::Failed(failed)) => Some(failed.outcome()),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(failed_captures.len(), 3, "{failed_captures:?}");
    for outcome in failed_captures {
        assert_eq!(
            outcome.code().as_str(),
            SharedCode::CaptureBackendOperationFailed.as_str(),
            "{outcome:?}"
        );
        assert!(
            names_code(outcome, HostCode::CaptureFrameAllBlack.as_str()),
            "{outcome:?}"
        );
    }
    lone.close();
}

/// The ruling's second case through the host: every capture after the restart is a black picture.
/// The startup run's arrival wait spends its window and ends with its own
/// `page_confirmation_failed`, whose cause is the black picture (`capture_frame_all_black`); the
/// switch fails at `startup_package` with that code, and the handset's switch cooldown runs.
#[test]
fn ios_black_h2_a_window_of_black_pictures_fails_the_switch_with_the_waits_own_code() {
    let lone = Lone::start(Device::Ios, true, None);
    lone.state.black_pictures_after_application(1_000_000);
    lone.front(None);
    let receipt = lone.run(5_136);
    assert_switch_failed(&receipt, PAGE_NOT_CONFIRMED);
    let failure = cause_named(receipt.outcome(), PAGE_NOT_CONFIRMED)
        .unwrap_or_else(|| panic!("the startup run's failure as the cause: {receipt:?}"));
    assert!(
        names_code(failure, HostCode::CaptureFrameAllBlack.as_str()),
        "the black picture is the wait's cause: {failure:?}"
    );
    assert_eq!(
        lone.actions(),
        [ApplicationLifecycleAction::Restart],
        "the startup run's restart only"
    );
    assert_eq!(lone.cooldowns(), 1, "the handset's switch cooldown");
    lone.close();
}

/// The ruling's third case through the host: two black pictures, then a capture that fails for
/// another cause. The startup run ends with that failure at once: the switch fails at
/// `startup_package` with `capture_backend_operation_failed`, its cause naming no black picture,
/// and the device took no capture after the failed one.
#[test]
fn ios_black_h3_another_capture_failure_still_ends_the_startup_run() {
    let lone = Lone::start(Device::Ios, true, None);
    lone.state.black_pictures_after_application(5);
    lone.state.fail_capture_after_application(3);
    lone.front(None);
    let receipt = lone.run(5_137);
    let failed = SharedCode::CaptureBackendOperationFailed.as_str();
    assert_switch_failed(&receipt, failed);
    let failure = cause_named(receipt.outcome(), failed)
        .unwrap_or_else(|| panic!("the startup run's failure as the cause: {receipt:?}"));
    assert!(
        !names_code(failure, HostCode::CaptureFrameAllBlack.as_str()),
        "the other failure carries no black picture: {failure:?}"
    );
    assert!(
        !names_code(receipt.outcome(), PAGE_NOT_CONFIRMED),
        "the wait did not go on: {receipt:?}"
    );
    assert_eq!(
        lone.actions(),
        [ApplicationLifecycleAction::Restart],
        "the startup run's restart only"
    );
    assert_eq!(
        lone.state
            .capture_after_application(lone.state.capture_count.load(Ordering::Acquire)),
        3,
        "no capture after the failed one"
    );
    lone.close();
}
