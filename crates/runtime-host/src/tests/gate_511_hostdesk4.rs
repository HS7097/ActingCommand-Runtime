// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #511 HOSTDESK-4 (0.12.116; fix round 2; `contracts/emulator-control.md`, "Where the
//! emulator host runs"): one rule, nothing remembered. When the vendor's command line refuses a
//! Start's launch (a non-zero exit, or an error envelope with exit 0), whichever instance's and
//! with no placement in memory, the Runtime asks the provider for the rule of the withdrawal. When
//! it ended the host program, `emulator_host_placement_failed` `not_taking_commands` is told under
//! the instance and the launch is dispatched once more in the same start, the Start's time its
//! whole time; a second refusal fails the start as before, with no third launch. When it ended
//! nothing (an emulator runs, the host program runs on `Default`, the system did not let it end),
//! nothing more is dispatched. A launch that passed its bound or whose readiness wait failed asks
//! for nothing. The withdrawal is an attempt, which the placements' spacing counts from. On
//! HOSTDESK-3's host (`gate_511_hostdesk3`): scripted reads, placements and launches, the fake
//! provider's withdrawal judged by the device crate's `withdrawal_desktop` on its next read, the
//! manual clock, moved between a Start and the next control of the same instance.

use super::emulator_controller::{SCRIPTED_CONFIRMED_MS, SCRIPTED_FAILED_MS, ScriptedControl};
use super::gate_369_s6c::{connectivity, control, stop};
use super::gate_511_hostdesk3::{
    A, LATER_MS, SPACING_MS, hostdesk_host, idle_host, placement_records, placements, request,
    requests,
};
use super::gate_idle1p::{emulator_starts, x_state};
use super::instance_workers::wait_until;
use super::*;
use crate::codes::HostCode;
use crate::host::{CommitReadForTest, CommitSampleForTest};
use actingcommand_contract::outcome::{Location, Outcome};
use actingcommand_contract::{
    EmulatorHostPlace, EmulatorHostPlacement, EmulatorHostSide, EmulatorInstanceAction,
};
use actingcommand_device::codes::DeviceStage;
use actingcommand_device::{HostPlacementReport, HostWithdrawal};
use actingcommand_host_metrics::{CommitSample, NetworkConnectivity};
use serde_json::json;

const START: EmulatorInstanceAction = EmulatorInstanceAction::Start;
pub(super) const B: &str = "hostdesk4.instance.b";
const BACKGROUND: &str = "background";
/// How far the manual clock moves while a launch runs, so that the key of its start lapses: past
/// the Start's bound and its margin.
const LAPSE_MS: u64 = 1_000_000;

/// No emulator runs and the host program runs alone on `background`, the Runtime on `Default`.
fn background_host() -> EmulatorHostPlacement {
    EmulatorHostPlacement {
        host: EmulatorHostPlace::OnDesktop {
            desktop: BACKGROUND.to_owned(),
        },
        ..idle_host()
    }
}

/// `background_host` while another instance's emulator (number 1) runs there.
fn with_an_emulator() -> EmulatorHostPlacement {
    EmulatorHostPlacement {
        emulators: vec![EmulatorHostSide {
            desktop: BACKGROUND.to_owned(),
            instance_indices: vec![1],
            unnumbered: 0,
        }],
        ..background_host()
    }
}

/// Every read of where the host program runs answers `placement`.
fn reads_of(placement: EmulatorHostPlacement) -> FakeEmulatorHostScript {
    Arc::new(std::sync::Mutex::new(VecDeque::from([placement])))
}

/// A launch that failed at `stage`, the vendor's exit code `exit_code`.
fn failed(stage: Location, exit_code: Option<i32>) -> ScriptedControl {
    ScriptedControl::Failed {
        stage,
        exit_code,
        last_state: None,
        device_process_present: None,
    }
}

/// A launch the vendor's command line refused, exiting with `exit_code`.
fn refused(exit_code: i32) -> ScriptedControl {
    failed(
        DeviceStage::MumuManagerControlExit.location(),
        Some(exit_code),
    )
}

/// The withdrawals the provider answered that were not `untouched`, in order.
fn withdrawn(script: &FakeHostPlacementScript) -> Vec<HostWithdrawal> {
    script
        .lock()
        .expect("the placement script")
        .withdrawn
        .clone()
}

