// SPDX-License-Identifier: AGPL-3.0-only

//! #411 A35 (slice A35-S2; design `rd-1021/train-0129/a35-design.md` §2.1, §3, §4.3, §5.1 S2 T1
//! to T6, with decision Q8 of 2026-10-21: the colour-digest distance of #411 B12 is the one
//! frame-change measure): after a return-home rung failure whose ladder class
//! `recovery_ladder.busy.screen.classes` lists, the ladder probes the screen with read-only
//! frames. Two consecutive frames are unchanged when their frame-change measure
//! (`contracts/color-digest.md`, "Frame change") is at most `busy.screen.change_max_milli`. A
//! settled screen is climbed past at once, as before. A changing one is recorded `failed` with
//! `recovery_rung_screen_changing`; the ladder holds `busy.screen.recheck_ms` and probes again,
//! runs the return-home rung again once the screen has settled, and at `busy.screen.max_wait_ms`
//! does what `busy.screen.on_exhausted` says. A probe that cannot capture climbs on as before,
//! its capture failure recorded. #411 A56 (P10): a recheck whose last probe frame shows a page
//! of the return-home package's entry runs that package again though the screen still changes.
//! LADDER-ANY (the coordinator's ruling of 12-10): so does one whose frame shows a page of a
//! return-home package whose `entry_page` is `any`, the production shape, by the pages its run
//! recognises at its entry (every page of the package); a step plan whose first step starts from
//! `any` is still not compared, nor is a first probe, and the time held still counts from the
//! climb's first verdict across reruns.
//!
//! The fixture is the ladder fixture's policy run (`ladder_setup`) on a manual Runtime clock
//! that only the test and the kernel's waits move: a hold ends only when the test moves the
//! clock past it. Its packages recognise neither the fake's unknown frame nor its second row, so
//! the scheduled run and the return-home run fail `contained_task_page_unknown` (class
//! `pack_logic_mismatch`, the default listed class). The screen "moves" through a scripted
//! second row of the 16x9 frame (outside every page and guard region) that alternates between
//! black and a colour from capture to capture. This is A35's aspect (a still-moving screen the
//! return-home package does not know, escalated to an application stop), which no earlier test
//! scripted: `gate_387_d1c` and the `instance_workers` fixtures only ever show a still screen.

use super::gate_387_d1c::ladder_manifest;
use super::gate_480_pg2b::hold_next_rung_step;
use super::instance_workers::{
    admit_ladder_run, all_events, ladder_end_code, ladder_finished, ladder_setup,
    ladder_setup_with_packages, phases, wait_for_ladder_end, wait_until,
};
use super::*;
use crate::codes::HostCode;
use actingcommand_contract::outcome::{Category, Outcome};
use actingcommand_contract::{
    RecoveryLadderOutcome, RecoveryRung, RecoveryRungOutcome, RuntimeLifecyclePhase, RuntimePayload,
};
use serde_json::{Value, json};

/// Test plan v2.2 §2.1 guard 3: the one bound of a cross-thread wait in this file.
const GATE_WAIT: Duration = Duration::from_secs(120);
/// Non-default values of the settle gate, each the configuration's (design §3).
const POLL_MS: u64 = 100;
const PROBE_FRAMES: u64 = 3;
const PROBE_INTERVAL_MS: u64 = 500;
pub(super) const RECHECK_MS: u64 = 40_000;
const MAX_WAIT_MS: u64 = 100_000;
/// The code of the return-home run's failure on the fake's unknown frame.
const PAGE_UNKNOWN: &str = "contained_task_page_unknown";
/// The fake's frame is 16 pixels wide (`physical_task_extent`): its second row starts here. The
/// frame-change grid of a 16x9 frame has one cell per pixel (`contracts/color-digest.md`).
const SECOND_ROW: usize = 16;
const FRAME_CELLS: u64 = 16 * 9;
/// A moving screen: eight cells alternate between black and white (31 quantized levels per
/// channel), a change of `1000 * 8 * 93 / 144` milli between two consecutive frames, well above
/// the default threshold (1500).
const MOVING: Movement = Movement {
    cells: 8,
    colour: [248, 248, 248],
};
const MOVING_MILLI: u64 = 1000 * 8 * 3 * (248 / 8) / FRAME_CELLS;
/// A screen whose consecutive frames change by exactly `BOUNDARY_MILLI`: four cells alternate
/// between black and red 216 (27 quantized levels), `1000 * 4 * 27 / 144` = 750 milli.
const BOUNDARY: Movement = Movement {
    cells: 4,
    colour: [216, 0, 0],
};
const BOUNDARY_MILLI: u64 = 1000 * 4 * (216 / 8) / FRAME_CELLS;

/// Scripted movement of the fake's frame: `cells` pixels of its second row show `colour` on
/// every odd capture and stay black on every even one, while the movement is on.
#[derive(Clone, Copy)]
struct Movement {
    cells: usize,
    colour: [u8; 3],
}

struct SettleLadder {
    root: TempDir,
    host: RuntimeHost,
    state: Arc<FakeState>,
    clock: Arc<ManualRuntimeClock>,
    /// While true, the frames move as scripted.
    moving: Arc<AtomicBool>,
}

/// The settle gate's configuration of these rows: the test values above, every other member
/// (the classes, the threshold, `on_exhausted`) from the defaults file unless a row sets it.
pub(super) fn screen_config() -> Value {
    json!({
        "probe_frames": PROBE_FRAMES,
        "probe_interval_ms": PROBE_INTERVAL_MS,
        "recheck_ms": RECHECK_MS,
        "max_wait_ms": MAX_WAIT_MS,
    })
}

/// The fixture with `recovery_ladder.busy.screen` set to `screen` and the frames moving by
/// `movement` (still when `None`): the scheduled run has failed and its ladder climbs; its
/// return-home run fails `contained_task_page_unknown`.
fn settle_ladder(screen: Value, movement: Option<Movement>) -> SettleLadder {
    settle_ladder_with(screen, movement, None)
}

/// `settle_ladder` whose ladder's return-home rung runs `return_home` when given (#411 A56), the
/// fixture's return-home package otherwise.
fn settle_ladder_with(
    screen: Value,
    movement: Option<Movement>,
    return_home: Option<&[u8]>,
) -> SettleLadder {
    let scheduled = neutral_contained_task_package(true);
    settle_ladder_from(
        screen,
        movement,
        return_home.map(|return_home| (scheduled.as_slice(), return_home)),
        |_| {},
    )
}

