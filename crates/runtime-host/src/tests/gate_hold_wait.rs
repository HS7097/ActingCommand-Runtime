// SPDX-License-Identifier: AGPL-3.0-only

// HOLD-WAIT (`runtime-client` 24; the coordinator's ruling HW1 to HW8 and its tests T1, T2 and T4;
// `contracts/scheduling-pause.md`, "Two modes"): a tool's hold (`quiet_or_lift`) asks no run to
// stop. Its drain waits for the runs in flight to end on their own; a run still in flight at the end
// of its caller's time (the drain timeout plus the grace) fails the hold
// (`scheduling_pause_drain_incomplete`, `count` the runs) and lifts it, and the run goes on as if no
// hold had been asked. A person's pause (`stand`) is unchanged.
//
// The fixture has the production's shape: two instances that capture through the Nemu IPC, so every
// lease end closes the instance's session (the multi-Nemu gate, `keeps_device_session`; the
// `gate_419_iso5a.rs` and `gate_lease_gone.rs` fix round's shape), and a direct run of the one-tap
// package (`gate_369s5::direct_run_package`, which completes once its tap shows the target page) held
// at its package admission (`run_at_contained_task_checkpoint_for_test`, on the thread that runs it)
// until the test lets it go: the run is in the run table and holds its lease meanwhile.
// - `hold_wait_t1_*`: the hold meets the run, which ends on its own within the hold's time: the run
//   completes as a success (not `contained_task_paused`), and the hold is taken, `released`, with
//   `drained` `{finished: 1, cancelled: 0}` and no cause.
// - `hold_wait_t2_*`: the run outlasts the hold's time (its deadlines already past): the hold fails
//   at once `scheduling_pause_drain_incomplete` with `count` 1 and is lifted (its record and its
//   lift's), the run still in flight, not asked to stop; let go, it completes as a success.
// - T4 (a person's pause still asks its runs to stop at the drain timeout, unchanged) is pinned by
//   `instance_workers::a_pause_that_cancels_rung_three_s_package_run_ends_the_climb_at_warning` (a
//   `stand` pause whose drain cancels rung 3's run: the rung fails `contained_task_paused`) and by
//   `gate_480_pg2c`'s L2 `stand` half; nothing there changes.
// Every wait returns as soon as what it waits for is seen; `GATE_WAIT` only bounds a broken run.

use super::gate_369_s6c::head;
use super::gate_411_a64::nemu_capture;
use super::gate_480_pg2b::{instance_pause_as, names_instance, pause_records_after, pause_stage};
use super::instance_workers::wait_until;
use super::*;
use actingcommand_contract::{InstancePauseStage, PauseObstacle, SchedulingPauseMode};

/// The one bound of a cross-thread wait in this file.
const GATE_WAIT: Duration = Duration::from_secs(120);
const HOLD: SchedulingPauseMode = SchedulingPauseMode::QuietOrLift;
/// The instance a run and a hold meet on, and the other Nemu instance beside it.
const NEMU: &str = "hold-wait.first";
const NEMU_OTHER: &str = "hold-wait.second";

/// The started host with two instances that capture through the Nemu IPC, its configuration
/// `configure`d: the host, `NEMU`'s instance id and the path of the one-tap package `NEMU`'s run
/// runs (its fake set up for it).
fn two_nemu_host(
    root: &TempDir,
    configure: impl FnOnce(RuntimeHostConfig) -> RuntimeHostConfig,
) -> (RuntimeHost, InstanceId, String) {
    let state = Arc::new(FakeState::default());
    let other_state = Arc::new(FakeState::default());
    let package = super::gate_369s5::direct_run_package(root, &state);
    let nemu = instance_id();
    let provider = FakeProvider::from_entries([
        (NEMU.to_owned(), nemu, Arc::clone(&state)),
        (NEMU_OTHER.to_owned(), instance_id(), other_state),
    ]);
    let resolved = provider
        .resolve(NEMU)
        .expect("the instance")
        .with_configuration(nemu_capture("TESTSERIAL0001"));
    let other_resolved = provider
        .resolve(NEMU_OTHER)
        .expect("the other instance")
        .with_configuration(nemu_capture("TESTSERIAL0002"));
    let provider = provider
        .with_resolved_for(NEMU, resolved)
        .with_resolved_for(NEMU_OTHER, other_resolved);
    let host = RuntimeHost::start(configure(config(root)), Arc::new(provider))
        .expect("runtime host with two Nemu instances");
    assert!(
        !host
            .keeps_device_session_for_test(NEMU)
            .expect("the session gate"),
        "outside the multi-Nemu gate: every lease end closes the session"
    );
    (host, nemu, package)
}

/// A direct run of `package` on `NEMU`.
fn direct_run(package: &str) -> RuntimeRequest {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    runtime_request(
        &ids,
        RuntimeOperation::run_contained_task(
            NEMU,
            ids.mint_holder_id().expect("holder"),
            ContainedTaskRequest::new(package.to_owned()).expect("task request"),
        ),
    )
}

fn process(host: &RuntimeHost, request: &RuntimeRequest, connection: u64) -> RuntimeReceipt {
    host.process_request_for_test(request, ConnectionId::new(connection).expect("connection"))
        .expect("the receipt")
}

/// The run completed as a success: it ended on its own, not stopped at a checkpoint.
#[track_caller]
fn assert_completed_as_a_success(receipt: &RuntimeReceipt) {
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    assert!(
        matches!(
            receipt.result(),
            Some(RuntimeResult::ContainedTaskCompleted {
                task_result: TaskOutcome::Success,
                ..
            })
        ),
        "{receipt:?}"
    );
}