/// The host program `FAKE_HOST_PROGRAM` ended on `background` with nothing left.
fn ended_on_background() -> HostWithdrawal {
    HostWithdrawal::Ended {
        process_id: FAKE_HOST_PROGRAM,
        desktop: BACKGROUND.to_owned(),
        left: 0,
    }
}

/// The records of the rule of the withdrawal (`not_taking_commands`), in ledger order.
fn withdrawal_records(host: &RuntimeHost) -> Vec<(Option<InstanceId>, EventSeverity, Outcome)> {
    placement_records(host)
        .into_iter()
        .filter(|(_, _, outcome)| {
            outcome.value("placement_failure") == Some(&json!("not_taking_commands"))
        })
        .collect()
}

/// The time a completed emulator control's result tells.
fn elapsed_of(receipt: &RuntimeReceipt) -> u64 {
    match receipt.result() {
        Some(RuntimeResult::EmulatorInstanceControlled { elapsed_ms, .. }) => *elapsed_ms,
        other => panic!("an emulator control's result: {other:?}"),
    }
}

/// A started host of the instances `instances`, each naming `start_emulator`, on `clock`, whose
/// provider answers the reads `reads` and the placements and withdrawals `script`.
pub(super) fn two_instance_host(
    root: &TempDir,
    instances: [(&str, InstanceId, &Arc<FakeState>); 2],
    clock: &Arc<ManualRuntimeClock>,
    reads: &FakeEmulatorHostScript,
    script: &FakeHostPlacementScript,
) -> RuntimeHost {
    let (connected, _reads) = connectivity(Vec::new(), NetworkConnectivity::Internet);
    let entries = instances
        .iter()
        .map(|(alias, instance, state)| ((*alias).to_owned(), *instance, Arc::clone(state)))
        .collect::<Vec<_>>();
    RuntimeHost::start(
        config(root)
            .with_runtime_clock(clock.clone())
            .with_emulator_autostart(vec![A.to_owned(), B.to_owned()])
            .with_network_connectivity_for_test(connected),
        Arc::new(
            FakeProvider::from_entries(entries)
                .with_emulator_host_script(Arc::clone(reads), Arc::new(AtomicUsize::new(0)))
                .with_host_placements(Arc::clone(script)),
        ),
    )
    .expect("runtime host")
}

/// `hostdesk_host` with #503 MEM's commit seam (ample commit), so that the Runtime stamps when
/// each emulator Start returned.
fn stamping_host(
    root: &TempDir,
    instance: InstanceId,
    state: &Arc<FakeState>,
    clock: &Arc<ManualRuntimeClock>,
    reads: &FakeEmulatorHostScript,
    script: &FakeHostPlacementScript,
) -> RuntimeHost {
    let (connected, _reads) = connectivity(Vec::new(), NetworkConnectivity::Internet);
    let commit: CommitSampleForTest = Arc::new(|| -> CommitReadForTest {
        Ok(CommitSample {
            limit_bytes: 64 << 30,
            available_bytes: 48 << 30,
        })
    });
    RuntimeHost::start(
        config(root)
            .with_runtime_clock(clock.clone())
            .with_emulator_autostart(vec![A.to_owned()])
            .with_network_connectivity_for_test(connected)
            .with_commit_sample_for_test(commit),
        Arc::new(
            FakeProvider::from_entries(vec![(A.to_owned(), instance, Arc::clone(state))])
                .with_emulator_host_script(Arc::clone(reads), Arc::new(AtomicUsize::new(0)))
                .with_host_placements(Arc::clone(script)),
        ),
    )
    .expect("runtime host")
}