/// LADDER-ANY: `settle_ladder_with` whose scheduled package and return-home package are
/// `packages` when given (the fixture's otherwise), and whose fake `show` sets up right before the
/// scheduled run, over the unknown frame the fixture shows from there on.
fn settle_ladder_from(
    screen: Value,
    movement: Option<Movement>,
    packages: Option<(&[u8], &[u8])>,
    show: impl FnOnce(&FakeState),
) -> SettleLadder {
    let root = TempDir::new().expect("tempdir");
    let (host_config, request) = match packages {
        Some((scheduled, return_home)) => {
            ladder_setup_with_packages(root.path(), scheduled, return_home)
        }
        None => ladder_setup(root.path()),
    };
    let state = Arc::new(FakeState::default());
    state.physical_task_geometry.store(true, Ordering::Release);
    let moving = Arc::new(AtomicBool::new(movement.is_some()));
    if let Some(Movement { cells, colour }) = movement {
        let moving = Arc::clone(&moving);
        *state.pixel_script.lock().expect("pixel script") = Some(Arc::new(
            move |capture: usize, _inputs: usize| -> Vec<(usize, [u8; 3])> {
                if !moving.load(Ordering::Acquire) || capture.is_multiple_of(2) {
                    return Vec::new();
                }
                (SECOND_ROW..SECOND_ROW + cells)
                    .map(|index| (index, colour))
                    .collect()
            },
        ));
    }
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let host = RuntimeHost::start(
        host_config
            .with_runtime_clock(clock.clone())
            .with_config_manifest(ladder_manifest(
                json!({ "busy": { "poll_ms": POLL_MS, "screen": screen } }),
            )),
        Arc::new(FakeProvider::one(
            POLICY_INSTANCE_ALIAS,
            instance_id(),
            Arc::clone(&state),
        )),
    )
    .expect("physical runtime host");
    let context = admit_ladder_run(&host, &request);
    state.unknown_capture.store(true, Ordering::Release);
    show(state.as_ref());
    let failed = host
        .run_scheduled_contained_task(&context, &request)
        .expect_err("the scheduled run fails");
    assert!(!failed.is_fatal(), "{}", failed.code());
    SettleLadder {
        root,
        host,
        state,
        clock,
        moving,
    }
}

/// One `recovery_rung_finished` record: its record, rung, result, run and outcome.
struct RungRecord<'a> {
    event: &'a PersistedEvent,
    rung: RecoveryRung,
    rung_result: RecoveryRungOutcome,
    run_id: Option<RunId>,
    outcome: Option<Outcome>,
}

fn rung_records(events: &[PersistedEvent]) -> Vec<RungRecord<'_>> {
    phases(events)
        .into_iter()
        .filter_map(|(event, phase)| match phase {
            RuntimeLifecyclePhase::RecoveryRungFinished {
                rung,
                rung_result,
                run_id,
                outcome,
                ..
            } => Some(RungRecord {
                event,
                rung,
                rung_result,
                run_id,
                outcome,
            }),
            _ => None,
        })
        .collect()
}

fn code_of<'r>(record: &'r RungRecord<'_>) -> Option<&'r str> {
    record
        .outcome
        .as_ref()
        .map(|outcome| outcome.code().as_str())
}

fn is_changing(record: &RungRecord<'_>) -> bool {
    code_of(record) == Some(HostCode::RecoveryRungScreenChanging.as_str())
}

fn changing_records(events: &[PersistedEvent]) -> usize {
    rung_records(events)
        .iter()
        .filter(|record| is_changing(record))
        .count()
}

fn value(outcome: &Outcome, key: &str) -> Value {
    outcome.value(key).cloned().unwrap_or(Value::Null)
}

fn millis(outcome: &Outcome, key: &str) -> u64 {
    value(outcome, key)
        .as_u64()
        .unwrap_or_else(|| panic!("{key} in {outcome:?}"))
}

fn first_cause(outcome: &Outcome) -> Option<&str> {
    outcome
        .causes()
        .first()
        .map(|link| link.outcome().code().as_str())
}

/// The records of the ladder's settle probes of `event_type`: capture records under the ladder's
/// causation id (its `recovery_ladder_started` record's) that belong to no run, so neither to a
/// rung's package run nor to the scheduled run.
fn probe_records(events: &[PersistedEvent], event_type: EventType) -> Vec<&PersistedEvent> {
    let ladder = phases(events)
        .into_iter()
        .find_map(|(event, phase)| match phase {
            RuntimeLifecyclePhase::RecoveryLadderStarted { .. } => event.links().causation_id(),
            _ => None,
        });
    events
        .iter()
        .filter(|event| {
            ladder.is_some()
                && event.event_type() == event_type
                && event.links().causation_id() == ladder
                && event.links().run_id().is_none()
        })
        .collect()
}

/// The application commands the fake received (the application restart rung's stop is one).
fn application_commands(state: &FakeState) -> usize {
    state.application_count.load(Ordering::Acquire)
}

/// Waits until `ready` holds for the host's records.
fn wait_for(host: &RuntimeHost, what: &str, ready: impl Fn(&[PersistedEvent]) -> bool) {
    wait_until(what, || ready(&all_events(host)));
}

/// Closes `host` while its ladder holds, on a thread of its own, waiting at most `GATE_WAIT`: the
/// hold makes its holding check at every poll, so the shutdown ends it at the next one and the
/// close returns.
pub(super) fn close_while_holding(host: RuntimeHost) {
    let (closed_tx, closed_rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = closed_tx.send(host.close());
    });
    closed_rx
        .recv_timeout(GATE_WAIT)
        .expect("the close returns at the hold's next poll")
        .expect("close host");
}

/// T1 (design §2.1 A35-a "changing", §4.3 table row 3, §5.3): the return-home run fails
/// `contained_task_page_unknown` while the probe frames differ. The rung is recorded `failed`
/// with `recovery_rung_screen_changing` (info; caused by the page-unknown code; the frames
/// probed, the largest change between two consecutive ones, the time held since the first
/// "changing" verdict (0), the configured limit and the wait before the next probe), and no
/// application stop is issued while the screen changes. Once the scripted frames are identical
/// (the screen has settled on home), the return-home rung runs again after the hold and
/// recovers: two return-home records at least `screen.recheck_ms` apart on the Runtime clock,
/// `rungs_tried` 1, no application stop.
#[test]
fn a35_t1_a_changing_screen_holds_the_ladder_and_return_home_runs_again_once_it_settles() {
    let ladder = settle_ladder(screen_config(), Some(MOVING));
    wait_for(&ladder.host, "the screen-changing record", |events| {
        !rung_records(events).is_empty()
    });
    let events = all_events(&ladder.host);
    let records = rung_records(&events);
    let [record] = records.as_slice() else {
        panic!("one rung record so far");
    };
    assert_eq!(
        (record.rung, record.rung_result, code_of(record)),
        (
            RecoveryRung::ReturnHome,
            RecoveryRungOutcome::Failed,
            Some(HostCode::RecoveryRungScreenChanging.as_str())
        ),
        "a changing screen holds the ladder"
    );
    let outcome = record
        .outcome
        .as_ref()
        .expect("the changing rung's outcome");
    assert_eq!(outcome.category(), Category::Info);
    assert_eq!(record.event.severity(), EventSeverity::Info);
    assert_eq!(first_cause(outcome), Some(PAGE_UNKNOWN));
    assert_eq!(
        (
            value(outcome, "count"),
            value(outcome, "score_milli"),
            value(outcome, "held_ms"),
            value(outcome, "limit_ms"),
            value(outcome, "retry_after_ms"),
        ),
        (
            json!(PROBE_FRAMES),
            json!(MOVING_MILLI),
            json!(0),
            json!(MAX_WAIT_MS),
            json!(RECHECK_MS)
        )
    );
    assert!(
        ladder_finished(&events).is_none(),
        "the ladder holds the instance"
    );
    assert_eq!(
        application_commands(&ladder.state),
        0,
        "no application stop while the screen changes"
    );

    // The activity ended: the screen stops moving on home, and the return-home package's tap
    // leads to its target page.
    ladder.moving.store(false, Ordering::Release);
    ladder.state.unknown_capture.store(false, Ordering::Release);
    ladder
        .state
        .transition_capture_after_input
        .store(true, Ordering::Release);
    ladder.clock.advance(RECHECK_MS);
    wait_for_ladder_end(&ladder.host, POLICY_INSTANCE_ALIAS);

    let events = all_events(&ladder.host);
    let records = rung_records(&events);
    let [changing, recovered] = records.as_slice() else {
        panic!(
            "two rung records: {:?}",
            records
                .iter()
                .map(|record| (record.rung, record.rung_result, code_of(record)))
                .collect::<Vec<_>>()
        );
    };
    assert!(is_changing(changing));
    assert_eq!(
        (recovered.rung, recovered.rung_result),
        (RecoveryRung::ReturnHome, RecoveryRungOutcome::Recovered),
        "the return-home rung ran again and recovered"
    );
    assert!(recovered.run_id.is_some(), "a run of its own");
    assert!(
        recovered.event.timestamp_unix_ms() - changing.event.timestamp_unix_ms() >= RECHECK_MS,
        "the rerun came after the hold"
    );
    let (_, ladder_result, rungs_tried) = ladder_finished(&events).expect("the ladder's end");
    assert_eq!(
        (ladder_result, rungs_tried),
        (RecoveryLadderOutcome::Recovered, 1)
    );
    assert_eq!(
        probe_records(&events, EventType::CaptureCompleted).len() as u64,
        2 * PROBE_FRAMES,
        "a probe before the hold and one after it"
    );
    assert_eq!(
        application_commands(&ladder.state),
        0,
        "no application stop"
    );
    assert!(ladder.host.fatal_error().expect("runtime health").is_none());
    ladder.host.close().expect("close host");
    drop(ladder.root);
}

