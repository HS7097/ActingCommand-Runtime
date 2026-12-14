// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #511 HOSTDESK-3 (0.12.115; `contracts/emulator-control.md`, "Where the emulator host
//! runs"): a decision to start an emulator that nothing holds or refuses asks the provider to place
//! the emulator host program on the setting's desktop, before the vendor's command line runs, and
//! goes on whatever the placement did; what it did is one record under the instance. Attempts are
//! spaced by `emulator_host.placement_spacing_ms` on the Runtime clock, never counted.
//!
//! Every host here has one instance, emulator-controlled from its start (`x_state`), the
//! configured start of its emulator, internet access, the Runtime's manual clock and a fake
//! provider that answers scripted reads of where the host program runs and scripted placements,
//! recording each placement's request. No commit seam: the start gate of #503 MEM opens at once.

use super::gate_369_s6c::{GATE_WAIT, connectivity, control, stop};
use super::gate_idle1p::{emulator_starts, x_state};
use super::*;
use crate::codes::HostCode;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    EmulatorHostPlace, EmulatorHostPlacement, EmulatorHostPlacementFailure, EmulatorHostSide,
    EmulatorInstanceAction, RuntimePayload,
};
use actingcommand_device::{HostPlacementReport, HostPlacementRequest};
use actingcommand_host_metrics::NetworkConnectivity;
use serde_json::json;

pub(super) const A: &str = "hostdesk3.instance.a";
pub(super) const DEFAULT: &str = "Default";
const BACKGROUND: &str = "background";
/// `emulator_host.placement_spacing_ms`'s default.
pub(super) const SPACING_MS: u64 = 600_000;
/// `emulator_host.placement_wait_ms`'s default.
const WAIT_MS: u64 = 15_000;
/// How far the manual clock moves between a Start and the next Stop of one emulator.
pub(super) const LATER_MS: u64 = 1_000;
/// The codes a placement tells a person by (Workflow #511 HOSTDESK-HELD: a held one's too).
const PLACEMENT_CODES: [HostCode; 7] = [
    HostCode::EmulatorHostStarted,
    HostCode::EmulatorHostReplaced,
    HostCode::EmulatorHostPlacementFailed,
    HostCode::EmulatorHostBreakawayRefused,
    HostCode::EmulatorHostUpdaterRunning,
    HostCode::EmulatorHostPlacementSpaced,
    HostCode::EmulatorHostPlacementHeld,
];

/// No emulator runs and the host program runs on `Default`, the Runtime there too: no danger.
pub(super) fn idle_host() -> EmulatorHostPlacement {
    EmulatorHostPlacement {
        host: EmulatorHostPlace::OnDesktop {
            desktop: DEFAULT.to_owned(),
        },
        emulators: Vec::new(),
        service_duplicated: false,
        runtime_desktop: Some(DEFAULT.to_owned()),
    }
}

/// Emulators on both desktops: a danger state that refuses a person's start.
fn split() -> EmulatorHostPlacement {
    let side = |desktop: &str, index: u16| EmulatorHostSide {
        desktop: desktop.to_owned(),
        instance_indices: vec![index],
        unnumbered: 0,
    };
    EmulatorHostPlacement {
        emulators: vec![side(DEFAULT, 0), side(BACKGROUND, 1)],
        ..idle_host()
    }
}

/// The placements answering `reports` in order.
pub(super) fn placements(reports: Vec<HostPlacementReport>) -> FakeHostPlacementScript {
    Arc::new(std::sync::Mutex::new(FakeHostPlacements {
        reports: VecDeque::from(reports),
        ..FakeHostPlacements::default()
    }))
}

pub(super) fn requests(script: &FakeHostPlacementScript) -> Vec<HostPlacementRequest> {
    script
        .lock()
        .expect("the placement script")
        .requests
        .clone()
}

/// The request of a placement on `Default` (the default setting) with the default bound.
pub(super) fn request(may_attempt: bool) -> HostPlacementRequest {
    HostPlacementRequest {
        target_desktop: DEFAULT.to_owned(),
        wait: Duration::from_millis(WAIT_MS),
        may_attempt,
    }
}

