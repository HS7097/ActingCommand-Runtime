// SPDX-License-Identifier: AGPL-3.0-only

// The console's live view and the run on its device (since 0.12.198; `runtime-client` 45;
// contracts/live-view.md, "The words of a view"; contracts/live-view-surface.md, "Layout v1"), on
// gate_live_view_s2's host: a fake device and the Runtime's manual clock, the console's side read
// through the surface crate's reader.
// - live_run_a: while a run holds the device its view is `following_work` with `until_unix_ms`, the
//   run's host deadline as its own answer names it, in the status and in the surface's header, the
//   same after the clock moved on; idle, before the run and after it, the view says no time.
// - live_run_b: a slot with a run's frame names the run and the frame as the ledger's records link
//   them; one with an observation's frame names that frame and no run.
// No test reads the wall clock or sleeps: the run waits in its first capture until the test lets it
// go, and `GATE_WAIT` only bounds a broken run. Once the run began or ended, or the clock moved, a
// test waits, within a bound, until the view's writer is done with what it began before
// (`gate_live_view_s2::writer_served`).

use super::gate_live_view_s2::{
    ALIAS, configured_state, connection, header_of, latest_frame, lone_host, longest_lease,
    manual_clock, observe, open_of, reader_of, run_task, status_of, succeeded, writer_served,
};
use super::*;
use actingcommand_contract::LiveViewState;
use actingcommand_live_view_surface::ViewState as SurfaceState;

const GATE_WAIT: Duration = Duration::from_secs(30);

#[test]
fn live_run_a_a_view_that_follows_a_run_says_the_runs_host_deadline() {
    let root = TempDir::new().expect("tempdir");
    let clock = manual_clock();
    let state = configured_state();
    let host = lone_host(&root, &clock, Arc::clone(&state));
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let (console, runner) = (connection(4_401), connection(4_411));
    observe(&host, &ids, console, ALIAS);
    let opened = open_of(&host, &ids, console, ALIAS, longest_lease());
    let reader = reader_of(&opened);
    let idle = status_of(&host, &ids, console, opened.view_id);
    assert_eq!(
        (idle.state, idle.until_unix_ms),
        (LiveViewState::Paused, None)
    );

    let (entered_tx, entered) = mpsc::channel();
    let (proceed_tx, proceed) = mpsc::channel::<()>();
    *state.capture_hook.lock().expect("capture hook") = Some(Box::new(move || {
        let _ = entered_tx.send(());
        let _ = proceed.recv_timeout(GATE_WAIT);
    }));
    let (receipt, seen) = thread::scope(|scope| {
        let run = scope.spawn(|| run_task(&host, &ids, &root, runner, "followed").1);
        entered
            .recv_timeout(GATE_WAIT)
            .expect("the run takes its first frame");
        // Less than any bound of the package's one step.
        let seen = [0, 10].map(|step| {
            clock.advance(step);
            writer_served(&clock, opened.view_id);
            (
                status_of(&host, &ids, console, opened.view_id),
                header_of(&reader).status.state,
            )
        });
        proceed_tx.send(()).expect("the run goes on");
        (run.join().expect("the run's thread"), seen)
    });
    assert!(succeeded(&receipt), "{receipt:?}");
    let Some(RuntimeResult::ContainedTaskCompleted {
        response_deadline_monotonic_ms: Some(deadline),
        ..
    }) = receipt.result()
    else {
        panic!("the run's deadline: {receipt:?}");
    };
    // The manual clocks started at `POLICY_NOW_UNIX_MS` and 0 and move together.
    let until = Some(POLICY_NOW_UNIX_MS + deadline);
    for (status, shown) in seen {
        assert_eq!(
            (status.state, status.pause, status.until_unix_ms),
            (LiveViewState::FollowingWork, None, until)
        );
        assert_eq!(
            shown,
            SurfaceState::FollowingWork {
                until_unix_ms: until
            }
        );
    }

    writer_served(&clock, opened.view_id);
    let after = status_of(&host, &ids, console, opened.view_id);
    assert_eq!(
        (after.state, after.until_unix_ms),
        (LiveViewState::Paused, None)
    );
    host.close().expect("close host");
}

#[test]
fn live_run_b_a_slot_names_the_run_and_the_frame_the_ledger_holds() {
    let root = TempDir::new().expect("tempdir");
    let clock = manual_clock();
    let host = lone_host(&root, &clock, configured_state());
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let console = connection(4_402);
    observe(&host, &ids, console, ALIAS);
    let opened = open_of(&host, &ids, console, ALIAS, longest_lease());
    let reader = reader_of(&opened);

    let (_, receipt) = run_task(&host, &ids, &root, console, "named");
    let Some(RuntimeResult::ContainedTaskCompleted { run_id, .. }) = receipt.result() else {
        panic!("a completed run: {receipt:?}");
    };
    status_of(&host, &ids, console, opened.view_id);
    let of_the_run = latest_frame(&reader);
    assert_eq!(of_the_run.meta.run_id, Some(*run_id));
    let frame_id = of_the_run.meta.frame_id.expect("the frame's identity");
    let recorded = |frame_id| {
        host.query_persisted_events_for_test(EventQuery {
            event_type: Some(EventType::CaptureCompleted),
            frame_id: Some(frame_id),
            ..EventQuery::default()
        })
        .expect("the frame's records")
        .iter()
        .map(|event| event.links().run_id().copied())
        .collect::<Vec<_>>()
    };
    assert_eq!(recorded(frame_id), [Some(*run_id)]);

    // Past the cap's interval the gate is open again, and an observation takes the next frame.
    clock.advance(1_000);
    writer_served(&clock, opened.view_id);
    status_of(&host, &ids, console, opened.view_id);
    observe(&host, &ids, console, ALIAS);
    status_of(&host, &ids, console, opened.view_id);
    let observed = latest_frame(&reader);
    assert!(observed.frame_seq > of_the_run.frame_seq);
    assert_eq!(observed.meta.run_id, None);
    let observed_id = observed.meta.frame_id.expect("the frame's identity");
    assert_ne!(observed_id, frame_id);
    assert_eq!(recorded(observed_id), [None]);
    host.close().expect("close host");
}