/// T2 (design §2.1 A35-a "settled", §4.4 item 4): the same failure on identical probe frames (a
/// still unknown screen). The probe's frames are taken, then the return-home rung is recorded
/// failed with its run's own code, as before, and the application restart runs right after,
/// with no hold: the test never moves the Runtime clock, so a hold would never end.
#[test]
fn a35_t2_a_still_unknown_screen_is_restarted_right_after_the_probe() {
    let ladder = settle_ladder(screen_config(), None);
    wait_for(
        &ladder.host,
        "the ladder's end, or a screen-changing record",
        |events| ladder_finished(events).is_some() || changing_records(events) > 0,
    );
    let events = all_events(&ladder.host);
    assert_eq!(changing_records(&events), 0, "a still screen is not held");
    let records = rung_records(&events);
    let [return_home, restart, ..] = records.as_slice() else {
        panic!("at least two rung records");
    };
    assert_eq!(
        (
            return_home.rung,
            return_home.rung_result,
            code_of(return_home)
        ),
        (
            RecoveryRung::ReturnHome,
            RecoveryRungOutcome::Failed,
            Some(PAGE_UNKNOWN)
        ),
        "the return-home failure is recorded as before"
    );
    assert_eq!(restart.rung, RecoveryRung::ApplicationRestart);
    assert_ne!(restart.rung_result, RecoveryRungOutcome::Skipped);
    let probe = probe_records(&events, EventType::CaptureCompleted);
    assert_eq!(probe.len() as u64, PROBE_FRAMES, "one probe");
    assert!(
        probe
            .iter()
            .all(|frame| frame.sequence() < return_home.event.sequence()),
        "the probe came between the return-home run and the rung's record"
    );
    assert_eq!(
        application_commands(&ladder.state),
        1,
        "the application restart stops the application"
    );
    wait_for_ladder_end(&ladder.host, POLICY_INSTANCE_ALIAS);
    assert!(ladder.host.fatal_error().expect("runtime health").is_none());
    ladder.host.close().expect("close host");
    drop(ladder.root);
}

/// T3 (design §3, §4.3 "end states"; Q3): the screen keeps changing. Each hold waits
/// `screen.recheck_ms`, no longer than what is left of `screen.max_wait_ms` (both non-default
/// values from the configuration), and each probe takes `(probe_frames - 1)` intervals of the
/// Runtime clock. With 40 000, 100 000 and 1 000 ms the climb records four changing verdicts:
/// held 0, 41 000 and 82 000 ms with their next wait, then 101 000 ms at the limit without one.
/// With `on_exhausted = stop` the ladder ends `exhausted` with `recovery_ladder_hold_exhausted`
/// (warning; `held_ms` at least `limit_ms`; caused by the last `recovery_rung_screen_changing`)
/// and no application stop; with `escalate` the application restart rung runs and stops the
/// application.
#[test]
fn a35_t3_at_the_screen_limit_on_exhausted_stops_or_escalates() {
    for on_exhausted in ["stop", "escalate"] {
        let mut screen = screen_config();
        screen["on_exhausted"] = json!(on_exhausted);
        let ladder = settle_ladder(screen, Some(MOVING));
        let mut verdicts = 0;
        loop {
            verdicts += 1;
            wait_for(&ladder.host, "the next screen-changing record", |events| {
                changing_records(events) >= verdicts
            });
            let events = all_events(&ladder.host);
            let records = rung_records(&events);
            let last = records
                .iter()
                .rfind(|record| is_changing(record))
                .and_then(|record| record.outcome.as_ref())
                .expect("the last changing outcome");
            let Some(wait_ms) = value(last, "retry_after_ms").as_u64() else {
                break;
            };
            assert!(
                verdicts < 4,
                "{on_exhausted}: a fourth hold beyond max_wait_ms: {last:?}"
            );
            ladder.clock.advance(wait_ms);
        }
        assert_eq!(
            verdicts, 4,
            "{on_exhausted}: changing verdicts until the limit"
        );
        wait_for_ladder_end(&ladder.host, POLICY_INSTANCE_ALIAS);

        let events = all_events(&ladder.host);
        let records = rung_records(&events);
        let changing = records
            .iter()
            .filter(|record| is_changing(record))
            .map(|record| {
                let outcome = record.outcome.as_ref().expect("changing outcome");
                (
                    millis(outcome, "held_ms"),
                    millis(outcome, "limit_ms"),
                    value(outcome, "retry_after_ms").as_u64(),
                )
            })
            .collect::<Vec<_>>();
        // Each verdict: the configured limit; the time held since the first one (0 at the
        // first, then at least the holds before it); while below the limit the next wait,
        // `recheck_ms` no longer than what is left, and at the limit none.
        let mut held_before = None::<u64>;
        for (held_ms, limit_ms, retry_after_ms) in &changing {
            assert_eq!(*limit_ms, MAX_WAIT_MS, "{on_exhausted}: {changing:?}");
            match held_before {
                None => assert_eq!(*held_ms, 0, "{on_exhausted}: {changing:?}"),
                Some(at_least) => assert!(*held_ms >= at_least, "{on_exhausted}: {changing:?}"),
            }
            let expected = (*held_ms < MAX_WAIT_MS).then(|| RECHECK_MS.min(MAX_WAIT_MS - *held_ms));
            assert_eq!(*retry_after_ms, expected, "{on_exhausted}: {changing:?}");
            held_before = Some(held_ms + retry_after_ms.unwrap_or(0));
        }
        let restarted = records
            .iter()
            .any(|record| record.rung == RecoveryRung::ApplicationRestart);
        let (finished, ladder_result, _) = ladder_finished(&events).expect("the ladder's end");
        assert_eq!(
            ladder_result,
            RecoveryLadderOutcome::Exhausted,
            "{on_exhausted}"
        );
        if on_exhausted == "stop" {
            assert!(!restarted, "stop: no application restart rung");
            assert_eq!(application_commands(&ladder.state), 0, "stop: no stop");
            assert_eq!(
                ladder_end_code(finished),
                Some(HostCode::RecoveryLadderHoldExhausted.as_str())
            );
            assert_eq!(finished.severity(), EventSeverity::Warning);
            let EventPayload::Runtime(RuntimePayload::LifecycleObserved(observed)) =
                finished.payload()
            else {
                panic!("the ladder's end record");
            };
            let ended = observed.outcome().expect("the exhausted outcome");
            assert_eq!(millis(ended, "limit_ms"), MAX_WAIT_MS);
            assert!(
                millis(ended, "held_ms") >= MAX_WAIT_MS,
                "held to the limit: {ended:?}"
            );
            assert_eq!(
                first_cause(ended),
                Some(HostCode::RecoveryRungScreenChanging.as_str()),
                "caused by the last changing verdict"
            );
        } else {
            assert!(
                records.iter().any(|record| {
                    record.rung == RecoveryRung::ApplicationRestart
                        && record.rung_result != RecoveryRungOutcome::Skipped
                }),
                "escalate: the application restart rung runs"
            );
            assert_eq!(
                application_commands(&ladder.state),
                1,
                "escalate: the rung stops the application"
            );
        }
        assert!(ladder.host.fatal_error().expect("runtime health").is_none());
        ladder.host.close().expect("close host");
        drop(ladder.root);
    }
}