// Whoever placed the host program: A's start decision started it, A's launch succeeded. Once the
// spacing has passed, B's launch is refused (exit -502): the rule ends the host program on
// `background` once and B's launch is dispatched once more in the same start, which succeeds after
// two launches, its time the whole Start's. One warning under B names the step, the desktop, the
// host program, the exit code and that nothing was left (no replaced host program, no system
// error). A start of A 1 s later may not attempt a placement: the withdrawal was an attempt.
#[test]
fn hostdesk4_a_refused_launch_of_any_instance_withdraws_the_host_program_and_launches_once_more() {
    let root = TempDir::new().expect("tempdir");
    let (a, b) = (instance_id(), instance_id());
    let (a_state, b_state) = (x_state(), x_state());
    let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
    let reads = reads_of(background_host());
    let script = placements(vec![HostPlacementReport::Started {
        process_id: FAKE_HOST_PROGRAM,
        elapsed: Duration::from_millis(2_000),
    }]);
    let host = two_instance_host(
        &root,
        [(A, a, &a_state), (B, b, &b_state)],
        &clock,
        &reads,
        &script,
    );
    stop(&host, A, 7_401);
    stop(&host, B, 7_402);
    let placed = control(&host, A, START, 7_403);
    assert_eq!(placed.state(), RuntimeReceiptState::Completed, "{placed:?}");

    clock.advance(SPACING_MS);
    b_state.emulator.script_control(START, refused(-502));
    let started = control(&host, B, START, 7_404);
    assert_eq!(
        started.state(),
        RuntimeReceiptState::Completed,
        "{started:?}"
    );
    assert_eq!(emulator_starts(&b_state), 2);
    assert_eq!(emulator_starts(&a_state), 1);
    assert!(
        elapsed_of(&started) >= SCRIPTED_FAILED_MS + SCRIPTED_CONFIRMED_MS,
        "{started:?}"
    );
    assert_eq!(withdrawn(&script), vec![ended_on_background()]);
    let records = withdrawal_records(&host);
    let [(instance, severity, withdrawal)] = &records[..] else {
        panic!("one withdrawal: {records:?}");
    };
    assert_eq!((*instance, *severity), (Some(b), EventSeverity::Warning));
    assert!(
        withdrawal.is(HostCode::EmulatorHostPlacementFailed),
        "{withdrawal:?}"
    );
    assert_eq!(withdrawal.value("alias"), Some(&json!(B)));
    assert_eq!(withdrawal.value("desktop"), Some(&json!(BACKGROUND)));
    assert_eq!(withdrawal.value("pid"), Some(&json!(FAKE_HOST_PROGRAM)));
    assert_eq!(withdrawal.value("exit_code"), Some(&json!(-502)));
    assert_eq!(withdrawal.value("remaining_count"), Some(&json!(0)));
    assert_eq!(withdrawal.value("replaced_pid"), None);
    assert_eq!(withdrawal.value("os_error"), None);

    clock.advance(LATER_MS);
    stop(&host, A, 7_405);
    let again = control(&host, A, START, 7_406);
    assert_eq!(again.state(), RuntimeReceiptState::Completed, "{again:?}");
    assert_eq!(
        requests(&script),
        vec![request(true), request(true), request(false)]
    );
    assert_eq!(withdrawn(&script).len(), 1);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// A Runtime that has placed nothing since it started withdraws all the same when the vendor's
// command line refuses the first launch: by a non-zero exit, or by an error envelope with exit 0.
// Each start completes after two launches and one withdrawal.
#[test]
fn hostdesk4_a_fresh_runtime_withdraws_on_a_launch_refused_by_exit_or_envelope() {
    // Between the two dispatches the number changes hands. Even an inconclusive second
    // read prevents a second launch, while the first refusal and withdrawal stay visible.
    for confirmed in [false, true] {
        use super::emulator_controller::{FAKE_EMULATOR_NAME, ScriptedName};
        let root = TempDir::new().expect("tempdir");
        let state = x_state();
        let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
        let reads = reads_of(background_host());
        let script = placements(Vec::new());
        let host = hostdesk_host(&root, instance_id(), &state, &clock, &reads, &script);
        stop(&host, A, 7_490);
        state.emulator.script_control(START, refused(1));
        state
            .emulator
            .script_name(ScriptedName::Named(FAKE_EMULATOR_NAME));
        state
            .emulator
            .script_name(ScriptedName::Named("neutral-other"));
        state.emulator.script_name(if confirmed {
            ScriptedName::Named("neutral-other")
        } else {
            ScriptedName::Silent
        });
        let result = control(&host, A, START, 7_491);
        assert_eq!(result.state(), RuntimeReceiptState::Failed, "{result:?}");
        assert!(result.outcome().is(if confirmed {
            HostCode::EmulatorControlUnavailable
        } else {
            HostCode::EmulatorStateReadFailed
        }));
        assert_eq!(emulator_starts(&state), 1);
        assert_eq!(withdrawal_records(&host).len(), 1);
        assert!(host.fatal_error().expect("runtime health").is_none());
        host.close().expect("close host");
    }
    let refusals = [
        refused(1),
        failed(DeviceStage::MumuManagerControlErrcode.location(), Some(0)),
    ];
    for (case, refusal) in refusals.into_iter().enumerate() {
        let root = TempDir::new().expect("tempdir");
        let a = instance_id();
        let a_state = x_state();
        let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
        let reads = reads_of(background_host());
        let script = placements(Vec::new());
        let host = hostdesk_host(&root, a, &a_state, &clock, &reads, &script);
        stop(&host, A, 7_501);
        a_state.emulator.script_control(START, refusal);

        let started = control(&host, A, START, 7_502);
        assert_eq!(
            started.state(),
            RuntimeReceiptState::Completed,
            "case {case}: {started:?}"
        );
        assert_eq!(emulator_starts(&a_state), 2, "case {case}");
        assert_eq!(
            withdrawn(&script),
            vec![ended_on_background()],
            "case {case}"
        );
        assert_eq!(withdrawal_records(&host).len(), 1, "case {case}");
        assert!(host.fatal_error().expect("runtime health").is_none());
        host.close().expect("close host");
    }
}

// A launch the vendor's command line did not refuse asks for no withdrawal: one that passed its
// bound (no exit code) or one it took whose readiness wait then failed (exit 0). The start fails
// as before after one launch, nothing withdrawn and nothing told of it.
#[test]
fn hostdesk4_a_launch_that_timed_out_or_whose_readiness_failed_withdraws_nothing() {
    let failures = [
        failed(DeviceStage::MumuManagerTimeout.location(), None),
        failed(DeviceStage::MumuManagerWaitTimeout.location(), Some(0)),
    ];
    for (case, failure) in failures.into_iter().enumerate() {
        let root = TempDir::new().expect("tempdir");
        let a = instance_id();
        let a_state = x_state();
        let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
        let reads = reads_of(background_host());
        let script = placements(Vec::new());
        let host = hostdesk_host(&root, a, &a_state, &clock, &reads, &script);
        stop(&host, A, 7_601);
        a_state.emulator.script_control(START, failure);

        let started = control(&host, A, START, 7_602);
        assert_ne!(
            started.state(),
            RuntimeReceiptState::Completed,
            "case {case}: {started:?}"
        );
        assert_eq!(emulator_starts(&a_state), 1, "case {case}");
        assert!(withdrawn(&script).is_empty(), "case {case}");
        assert!(withdrawal_records(&host).is_empty(), "case {case}");
        assert!(host.fatal_error().expect("runtime health").is_none());
        host.close().expect("close host");
    }
}

// The rule ends nothing while another instance's emulator runs, nor while the host program runs on
// `Default` (where a person may be looking at it): the refused launch fails the start as a refused
// launch always did, after one launch, nothing withdrawn and nothing told of it.
#[test]
fn hostdesk4_a_refused_launch_withdraws_nothing_while_an_emulator_runs_or_on_the_default_desktop() {
    for (case, read) in [with_an_emulator(), idle_host()].into_iter().enumerate() {
        let root = TempDir::new().expect("tempdir");
        let a = instance_id();
        let a_state = x_state();
        let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
        let reads = reads_of(read);
        let script = placements(Vec::new());
        let host = hostdesk_host(&root, a, &a_state, &clock, &reads, &script);
        stop(&host, A, 7_651);
        a_state.emulator.script_control(START, refused(-502));

        let started = control(&host, A, START, 7_652);
        assert_eq!(
            started.state(),
            RuntimeReceiptState::Failed,
            "case {case}: {started:?}"
        );
        assert!(
            started.outcome().is(HostCode::EmulatorControlFailed),
            "case {case}: {started:?}"
        );
        assert_eq!(emulator_starts(&a_state), 1, "case {case}");
        assert!(withdrawn(&script).is_empty(), "case {case}");
        assert!(withdrawal_records(&host).is_empty(), "case {case}");
        assert!(host.fatal_error().expect("runtime health").is_none());
        host.close().expect("close host");
    }
}

// When the launch after the withdrawal is refused too, the start fails as a refused launch always
// did (`emulator_control_failed`), after two launches and one withdrawal: no third. When the
// system did not let the host program end, nothing more is dispatched: the warning names the
// system's error and what was left, and the start fails after one launch.
#[test]
fn hostdesk4_no_third_launch_and_no_second_one_when_nothing_was_ended() {
    let root = TempDir::new().expect("tempdir");
    let a = instance_id();
    let a_state = x_state();
    let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
    let reads = reads_of(background_host());
    let script = placements(Vec::new());
    let host = hostdesk_host(&root, a, &a_state, &clock, &reads, &script);
    stop(&host, A, 7_701);
    a_state.emulator.script_control(START, refused(-502));
    a_state.emulator.script_control(START, refused(-502));
    let twice = control(&host, A, START, 7_702);
    assert_eq!(twice.state(), RuntimeReceiptState::Failed, "{twice:?}");
    assert!(
        twice.outcome().is(HostCode::EmulatorControlFailed),
        "{twice:?}"
    );
    assert_eq!(emulator_starts(&a_state), 2);
    assert_eq!(withdrawn(&script), vec![ended_on_background()]);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");

    let root = TempDir::new().expect("tempdir");
    let a = instance_id();
    let a_state = x_state();
    let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
    let reads = reads_of(background_host());
    let unended = HostWithdrawal::EndFailed {
        process_id: FAKE_HOST_PROGRAM,
        desktop: BACKGROUND.to_owned(),
        left: 2,
        os_error: Some(5),
    };
    let script = placements(Vec::new());
    script
        .lock()
        .expect("the placement script")
        .withdrawals
        .push_back(unended.clone());
    let host = hostdesk_host(&root, a, &a_state, &clock, &reads, &script);
    stop(&host, A, 7_711);
    a_state.emulator.script_control(START, refused(-502));
    let once = control(&host, A, START, 7_712);
    assert_eq!(once.state(), RuntimeReceiptState::Failed, "{once:?}");
    assert!(
        once.outcome().is(HostCode::EmulatorControlFailed),
        "{once:?}"
    );
    assert_eq!(emulator_starts(&a_state), 1);
    assert_eq!(withdrawn(&script), vec![unended]);
    let records = withdrawal_records(&host);
    let [(_, severity, withdrawal)] = &records[..] else {
        panic!("one withdrawal: {records:?}");
    };
    assert_eq!(*severity, EventSeverity::Warning);
    assert_eq!(withdrawal.value("pid"), Some(&json!(FAKE_HOST_PROGRAM)));
    assert_eq!(withdrawal.value("os_error"), Some(&json!(5)));
    assert_eq!(withdrawal.value("remaining_count"), Some(&json!(2)));
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// A Start whose key lapsed while its refused launch ran has its renewal before the second launch
// refused: the start fails after one launch, the withdrawal told, and it still returns through the
// stamp the automatic starts' spacing counts from, at the clock, as every Start does.
#[test]
fn hostdesk4_a_start_whose_renewal_before_its_second_launch_is_refused_still_stamps_its_return() {
    let root = TempDir::new().expect("tempdir");
    let a = instance_id();
    let a_state = x_state();
    let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
    let reads = reads_of(background_host());
    let script = placements(Vec::new());
    let host = stamping_host(&root, a, &a_state, &clock, &reads, &script);
    stop(&host, A, 7_801);
    a_state.emulator.script_control(START, refused(-502));
    a_state.block_emulator_start.store(true, Ordering::Release);

    let started = thread::scope(|scope| {
        let starting = scope.spawn(|| control(&host, A, START, 7_802));
        wait_until("the first launch", || {
            a_state.emulator_start_entered.load(Ordering::Acquire)
        });
        clock.advance(LAPSE_MS);
        a_state.block_emulator_start.store(false, Ordering::Release);
        starting.join().expect("the start's thread")
    });
    assert_eq!(started.state(), RuntimeReceiptState::Failed, "{started:?}");
    assert_eq!(emulator_starts(&a_state), 1);
    assert_eq!(withdrawn(&script), vec![ended_on_background()]);
    assert_eq!(withdrawal_records(&host).len(), 1);
    assert_eq!(
        host.emulator_start_returned_for_test()
            .expect("the start gate's memory"),
        Some(clock.monotonic_ms())
    );
    host.close().expect("close host");
}
