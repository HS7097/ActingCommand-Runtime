// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #511 HOSTDESK-HELD (`contracts/emulator-control.md`, "Where the emulator host runs",
//! "Emulator watch"): a placement that the process table held is told, once per word within
//! `emulator_host.placement_spacing_ms`, as `emulator_host_placement_held` under the instance; one
//! with nothing to do is told nothing and clears that memory. And the emulator watch reads every
//! instance before it requests any restart, so the first start it requests does not place the
//! emulator host program while the poll's own reads run.
//!
//! On HOSTDESK-3's host (`gate_511_hostdesk3`: scripted reads of where the host program runs and
//! scripted placements, the manual clock) and HOSTDESK-4's two instances (`gate_511_hostdesk4`),
//! with the watch on. Neutral names; nothing of this machine is read, started or ended.

use super::emulator_controller::{FAKE_EMULATOR_PORT, running_state, stopped_state};
use super::gate_369_s6c::{GATE_WAIT, control, stop};
use super::gate_511_hostdesk3::{
    A, DEFAULT, LATER_MS, SPACING_MS, hostdesk_host, idle_host, placement_records, placements,
    request, requests,
};
use super::gate_511_hostdesk4::{B, two_instance_host};
use super::gate_idle1p::{emulator_starts, x_state};
use super::instance_workers::phases;
use super::*;
use crate::codes::HostCode;
use actingcommand_contract::{
    EmulatorHostPlacementHold, EmulatorInstanceAction, RuntimeLifecyclePhase,
};
use actingcommand_device::HostPlacementReport;
use serde_json::json;

const START: EmulatorInstanceAction = EmulatorInstanceAction::Start;
const BACKGROUND: &str = "background";
/// The image names a held placement's listing names.
const HOST_IMAGE: &str = "host-program.exe";
const BUSY_IMAGE: &str = "vendor-tool.exe";
/// `emulator_control.watch_interval_ms`'s default.
const WATCH_INTERVAL_MS: u64 = 60_000;
/// The watch's codes of a changed reading and of a requested restart.
const STATE_CHANGED: &str = "emulator_watch_state_changed";
const QUEUED: &str = "emulator_autostart_queued";

/// A placement the busy vendor tool held, beside the host program on `background`.
fn held_by_busy() -> HostPlacementReport {
    HostPlacementReport::Held {
        hold: EmulatorHostPlacementHold::BusyProcess,
        host_desktop: Some(BACKGROUND.to_owned()),
        running: vec![HOST_IMAGE.to_owned(), BUSY_IMAGE.to_owned()],
    }
}

/// The watch's changed readings and requested restarts, in ledger order: each one's code and
/// instance.
fn watch_steps(host: &RuntimeHost) -> Vec<(String, Option<InstanceId>)> {
    let events = host
        .query_persisted_events_for_test(EventQuery::default())
        .expect("ledger events");
    phases(&events)
        .into_iter()
        .filter_map(|(event, phase)| match phase {
            RuntimeLifecyclePhase::DeviceStateObserved { outcome }
                if [STATE_CHANGED, QUEUED].contains(&outcome.code().as_str()) =>
            {
                Some((
                    outcome.code().as_str().to_owned(),
                    event.links().instance_id().copied(),
                ))
            }
            _ => None,
        })
        .collect()
}