/// T4 (design §2.1, §3 `screen.classes`): a return-home failure whose ladder class the
/// configured `screen.classes` does not list is not probed, however the screen moves: no probe
/// frame is taken, the rung is recorded failed with its run's own code and the application
/// restart runs at once, as before. The configuration lists `environment_fault` only, so the
/// run's `contained_task_page_unknown` (`pack_logic_mismatch`) is of an unlisted class.
#[test]
fn a35_t4_a_return_home_failure_of_an_unlisted_class_is_not_probed() {
    let mut screen = screen_config();
    screen["classes"] = json!(["environment_fault"]);
    let ladder = settle_ladder(screen, Some(MOVING));
    wait_for(
        &ladder.host,
        "the ladder's end, or a screen-changing record",
        |events| ladder_finished(events).is_some() || changing_records(events) > 0,
    );
    let events = all_events(&ladder.host);
    assert_eq!(
        changing_records(&events),
        0,
        "an unlisted class is not held"
    );
    assert!(
        probe_records(&events, EventType::CaptureRequested).is_empty(),
        "no probe frame"
    );
    let records = rung_records(&events);
    let [return_home, restart, ..] = records.as_slice() else {
        panic!("at least two rung records");
    };
    assert_eq!(
        (
            return_home.rung,
            return_home.rung_result,
            code_of(return_home)
        ),
        (
            RecoveryRung::ReturnHome,
            RecoveryRungOutcome::Failed,
            Some(PAGE_UNKNOWN)
        )
    );
    assert_eq!(restart.rung, RecoveryRung::ApplicationRestart);
    assert_ne!(restart.rung_result, RecoveryRungOutcome::Skipped);
    assert_eq!(application_commands(&ladder.state), 1);
    wait_for_ladder_end(&ladder.host, POLICY_INSTANCE_ALIAS);
    assert!(ladder.host.fatal_error().expect("runtime health").is_none());
    ladder.host.close().expect("close host");
    drop(ladder.root);
}

/// T5 (design §4.3 table row 3, "probe unavailable"): the screen changes, the ladder holds, and
/// the next probe's first capture fails. The probe is neither a changing screen (no second hold)
/// nor a settled one (no return-home run again): the climb goes on to the next rung, as without
/// the gate, and the probe's `capture.failed` record exists, under the ladder's causation id.
#[test]
fn a35_t5_a_probe_whose_capture_fails_climbs_on_and_keeps_its_failure_record() {
    let ladder = settle_ladder(screen_config(), Some(MOVING));
    wait_for(&ladder.host, "the screen-changing record", |events| {
        changing_records(events) >= 1
    });
    let events = all_events(&ladder.host);
    let held = rung_records(&events)
        .iter()
        .find(|record| is_changing(record))
        .map(|record| record.event.sequence())
        .expect("the changing record");
    // Nothing captures while the ladder holds: the next capture is the next probe's first.
    ladder.state.fail_capture_on.store(
        ladder.state.capture_count.load(Ordering::Acquire) + 1,
        Ordering::Release,
    );
    ladder.clock.advance(RECHECK_MS);
    wait_for(
        &ladder.host,
        "the next rung, another hold, or the return-home rung again",
        |events| {
            let records = rung_records(events);
            records.len() > 1 || ladder_finished(events).is_some()
        },
    );
    let events = all_events(&ladder.host);
    assert_eq!(
        changing_records(&events),
        1,
        "a failed probe is not a changing screen"
    );
    let records = rung_records(&events);
    let next = records
        .iter()
        .find(|record| record.event.sequence() > held)
        .expect("a rung record after the hold");
    assert_eq!(
        next.rung,
        RecoveryRung::ApplicationRestart,
        "the climb goes on to the next rung"
    );
    let failed = probe_records(&events, EventType::CaptureFailed);
    assert!(
        failed
            .iter()
            .any(|record| record.sequence() > held && record.sequence() < next.event.sequence()),
        "the probe's capture failure is recorded: {:?}",
        failed
            .iter()
            .map(|record| record.sequence())
            .collect::<Vec<_>>()
    );
    wait_for_ladder_end(&ladder.host, POLICY_INSTANCE_ALIAS);
    assert!(ladder.host.fatal_error().expect("runtime health").is_none());
    ladder.host.close().expect("close host");
    drop(ladder.root);
}

/// T6 (design §5.1 S2 T6 as changed by decision Q8; `contracts/color-digest.md`, "Frame
/// change": two frames are still when the change is at most the threshold): consecutive probe
/// frames change by exactly `BOUNDARY_MILLI`. With `screen.change_max_milli` at that value the
/// screen is settled (the return-home failure is recorded with its own code and the climb goes
/// on); one milli below it, from the configuration too, the same frames are changing
/// (`recovery_rung_screen_changing` with `score_milli` the change). Neither value is the default.
#[test]
fn a35_t6_the_gate_compares_the_frame_change_with_the_configured_threshold_inclusively() {
    for (change_max_milli, changing) in [(BOUNDARY_MILLI, false), (BOUNDARY_MILLI - 1, true)] {
        let mut screen = screen_config();
        screen["change_max_milli"] = json!(change_max_milli);
        let ladder = settle_ladder(screen, Some(BOUNDARY));
        wait_for(&ladder.host, "the return-home rung's record", |events| {
            !rung_records(events).is_empty()
        });
        let events = all_events(&ladder.host);
        let records = rung_records(&events);
        let record = records.first().expect("the return-home rung's record");
        assert_eq!(record.rung, RecoveryRung::ReturnHome);
        if changing {
            assert_eq!(
                code_of(record),
                Some(HostCode::RecoveryRungScreenChanging.as_str()),
                "{change_max_milli}: one milli above the threshold is a change"
            );
            let outcome = record.outcome.as_ref().expect("the changing outcome");
            assert_eq!(millis(outcome, "score_milli"), BOUNDARY_MILLI);
            close_while_holding(ladder.host);
        } else {
            assert_eq!(
                code_of(record),
                Some(PAGE_UNKNOWN),
                "{change_max_milli}: a change at the threshold is still"
            );
            wait_for_ladder_end(&ladder.host, POLICY_INSTANCE_ALIAS);
            assert!(ladder.host.fatal_error().expect("runtime health").is_none());
            ladder.host.close().expect("close host");
        }
        drop(ladder.root);
    }
}