/// Runs `run` on its own thread, held at its package admission until `go` is used; `at` hears when
/// it is there. The receipt.
fn run_held(
    host: &RuntimeHost,
    nemu: InstanceId,
    run: &RuntimeRequest,
    at: mpsc::Sender<()>,
    go: mpsc::Receiver<()>,
    connection: u64,
) -> RuntimeReceipt {
    let _armed = host
        .run_at_contained_task_checkpoint_for_test(run.request_id(), nemu, None, move |_| {
            let _ = at.send(());
            let _ = go.recv_timeout(GATE_WAIT);
        })
        .expect("arm the run's package admission");
    process(host, run, connection)
}

// T1: a tool's hold meets a run in flight that ends on its own within the hold's time (its
// deadlines far ahead): the drain waits for it and asks it nothing; the run completes as a success,
// and the hold is taken: Completed, no cause, `drained` `{finished: 1, cancelled: 0}`, the pause
// `released`.
#[test]
fn hold_wait_t1_a_tools_hold_waits_for_a_run_that_ends_in_its_time_and_is_taken() {
    let root = TempDir::new().expect("tempdir");
    let (host, nemu, package) = two_nemu_host(&root, |config| {
        config.with_scheduling_pause_deadlines_for_test(GATE_WAIT)
    });
    let run = direct_run(&package);
    let hold = instance_pause_as(NEMU, HOLD);
    let (at_tx, at_rx) = mpsc::channel::<()>();
    let (go_tx, go_rx) = mpsc::channel::<()>();

    let (ran, held) = thread::scope(|scope| {
        let (host_ref, run_ref) = (&host, &run);
        let running = scope.spawn(move || run_held(host_ref, nemu, run_ref, at_tx, go_rx, 4101));
        at_rx
            .recv_timeout(GATE_WAIT)
            .expect("the run is in flight, held at its package admission");
        let holding = scope.spawn(|| process(&host, &hold, 4102));
        wait_until("the hold's drain reads the run in flight", || {
            host.pause_in_the_way_for_test(NEMU)
                .is_ok_and(|in_the_way| in_the_way == [PauseObstacle::ContainedRun])
        });
        go_tx.send(()).expect("the run goes on");
        (
            running.join().expect("the run's thread"),
            holding.join().expect("the hold's thread"),
        )
    });

    assert_completed_as_a_success(&ran);
    assert_eq!(held.state(), RuntimeReceiptState::Completed, "{held:?}");
    assert!(held.outcome().causes().is_empty(), "quiet: {held:?}");
    let Some(RuntimeResult::SchedulingPaused {
        drained: Some(drained),
        ..
    }) = held.result()
    else {
        panic!("the hold's result with its drain: {held:?}");
    };
    assert_eq!((drained.finished, drained.cancelled), (1, 0), "{held:?}");
    assert_eq!(pause_stage(&host, NEMU), Some(InstancePauseStage::Released));
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// T2: the run outlasts the hold's time (the deadlines already past when the hold starts): the hold
// fails at once `scheduling_pause_drain_incomplete` with `count` 1 and is lifted (the record that set
// it and the record without it), while the run is still in flight and was asked nothing: let go, it
// completes as a success. The instance's gate is open again: it shows no pause.
#[test]
fn hold_wait_t2_a_tools_hold_that_a_run_outlasts_fails_and_the_run_goes_on() {
    let root = TempDir::new().expect("tempdir");
    let (host, nemu, package) = two_nemu_host(&root, |config| {
        config.with_scheduling_pause_deadlines_for_test(Duration::ZERO)
    });
    let run = direct_run(&package);
    let hold = instance_pause_as(NEMU, HOLD);
    let (at_tx, at_rx) = mpsc::channel::<()>();
    let (go_tx, go_rx) = mpsc::channel::<()>();

    let (ran, failed, before, in_flight) = thread::scope(|scope| {
        let (host_ref, run_ref) = (&host, &run);
        let running = scope.spawn(move || run_held(host_ref, nemu, run_ref, at_tx, go_rx, 4201));
        at_rx
            .recv_timeout(GATE_WAIT)
            .expect("the run is in flight, held at its package admission");
        let before = head(&host);
        let failed = process(&host, &hold, 4202);
        let in_flight = host
            .contained_runs_on_for_test(NEMU)
            .expect("the run table");
        go_tx.send(()).expect("the run goes on");
        (
            running.join().expect("the run's thread"),
            failed,
            before,
            in_flight,
        )
    });

    assert_eq!(failed.state(), RuntimeReceiptState::Failed, "{failed:?}");
    let outcome = host
        .failure_outcome_for_test(hold.request_id())
        .expect("the refused requests")
        .expect("the hold's failure");
    assert_eq!(
        outcome.code().as_str(),
        "scheduling_pause_drain_incomplete",
        "{outcome:?}"
    );
    assert_eq!(
        outcome.value("count"),
        Some(&serde_json::json!(1)),
        "{outcome:?}"
    );
    assert_eq!(in_flight, 1, "the run still in flight when the hold failed");
    assert_eq!(pause_stage(&host, NEMU), None, "the hold is lifted");
    let records = pause_records_after(&host, before);
    let [set, lifted] = &records[..] else {
        panic!("the hold's record and its lift's: {records:?}");
    };
    assert!(names_instance(set, NEMU), "{set:?}");
    assert!(!names_instance(lifted, NEMU), "{lifted:?}");
    assert_completed_as_a_success(&ran);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}