/// A started host of the instance `A` (`instance`, `state`) that names `start_emulator`, on
/// `clock`, whose provider answers the reads `reads` and the placements `script`.
pub(super) fn hostdesk_host(
    root: &TempDir,
    instance: InstanceId,
    state: &Arc<FakeState>,
    clock: &Arc<ManualRuntimeClock>,
    reads: &FakeEmulatorHostScript,
    script: &FakeHostPlacementScript,
) -> RuntimeHost {
    let (connected, _reads) = connectivity(Vec::new(), NetworkConnectivity::Internet);
    RuntimeHost::start(
        config(root)
            .with_runtime_clock(clock.clone())
            .with_emulator_autostart(vec![A.to_owned()])
            .with_network_connectivity_for_test(connected),
        Arc::new(
            FakeProvider::from_entries(vec![(A.to_owned(), instance, Arc::clone(state))])
                .with_emulator_host_script(Arc::clone(reads), Arc::new(AtomicUsize::new(0)))
                .with_host_placements(Arc::clone(script)),
        ),
    )
    .expect("runtime host")
}

/// The `runtime.failed` records of the placements, in ledger order: the instance, the severity
/// and the outcome.
pub(super) fn placement_records(
    host: &RuntimeHost,
) -> Vec<(Option<InstanceId>, EventSeverity, Outcome)> {
    host.query_persisted_events_for_test(EventQuery::default())
        .expect("ledger events")
        .iter()
        .filter_map(|event| match event.payload() {
            EventPayload::Runtime(RuntimePayload::Failed(record))
                if PLACEMENT_CODES
                    .iter()
                    .any(|code| record.outcome().is(*code)) =>
            {
                Some((
                    event.links().instance_id().copied(),
                    event.severity(),
                    record.outcome().clone(),
                ))
            }
            _ => None,
        })
        .collect()
}