/// #411 A56 (P10): the return-home package of these rows lists a page in its entry: the
/// scheduled package itself (`entry_page` `home`, its route from `home` to `terminal`), where
/// the fixture's own return-home package declares none.
fn entry_return_home() -> Vec<u8> {
    neutral_contained_task_package(true)
}

/// #411 A56: the `runtime.failed` records written after `after` (a record's sequence): a
/// recheck's comparison that could not be made would be one.
fn failures_after(events: &[PersistedEvent], after: u64) -> usize {
    events
        .iter()
        .filter(|event| event.sequence() > after && event.event_type() == EventType::RuntimeFailed)
        .count()
}

/// #411 A56 (P10; Friday review item 8; #411 comment 6355995369, fix 1): the return-home run
/// fails on an unknown, changing screen and the ladder holds. The screen then shows the
/// return-home package's entry page while its second row keeps moving (an animated page).
/// The recheck's probe is still changing, but its last frame shows that entry page: the
/// return-home rung runs again after the one hold and recovers. One changing verdict only (the
/// recheck records none), `rungs_tried` 1, a probe before the hold and one after it, no
/// comparison failure and no application stop.
#[test]
fn a56_t1_a_recheck_that_recognises_an_entry_page_reruns_return_home_on_a_changing_screen() {
    let ladder = settle_ladder_with(screen_config(), Some(MOVING), Some(&entry_return_home()));
    wait_for(&ladder.host, "the screen-changing record", |events| {
        changing_records(events) >= 1
    });
    let events = all_events(&ladder.host);
    let records = rung_records(&events);
    let [held] = records.as_slice() else {
        panic!("one rung record so far");
    };
    assert!(is_changing(held), "the first probe makes no comparison");
    assert!(ladder_finished(&events).is_none(), "the ladder holds");
    let held_at = held.event.sequence();

    // The screen shows the return-home package's entry page and still moves; the package's tap
    // leads to its target page.
    ladder.state.unknown_capture.store(false, Ordering::Release);
    ladder
        .state
        .transition_capture_after_input
        .store(true, Ordering::Release);
    assert!(
        ladder.moving.load(Ordering::Acquire),
        "the screen still moves"
    );
    ladder.clock.advance(RECHECK_MS);
    wait_for(
        &ladder.host,
        "the ladder's end, or a second changing verdict",
        |events| ladder_finished(events).is_some() || changing_records(events) > 1,
    );
    let events = all_events(&ladder.host);
    assert_eq!(
        changing_records(&events),
        1,
        "a recognised entry page is not held again"
    );
    wait_for_ladder_end(&ladder.host, POLICY_INSTANCE_ALIAS);

    let events = all_events(&ladder.host);
    let records = rung_records(&events);
    let [changing, recovered] = records.as_slice() else {
        panic!(
            "two rung records: {:?}",
            records
                .iter()
                .map(|record| (record.rung, record.rung_result, code_of(record)))
                .collect::<Vec<_>>()
        );
    };
    assert!(is_changing(changing));
    assert_eq!(
        (recovered.rung, recovered.rung_result),
        (RecoveryRung::ReturnHome, RecoveryRungOutcome::Recovered),
        "the return-home rung ran again and recovered"
    );
    assert!(recovered.run_id.is_some(), "a run of its own");
    assert_ne!(recovered.run_id, changing.run_id, "a new return-home run");
    assert!(
        recovered.event.timestamp_unix_ms() - changing.event.timestamp_unix_ms() >= RECHECK_MS,
        "the rerun came after the hold"
    );
    let (_, ladder_result, rungs_tried) = ladder_finished(&events).expect("the ladder's end");
    assert_eq!(
        (ladder_result, rungs_tried),
        (RecoveryLadderOutcome::Recovered, 1)
    );
    assert_eq!(
        probe_records(&events, EventType::CaptureCompleted).len() as u64,
        2 * PROBE_FRAMES,
        "a probe before the hold and one after it"
    );
    assert_eq!(
        failures_after(&events, held_at),
        0,
        "the comparison was made"
    );
    assert_eq!(
        application_commands(&ladder.state),
        0,
        "no application stop"
    );
    assert!(ladder.host.fatal_error().expect("runtime health").is_none());
    ladder.host.close().expect("close host");
    drop(ladder.root);
}

/// #411 A56 (P10): the same return-home package (its entry lists `home`), but the screen stays
/// unknown and keeps changing. The recheck's last frame shows no page of the package's entry,
/// so the recheck holds as before A56: a second changing verdict of the same return-home run
/// (no run between the two), held since the first one, with its next wait; no comparison
/// failure, the ladder still holding and no application stop.
#[test]
fn a56_t2_an_unrecognised_changing_screen_still_holds_at_the_recheck() {
    let ladder = settle_ladder_with(screen_config(), Some(MOVING), Some(&entry_return_home()));
    wait_for(&ladder.host, "the screen-changing record", |events| {
        changing_records(events) >= 1
    });
    ladder.clock.advance(RECHECK_MS);
    wait_for(
        &ladder.host,
        "another rung record, or the ladder's end",
        |events| rung_records(events).len() > 1 || ladder_finished(events).is_some(),
    );
    let events = all_events(&ladder.host);
    let records = rung_records(&events);
    let [first, second] = records.as_slice() else {
        panic!(
            "two rung records: {:?}",
            records
                .iter()
                .map(|record| (record.rung, record.rung_result, code_of(record)))
                .collect::<Vec<_>>()
        );
    };
    assert!(
        is_changing(first) && is_changing(second),
        "the unrecognised changing screen is held again"
    );
    assert_eq!(
        first.run_id, second.run_id,
        "no return-home run between the two verdicts"
    );
    let outcome = second
        .outcome
        .as_ref()
        .expect("the second changing outcome");
    assert!(
        millis(outcome, "held_ms") >= RECHECK_MS,
        "held since the first verdict: {outcome:?}"
    );
    assert!(
        value(outcome, "retry_after_ms").as_u64().is_some(),
        "the ladder holds again: {outcome:?}"
    );
    assert_eq!(
        failures_after(&events, first.event.sequence()),
        0,
        "the comparison was made"
    );
    assert!(
        ladder_finished(&events).is_none(),
        "the ladder holds the instance"
    );
    assert_eq!(
        application_commands(&ladder.state),
        0,
        "no application stop"
    );
    close_while_holding(ladder.host);
    drop(ladder.root);
}