// Five person's starts, each answered by the script: held by the busy vendor tool, the same 1 s
// later, the same once the spacing has passed since the first, in place 1 s later, and held again
// 1 s after that. Every start goes on and asks for an attempt (a held placement is no attempt).
// The first hold is one warning under the instance naming the target, the word, where the host
// program runs and the images listed; the second, within the spacing, tells nothing; the third,
// past it, is a second warning; in place tells nothing and clears the memory, so the fifth is a
// third warning.
#[test]
fn hostdesk_held_a_held_placement_is_one_warning_per_word_within_the_spacing() {
    let root = TempDir::new().expect("tempdir");
    let a = instance_id();
    let a_state = x_state();
    let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
    let reads = Arc::new(std::sync::Mutex::new(VecDeque::from([idle_host()])));
    let script = placements(vec![
        held_by_busy(),
        held_by_busy(),
        held_by_busy(),
        HostPlacementReport::InPlace,
        held_by_busy(),
    ]);
    let host = hostdesk_host(&root, a, &a_state, &clock, &reads, &script);
    let mut told = Vec::new();
    for (start, later_ms) in [0, LATER_MS, SPACING_MS, LATER_MS, LATER_MS]
        .into_iter()
        .enumerate()
    {
        clock.advance(later_ms);
        let connection = 7_951 + 2 * u64::try_from(start).expect("a start's number");
        stop(&host, A, connection);
        let started = control(&host, A, START, connection + 1);
        assert_eq!(
            started.state(),
            RuntimeReceiptState::Completed,
            "start {start}: {started:?}"
        );
        told.push(placement_records(&host).len());
    }
    assert_eq!(told, vec![1, 1, 2, 2, 3]);
    assert_eq!(emulator_starts(&a_state), 5);
    assert_eq!(requests(&script), vec![request(true); 5]);
    for (instance, severity, held) in &placement_records(&host) {
        assert!(held.is(HostCode::EmulatorHostPlacementHeld), "{held:?}");
        assert_eq!((*instance, *severity), (Some(a), EventSeverity::Warning));
        assert_eq!(held.value("alias"), Some(&json!(A)));
        assert_eq!(held.value("desktop"), Some(&json!(DEFAULT)));
        assert_eq!(held.value("placement_hold"), Some(&json!("busy_process")));
        assert_eq!(held.value("host_desktop"), Some(&json!(BACKGROUND)));
        assert_eq!(
            held.value("running_images"),
            Some(&json!([HOST_IMAGE, BUSY_IMAGE]))
        );
    }
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// The production shape: two instances, both configured to start and found stopped by the watch's
// first poll. The poll reads both before it requests either restart: the ledger order (every
// changed reading before every request) is what pins that, and would be reading, request, reading,
// request with the reads made one instance at a time. Both restarts are requested, placed (in
// place, by the script; the wait for a busy process is not in this shape) and started. The status
// reads under way at each placement are counted too, but the fake's reads end at once, so that
// count is no evidence of the order: it is only recorded here.
#[test]
fn hostdesk_held_the_watch_reads_every_instance_before_a_restart_places_the_host_program() {
    let root = TempDir::new().expect("tempdir");
    let (a, b) = (instance_id(), instance_id());
    let (a_state, b_state) = (x_state(), x_state());
    let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
    let reads = Arc::new(std::sync::Mutex::new(VecDeque::from([idle_host()])));
    let script = placements(Vec::new());
    let host = two_instance_host(
        &root,
        [(A, a, &a_state), (B, b, &b_state)],
        &clock,
        &reads,
        &script,
    );
    // Each emulator reads stopped at the poll, and once more on its claim's key before its Start;
    // a read after its Start finds it running.
    for state in [&a_state, &b_state] {
        state.emulator.script_read(stopped_state());
        state.emulator.script_read(stopped_state());
        state
            .emulator
            .script_read(running_state(FAKE_EMULATOR_PORT));
    }

    host.start_emulator_watch().expect("the watch starts");
    clock.advance(WATCH_INTERVAL_MS);
    host.await_emulator_watch_polls_for_test(1, GATE_WAIT)
        .expect("the first poll");
    host.emulator_autostart_reports()
        .await_lines_for_test(
            |lines| {
                lines
                    .iter()
                    .filter(|line| line.is(HostCode::EmulatorAutostartStarted))
                    .count()
                    == 2
            },
            GATE_WAIT,
        )
        .expect("both restarts started");
    assert_eq!(emulator_starts(&a_state), 1);
    assert_eq!(emulator_starts(&b_state), 1);
    let (placed, in_flight) = {
        let script = script.lock().expect("the placement script");
        (script.requests.len(), script.in_flight_at_placement.clone())
    };
    assert_eq!(placed, 2);
    // Not the check of the order (the fake's status reads end at once, so this holds whatever the
    // order): only that no read was counted under way at either placement.
    assert_eq!(
        in_flight,
        vec![0, 0],
        "status reads under way at each placement"
    );

    // The check of the order: every changed reading comes before every request in the ledger.
    let steps = watch_steps(&host);
    let codes = steps
        .iter()
        .map(|(code, _)| code.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        codes,
        [STATE_CHANGED, STATE_CHANGED, QUEUED, QUEUED],
        "every reading before any request: {steps:?}"
    );
    for code in [STATE_CHANGED, QUEUED] {
        let instances = steps
            .iter()
            .filter(|(step, _)| step == code)
            .map(|(_, instance)| *instance)
            .collect::<Vec<_>>();
        assert!(
            instances.contains(&Some(a)) && instances.contains(&Some(b)),
            "{code}: {steps:?}"
        );
    }
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}