// A person's start that nothing refuses asks for the placement once, on the setting's desktop
// (`Default` by default) with the default bound, and goes on although the placement failed: the
// emulator is started, and the failure is one warning under the instance naming its step, the
// desktop and the system's error. A start refused for a danger state asks for no placement.
#[test]
fn hostdesk3_a_persons_start_goes_on_whatever_the_placement_did_and_a_refused_one_places_nothing() {
    let root = TempDir::new().expect("tempdir");
    let a = instance_id();
    let a_state = x_state();
    let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
    let reads = Arc::new(std::sync::Mutex::new(VecDeque::from([idle_host()])));
    let script = placements(vec![HostPlacementReport::Failed {
        failure: EmulatorHostPlacementFailure::StartFailed,
        os_error: Some(2),
        process_id: None,
        replaced: Some(10),
    }]);
    let host = hostdesk_host(&root, a, &a_state, &clock, &reads, &script);
    stop(&host, A, 7_001);
    assert!(requests(&script).is_empty(), "a stop places nothing");

    let started = control(&host, A, EmulatorInstanceAction::Start, 7_002);
    assert_eq!(
        started.state(),
        RuntimeReceiptState::Completed,
        "{started:?}"
    );
    assert_eq!(emulator_starts(&a_state), 1);
    assert_eq!(requests(&script), vec![request(true)]);
    let records = placement_records(&host);
    let [(instance, severity, outcome)] = &records[..] else {
        panic!("one placement record: {records:?}");
    };
    assert!(
        outcome.is(HostCode::EmulatorHostPlacementFailed),
        "{outcome:?}"
    );
    assert_eq!((*instance, *severity), (Some(a), EventSeverity::Warning));
    assert_eq!(outcome.value("alias"), Some(&json!(A)));
    assert_eq!(outcome.value("desktop"), Some(&json!(DEFAULT)));
    assert_eq!(
        outcome.value("placement_failure"),
        Some(&json!("start_failed"))
    );
    assert_eq!(outcome.value("os_error"), Some(&json!(2)));
    assert_eq!(outcome.value("replaced_pid"), Some(&json!(10)));

    clock.advance(LATER_MS);
    stop(&host, A, 7_003);
    *reads.lock().expect("the read script") = VecDeque::from([split()]);
    let refused = control(&host, A, EmulatorInstanceAction::Start, 7_004);
    assert_eq!(refused.state(), RuntimeReceiptState::Denied, "{refused:?}");
    assert_eq!(requests(&script).len(), 1, "a refused start places nothing");
    assert_eq!(emulator_starts(&a_state), 1);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// An automatic start asks for the placement once its start gate opened and goes on when the
// Runtime's job refused the host program a start outside it: the emulator is started, and the
// refusal is a warning under the instance and a report line of the configured start.
#[test]
fn hostdesk3_an_automatic_start_goes_on_after_a_refused_breakaway_and_reports_it() {
    let root = TempDir::new().expect("tempdir");
    let a = instance_id();
    let a_state = x_state();
    let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
    let reads = Arc::new(std::sync::Mutex::new(VecDeque::from([idle_host()])));
    let script = placements(vec![HostPlacementReport::BreakawayRefused {
        replaced: None,
        os_error: Some(5),
    }]);
    let host = hostdesk_host(&root, a, &a_state, &clock, &reads, &script);
    stop(&host, A, 7_011);

    assert_eq!(host.enqueue_emulator_autostart().expect("enqueue"), 1);
    let lines = host
        .emulator_autostart_reports()
        .await_lines_for_test(
            |lines| {
                lines
                    .iter()
                    .any(|line| line.is(HostCode::EmulatorAutostartStarted))
            },
            GATE_WAIT,
        )
        .expect("the configured start's lines");
    let refused = lines
        .iter()
        .find(|line| line.is(HostCode::EmulatorHostBreakawayRefused))
        .expect("the refusal's report line");
    assert_eq!(refused.value("alias"), Some(&json!(A)));
    assert_eq!(refused.value("os_error"), Some(&json!(5)));
    assert_eq!(emulator_starts(&a_state), 1);
    assert_eq!(requests(&script), vec![request(true)]);
    let records = placement_records(&host);
    let [(instance, severity, outcome)] = &records[..] else {
        panic!("one placement record: {records:?}");
    };
    assert!(
        outcome.is(HostCode::EmulatorHostBreakawayRefused),
        "{outcome:?}"
    );
    assert_eq!((*instance, *severity), (Some(a), EventSeverity::Warning));
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// Two attempts are spaced by time, not counted: after a replacement (an attempt, told with the
// processes ended and started, the helpers ended and the time it took), a start 1 s later may not
// attempt and is told `emulator_host_placement_spaced` with what is left of the spacing; a spaced
// placement is no attempt, so once the spacing has passed since the replacement the next start may
// attempt again (nothing done then: no record; HOSTDESK-HELD: the script answers in place).
#[test]
fn hostdesk3_placement_attempts_are_spaced_by_the_runtime_clock_not_counted() {
    let root = TempDir::new().expect("tempdir");
    let a = instance_id();
    let a_state = x_state();
    let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
    let reads = Arc::new(std::sync::Mutex::new(VecDeque::from([idle_host()])));
    let script = placements(vec![
        HostPlacementReport::Replaced {
            process_id: 1_000,
            replaced: 10,
            helpers_ended: 1,
            helpers_left: 0,
            elapsed: Duration::from_millis(2_000),
        },
        HostPlacementReport::Spaced,
    ]);
    let host = hostdesk_host(&root, a, &a_state, &clock, &reads, &script);
    stop(&host, A, 7_021);

    let attempted_at = clock.monotonic_ms();
    let first = control(&host, A, EmulatorInstanceAction::Start, 7_022);
    assert_eq!(first.state(), RuntimeReceiptState::Completed, "{first:?}");
    clock.advance(LATER_MS);
    stop(&host, A, 7_023);
    let spaced_at = clock.monotonic_ms();
    let second = control(&host, A, EmulatorInstanceAction::Start, 7_024);
    assert_eq!(second.state(), RuntimeReceiptState::Completed, "{second:?}");
    clock.advance(SPACING_MS);
    stop(&host, A, 7_025);
    let third = control(&host, A, EmulatorInstanceAction::Start, 7_026);
    assert_eq!(third.state(), RuntimeReceiptState::Completed, "{third:?}");
    assert_eq!(emulator_starts(&a_state), 3);
    assert_eq!(
        requests(&script),
        vec![request(true), request(false), request(true)]
    );

    let records = placement_records(&host);
    let [
        (replaced_instance, replaced_severity, replaced),
        (spaced_instance, spaced_severity, spaced),
    ] = &records[..]
    else {
        panic!("a replacement and a spaced record: {records:?}");
    };
    assert!(replaced.is(HostCode::EmulatorHostReplaced), "{replaced:?}");
    assert_eq!(
        (*replaced_instance, *replaced_severity),
        (Some(a), EventSeverity::Info)
    );
    assert_eq!(replaced.value("desktop"), Some(&json!(DEFAULT)));
    assert_eq!(replaced.value("pid"), Some(&json!(1_000)));
    assert_eq!(replaced.value("replaced_pid"), Some(&json!(10)));
    assert_eq!(replaced.value("count"), Some(&json!(1)));
    assert_eq!(replaced.value("remaining_count"), Some(&json!(0)));
    assert_eq!(replaced.value("elapsed_ms"), Some(&json!(2_000)));
    assert!(
        spaced.is(HostCode::EmulatorHostPlacementSpaced),
        "{spaced:?}"
    );
    assert_eq!(
        (*spaced_instance, *spaced_severity),
        (Some(a), EventSeverity::Info)
    );
    assert_eq!(
        spaced.value("retry_after_ms"),
        Some(&json!(attempted_at + SPACING_MS - spaced_at))
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}