// ---- LADDER-ANY (the coordinator's ruling of 12-10; `contracts/emulator-control.md`, "Entry pages
// on a recheck"): a return-home package whose `entry_page` is `any`.

/// The code a run ends with when it stands on a page its package declares as an error page and
/// no operation leaves (#411 A45).
const ERROR_PAGE_REACHED: &str = "contained_task_error_page_reached";
/// The display adapter's refusal of a frame its gate cannot map to the package's base.
const DISPLAY_MAP_UNRESOLVED: &str = "display_map_unresolved";
/// A frame and display of another shape than the packages' 16x9 base, which the fixture's game,
/// declaring no layout, gives no map to.
const UNMAPPED_EXTENT: (u32, u32) = (32, 9);

/// LADDER-ANY: the return-home package of these rows in its production shape: a page graph whose
/// `entry_page` is `any` (it starts from whatever the screen shows), over the fixture's pages
/// (`home`, `terminal` and `error`, each recognised by the frame's first pixel), with its route
/// from `home` to `terminal`. `home` is its page whose picture keeps moving: the moving row lies
/// outside every page's region. With `error_page`, it declares `error` an error page, which no
/// operation leaves.
fn any_return_home(error_page: bool) -> Vec<u8> {
    let mut task = json!({
        "schema_version": "0.6",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "coordinate_space": {"width": 2, "height": 1},
        "entry_page": "any",
        "target_page": "terminal",
        "operations": [{
            "id": "open_terminal",
            "from": "home",
            "click": {"kind": "point", "x": 1, "y": 0},
            "unguarded_trusted_coordinate": true,
            "retryable": false
        }]
    });
    if error_page {
        task["error_pages"] = json!(["error"]);
    }
    neutral_contained_task_package_with_task(
        true,
        &serde_json::to_vec(&task).expect("any-entry task JSON"),
    )
}

/// LADDER-ANY (A2): a return-home package that is a step plan whose first step starts from `any`:
/// it restarts the application and expects `home` (the frame's first pixel red), so its run acts
/// before it looks at the screen.
fn linear_any_return_home() -> Vec<u8> {
    let space = json!({"width": 16, "height": 9});
    let files = [
        (
            "control.json",
            json!({
                "schema_version": "Lab-1y.control.v2",
                "package_id": "neutral.test.linear_return_home",
                "execution_mode": "linear_steps",
                "game": "neutral",
                "server": "test",
                "resolution": space.clone(),
                "entry_task_id": "task",
                "capture_interval_ms": 10,
                "step_timeout_ms": 600,
                "timeout_ms": 8000,
                "max_steps": 1
            }),
        ),
        (
            "resources/operations/resources.json",
            json!({"schema_version": "1.0", "resources": [], "resource_count": 0}),
        ),
        (
            "resources/operations/task/task.json",
            json!({
                "schema_version": "0.9",
                "task_id": "task",
                "game": "neutral",
                "server_scope": ["test"],
                "locale": "en-US",
                "goal": "LADDER-ANY fixture",
                "coordinate_space": space,
                "defaults": {"template_threshold": 0.9, "color_max_distance": 0.0},
                "color_probes": [{
                    "id": "first_home",
                    "region": {"mode": "rect", "rect": {"x": 0, "y": 0, "width": 1, "height": 1}},
                    "expected": [255, 0, 0]
                }],
                "page_rules": {"home": {"required": ["first_home"]}},
                "entry_page": "any",
                "target_page": "home",
                "max_steps": 1,
                "operations": [{
                    "id": "restart",
                    "from": "any",
                    "to": "home",
                    "application": {"action": "restart"}
                }]
            }),
        ),
    ];
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, value) in files {
        zip.start_file(path, options).expect("zip entry");
        zip.write_all(&serde_json::to_vec_pretty(&value).expect("package JSON"))
            .expect("zip content");
    }
    zip.finish().expect("finish zip").into_inner()
}

/// LADDER-ANY: the codes of the `runtime.failed` records written after `after` (a record's
/// sequence), in order.
fn failure_codes_after(events: &[PersistedEvent], after: u64) -> Vec<&str> {
    events
        .iter()
        .filter(|event| event.sequence() > after)
        .filter_map(|event| match event.payload() {
            EventPayload::Runtime(RuntimePayload::Failed(record)) => {
                Some(record.outcome().code().as_str())
            }
            _ => None,
        })
        .collect()
}

/// LADDER-ANY 1 (A1): the return-home package's `entry_page` is `any`. Its run fails on an
/// unknown, changing screen and the ladder holds. The screen then shows `home`, a page of the
/// package, while its second row keeps moving (a page whose picture never stands still). The
/// recheck's probe is still changing, but its last frame shows that page: the return-home rung
/// runs again after the one hold and recovers. One changing verdict only (the recheck records
/// none), `rungs_tried` 1, a probe before the hold and one after it, no comparison failure and no
/// application stop.
#[test]
fn ladder_any_1_a_recheck_that_recognises_a_page_of_an_any_entry_package_reruns_return_home() {
    let ladder = settle_ladder_with(screen_config(), Some(MOVING), Some(&any_return_home(false)));
    wait_for(&ladder.host, "the screen-changing record", |events| {
        changing_records(events) >= 1
    });
    let events = all_events(&ladder.host);
    let records = rung_records(&events);
    let [held] = records.as_slice() else {
        panic!("one rung record so far");
    };
    assert!(is_changing(held), "the first probe makes no comparison");
    assert!(ladder_finished(&events).is_none(), "the ladder holds");
    let held_at = held.event.sequence();

    // The screen shows the package's `home` and still moves; the package's tap leads to its
    // target page.
    ladder.state.unknown_capture.store(false, Ordering::Release);
    ladder
        .state
        .transition_capture_after_input
        .store(true, Ordering::Release);
    assert!(
        ladder.moving.load(Ordering::Acquire),
        "the screen still moves"
    );
    ladder.clock.advance(RECHECK_MS);
    wait_for(
        &ladder.host,
        "the ladder's end, or a second changing verdict",
        |events| ladder_finished(events).is_some() || changing_records(events) > 1,
    );
    let events = all_events(&ladder.host);
    assert_eq!(
        changing_records(&events),
        1,
        "a recognised page of the package is not held again"
    );
    wait_for_ladder_end(&ladder.host, POLICY_INSTANCE_ALIAS);

    let events = all_events(&ladder.host);
    let records = rung_records(&events);
    let [changing, recovered] = records.as_slice() else {
        panic!(
            "two rung records: {:?}",
            records
                .iter()
                .map(|record| (record.rung, record.rung_result, code_of(record)))
                .collect::<Vec<_>>()
        );
    };
    assert!(is_changing(changing));
    assert_eq!(
        (recovered.rung, recovered.rung_result),
        (RecoveryRung::ReturnHome, RecoveryRungOutcome::Recovered),
        "the return-home rung ran again and recovered"
    );
    assert!(recovered.run_id.is_some(), "a run of its own");
    assert_ne!(recovered.run_id, changing.run_id, "a new return-home run");
    assert!(
        recovered.event.timestamp_unix_ms() - changing.event.timestamp_unix_ms() >= RECHECK_MS,
        "the rerun came after the hold"
    );
    let (_, ladder_result, rungs_tried) = ladder_finished(&events).expect("the ladder's end");
    assert_eq!(
        (ladder_result, rungs_tried),
        (RecoveryLadderOutcome::Recovered, 1)
    );
    assert_eq!(
        probe_records(&events, EventType::CaptureCompleted).len() as u64,
        2 * PROBE_FRAMES,
        "a probe before the hold and one after it"
    );
    assert_eq!(
        failures_after(&events, held_at),
        0,
        "the comparison was made"
    );
    assert_eq!(
        application_commands(&ladder.state),
        0,
        "no application stop"
    );
    assert!(ladder.host.fatal_error().expect("runtime health").is_none());
    ladder.host.close().expect("close host");
    drop(ladder.root);
}

/// LADDER-ANY 2 (A1): the same `any` package, but the screen stays unknown and keeps changing.
/// The recheck's last frame shows no page of the package, so the recheck holds as before: a second
/// changing verdict of the same return-home run (no run between the two), held since the first
/// one, with its next wait; no comparison failure, the ladder still holding and no application
/// stop.
#[test]
fn ladder_any_2_an_unrecognised_changing_screen_still_holds_for_an_any_entry_package() {
    let ladder = settle_ladder_with(screen_config(), Some(MOVING), Some(&any_return_home(false)));
    wait_for(&ladder.host, "the screen-changing record", |events| {
        changing_records(events) >= 1
    });
    ladder.clock.advance(RECHECK_MS);
    wait_for(
        &ladder.host,
        "another rung record, or the ladder's end",
        |events| rung_records(events).len() > 1 || ladder_finished(events).is_some(),
    );
    let events = all_events(&ladder.host);
    let records = rung_records(&events);
    let [first, second] = records.as_slice() else {
        panic!(
            "two rung records: {:?}",
            records
                .iter()
                .map(|record| (record.rung, record.rung_result, code_of(record)))
                .collect::<Vec<_>>()
        );
    };
    assert!(
        is_changing(first) && is_changing(second),
        "the unrecognised changing screen is held again"
    );
    assert_eq!(
        first.run_id, second.run_id,
        "no return-home run between the two verdicts"
    );
    let outcome = second
        .outcome
        .as_ref()
        .expect("the second changing outcome");
    assert!(
        millis(outcome, "held_ms") >= RECHECK_MS,
        "held since the first verdict: {outcome:?}"
    );
    assert!(
        value(outcome, "retry_after_ms").as_u64().is_some(),
        "the ladder holds again: {outcome:?}"
    );
    assert_eq!(
        failures_after(&events, first.event.sequence()),
        0,
        "the comparison was made"
    );
    assert!(
        ladder_finished(&events).is_none(),
        "the ladder holds the instance"
    );
    assert_eq!(
        application_commands(&ladder.state),
        0,
        "no application stop"
    );
    close_while_holding(ladder.host);
    drop(ladder.root);
}

/// LADDER-ANY 3 (A2: the limit and the time held are unchanged). At every hold the recheck's last
/// frame shows `home`, a page of the `any` package, on the moving screen, so the return-home rung
/// runs again each time; each rerun meets the unknown, changing screen again (shown once the
/// ladder is about to run it, `hold_next_rung_step`) and fails `contained_task_page_unknown`, and
/// the probe right after it, a first probe, records its changing verdict. The time held counts
/// from the climb's first verdict across the reruns: held 0, then each verdict at least the one
/// before and its wait, the last at the limit without a wait; then the climb goes on to the
/// application restart rung (`on_exhausted` `escalate`, the default), which stops the
/// application. Four verdicts, each of a return-home run of its own (three reruns), and no fourth
/// hold.
#[test]
fn ladder_any_3_reruns_that_fail_again_keep_the_time_held_and_escalate_at_the_limit() {
    let ladder = settle_ladder_with(screen_config(), Some(MOVING), Some(&any_return_home(false)));
    let mut verdicts = 0;
    loop {
        verdicts += 1;
        wait_for(&ladder.host, "the next screen-changing record", |events| {
            changing_records(events) >= verdicts
        });
        let events = all_events(&ladder.host);
        let records = rung_records(&events);
        let last = records
            .iter()
            .rfind(|record| is_changing(record))
            .and_then(|record| record.outcome.as_ref())
            .expect("the last changing outcome");
        let Some(wait_ms) = value(last, "retry_after_ms").as_u64() else {
            break;
        };
        assert!(verdicts < 4, "a fourth hold beyond max_wait_ms: {last:?}");
        // The recheck after this hold sees `home` on the moving screen and is about to run the
        // return-home rung again; the rerun meets the unknown screen.
        let (at, go) = hold_next_rung_step(&ladder.host);
        ladder.state.unknown_capture.store(false, Ordering::Release);
        ladder.clock.advance(wait_ms);
        at.recv_timeout(GATE_WAIT)
            .expect("the recheck recognises home and is about to run return home again");
        ladder.state.unknown_capture.store(true, Ordering::Release);
        go.send(()).expect("the rerun goes on");
    }
    assert_eq!(verdicts, 4, "changing verdicts until the limit");
    wait_for_ladder_end(&ladder.host, POLICY_INSTANCE_ALIAS);

    let events = all_events(&ladder.host);
    let records = rung_records(&events);
    let changing = records
        .iter()
        .filter(|record| is_changing(record))
        .collect::<Vec<_>>();
    assert_eq!(changing.len(), 4, "one verdict of each return-home run");
    let mut held_before = None::<u64>;
    for record in &changing {
        let outcome = record.outcome.as_ref().expect("changing outcome");
        let held_ms = millis(outcome, "held_ms");
        let retry_after_ms = value(outcome, "retry_after_ms").as_u64();
        assert_eq!(millis(outcome, "limit_ms"), MAX_WAIT_MS, "{outcome:?}");
        assert_eq!(
            first_cause(outcome),
            Some(PAGE_UNKNOWN),
            "each run failed on the unknown screen: {outcome:?}"
        );
        match held_before {
            None => assert_eq!(held_ms, 0, "{outcome:?}"),
            Some(at_least) => assert!(
                held_ms >= at_least,
                "a rerun does not count the time held again: {outcome:?}"
            ),
        }
        let expected = (held_ms < MAX_WAIT_MS).then(|| RECHECK_MS.min(MAX_WAIT_MS - held_ms));
        assert_eq!(retry_after_ms, expected, "{outcome:?}");
        held_before = Some(held_ms + retry_after_ms.unwrap_or(0));
    }
    // A verdict's record names no run: a return-home run that fails on its entry
    // (`contained_task_page_unknown`) ends without a completed result, so the rung's failure
    // carries no run id. The rerun between every two verdicts is what `hold_next_rung_step`
    // waited for above, three times.
    assert!(
        records.iter().any(|record| {
            record.rung == RecoveryRung::ApplicationRestart
                && record.rung_result != RecoveryRungOutcome::Skipped
        }),
        "the application restart rung runs at the limit"
    );
    assert_eq!(
        application_commands(&ladder.state),
        1,
        "the application restart rung stops the application"
    );
    let (_, ladder_result, _) = ladder_finished(&events).expect("the ladder's end");
    assert_eq!(ladder_result, RecoveryLadderOutcome::Exhausted);
    assert!(ladder.host.fatal_error().expect("runtime health").is_none());
    ladder.host.close().expect("close host");
    drop(ladder.root);
}

/// LADDER-ANY 4 (A2: the first probe makes no comparison). The `any` package that declares
/// `error` its error page is the scheduled package and the return-home package, and the screen
/// shows `error` from the start while its second row moves. The scheduled run and the return-home
/// run each stand on that page, which no operation leaves, and fail
/// `contained_task_error_page_reached` (`pack_logic_mismatch`, a listed class). The gate's first
/// probe finds the screen changing, and its last frame shows `error`, a page of the package; still
/// the rung is recorded with its changing verdict (held 0, with its wait) and is not run again;
/// the ladder holds, no application stop.
#[test]
fn ladder_any_4_the_first_probe_compares_nothing_though_its_frame_shows_a_page_of_the_package() {
    let package = any_return_home(true);
    let ladder = settle_ladder_from(
        screen_config(),
        Some(MOVING),
        Some((package.as_slice(), package.as_slice())),
        |state| {
            state.unknown_capture.store(false, Ordering::Release);
            state
                .error_capture_after_capture
                .store(1, Ordering::Release);
        },
    );
    wait_for(&ladder.host, "the screen-changing record", |events| {
        changing_records(events) >= 1
    });
    let events = all_events(&ladder.host);
    let records = rung_records(&events);
    let [held] = records.as_slice() else {
        panic!("one rung record so far");
    };
    assert!(
        is_changing(held),
        "the first probe makes no comparison, so its changing verdict is recorded"
    );
    let outcome = held.outcome.as_ref().expect("the changing outcome");
    assert_eq!(
        first_cause(outcome),
        Some(ERROR_PAGE_REACHED),
        "the run stood on a page of the package: {outcome:?}"
    );
    assert_eq!(
        (value(outcome, "held_ms"), value(outcome, "retry_after_ms")),
        (json!(0), json!(RECHECK_MS))
    );
    assert!(ladder_finished(&events).is_none(), "the ladder holds");
    assert_eq!(
        application_commands(&ladder.state),
        0,
        "no application stop"
    );
    close_while_holding(ladder.host);
    drop(ladder.root);
}

/// LADDER-ANY 5 (A2): the return-home package is a step plan whose first step starts from `any`
/// (it restarts the application and expects `home`): its run acts before it looks, so a recheck
/// never compares a frame with it. Its run fails on the unknown, changing screen after its restart
/// and the ladder holds; the screen then shows `home`, still moving. The recheck holds as before:
/// a second changing verdict of the same return-home run (no rerun: no application command since
/// the first verdict), held since the first one, with its next wait; nothing recorded for a
/// comparison.
#[test]
fn ladder_any_5_a_step_plan_starting_from_any_is_not_compared_at_the_recheck() {
    let ladder = settle_ladder_with(
        screen_config(),
        Some(MOVING),
        Some(&linear_any_return_home()),
    );
    wait_for(&ladder.host, "the screen-changing record", |events| {
        changing_records(events) >= 1
    });
    let commands = application_commands(&ladder.state);
    ladder.state.unknown_capture.store(false, Ordering::Release);
    assert!(
        ladder.moving.load(Ordering::Acquire),
        "the screen still moves"
    );
    ladder.clock.advance(RECHECK_MS);
    wait_for(
        &ladder.host,
        "another rung record, or the ladder's end",
        |events| rung_records(events).len() > 1 || ladder_finished(events).is_some(),
    );
    let events = all_events(&ladder.host);
    let records = rung_records(&events);
    let [first, second] = records.as_slice() else {
        panic!(
            "two rung records: {:?}",
            records
                .iter()
                .map(|record| (record.rung, record.rung_result, code_of(record)))
                .collect::<Vec<_>>()
        );
    };
    assert!(
        is_changing(first) && is_changing(second),
        "the step plan's screen is held again though it shows its page"
    );
    assert_eq!(
        first.run_id, second.run_id,
        "no return-home run between the two verdicts"
    );
    let outcome = second
        .outcome
        .as_ref()
        .expect("the second changing outcome");
    assert!(
        millis(outcome, "held_ms") >= RECHECK_MS,
        "held since the first verdict: {outcome:?}"
    );
    assert!(
        value(outcome, "retry_after_ms").as_u64().is_some(),
        "the ladder holds again: {outcome:?}"
    );
    assert_eq!(
        failures_after(&events, first.event.sequence()),
        0,
        "nothing compared"
    );
    assert_eq!(
        application_commands(&ladder.state),
        commands,
        "no restart of a rerun"
    );
    assert!(
        ladder_finished(&events).is_none(),
        "the ladder holds the instance"
    );
    close_while_holding(ladder.host);
    drop(ladder.root);
}

/// LADDER-ANY 7 (A2: a comparison that cannot be made). The `any` package's run fails on the
/// unknown, changing screen and the ladder holds. The device then delivers frames of another shape
/// (`UNMAPPED_EXTENT`) that show `home` and still move. The recheck's probe is changing; its last
/// frame, read back, is refused by the display adapter's frame gate (`display_map_unresolved`):
/// the refusal is recorded once, the frame counts as showing no page, and the recheck holds as
/// before: a second changing verdict of the same return-home run, held since the first one, with
/// its next wait; no application stop.
#[test]
fn ladder_any_7_a_frame_the_display_gate_refuses_is_recorded_and_shows_no_page() {
    let ladder = settle_ladder_with(screen_config(), Some(MOVING), Some(&any_return_home(false)));
    wait_for(&ladder.host, "the screen-changing record", |events| {
        changing_records(events) >= 1
    });
    *ladder
        .state
        .physical_task_extent
        .lock()
        .expect("fake physical task extent") = Some(UNMAPPED_EXTENT);
    ladder.state.unknown_capture.store(false, Ordering::Release);
    ladder.clock.advance(RECHECK_MS);
    wait_for(
        &ladder.host,
        "another rung record, or the ladder's end",
        |events| rung_records(events).len() > 1 || ladder_finished(events).is_some(),
    );
    let events = all_events(&ladder.host);
    let records = rung_records(&events);
    let [first, second] = records.as_slice() else {
        panic!(
            "two rung records: {:?}",
            records
                .iter()
                .map(|record| (record.rung, record.rung_result, code_of(record)))
                .collect::<Vec<_>>()
        );
    };
    assert!(
        is_changing(first) && is_changing(second),
        "a frame the gate refuses shows no page, and the screen is held again"
    );
    assert_eq!(
        first.run_id, second.run_id,
        "no return-home run between the two verdicts"
    );
    let outcome = second
        .outcome
        .as_ref()
        .expect("the second changing outcome");
    assert!(
        millis(outcome, "held_ms") >= RECHECK_MS,
        "held since the first verdict: {outcome:?}"
    );
    assert!(
        value(outcome, "retry_after_ms").as_u64().is_some(),
        "the ladder holds again: {outcome:?}"
    );
    let failures = failure_codes_after(&events, first.event.sequence());
    assert_eq!(
        failures
            .iter()
            .filter(|code| **code == DISPLAY_MAP_UNRESOLVED)
            .count(),
        1,
        "the gate's refusal is recorded once: {failures:?}"
    );
    assert!(
        ladder_finished(&events).is_none(),
        "the ladder holds the instance"
    );
    assert_eq!(
        application_commands(&ladder.state),
        0,
        "no application stop"
    );
    close_while_holding(ladder.host);
    drop(ladder.root);
}
