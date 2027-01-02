// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #531 (since 0.12.205; contracts/performance-timing-signals.md, "The parts of an
//! acquisition"): what a backend measured of its captures' parts is in the ledger as a summary,
//! `capture_timing_summarized`, never on the record of a capture: one record of a run, at its end,
//! and one a minute for each purpose of the captures of no run. The backend is the fixture's, the
//! numbers are made up, and every expected statistic is worked out by hand. The captures of no run
//! are on a manual clock, with the host's performance loop and its monitor loop held: the test runs
//! each probe and takes each tick itself, so nothing waits.

use super::*;
use crate::codes::{CapturePurpose, HostCode};
use crate::host::CaptureTimings;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{RuntimeLifecyclePhase, RuntimePayload};
use actingcommand_device::CaptureTiming;
use serde_json::{Value, json};

const ALIAS: &str = "neutral.instance";
const MINUTE_MS: u64 = 60_000;
/// Two intervals of the monitor, each far longer than the test: a probe is due when the policy
/// changes from one to the other, and not again by time.
const INTERVALS_MS: [u64; 2] = [24 * 60 * MINUTE_MS, 23 * 60 * MINUTE_MS];

/// A stream's first frame.
const FIRST: CaptureTiming = CaptureTiming {
    frame_age_us: Some(950_120),
    stream_first_frame_us: Some(950_000),
    decode_us: Some(41_000),
    acib_request_ms: None,
    acib_command_ms: None,
    child_cpu_us: None,
};
/// A later frame of that stream.
const SECOND: CaptureTiming = CaptureTiming {
    frame_age_us: Some(354_059),
    stream_first_frame_us: None,
    decode_us: Some(52_000),
    ..FIRST
};
/// A frame of another kind of backend.
const OTHER: CaptureTiming = CaptureTiming {
    frame_age_us: None,
    stream_first_frame_us: None,
    decode_us: Some(60_000),
    acib_request_ms: Some(401),
    acib_command_ms: Some(977),
    child_cpu_us: Some(46_000),
};

/// An item of `capture_measures`: `values` are the least, the median, the 95th percentile and the
/// greatest.
fn measure(word: &str, count: u64, values: [u64; 4]) -> Value {
    let [min, median, p95, max] = values;
    json!({
        "capture_measure": word,
        "count": count,
        "measure_min": min,
        "measure_median": median,
        "measure_p95": p95,
        "measure_max": max,
    })
}

/// Of [`FIRST`] and [`SECOND`]: of two values the median is the lower (rank 1 of 2) and the 95th
/// percentile the higher (rank 2 of 2).
fn of_first_and_second() -> Value {
    json!([
        measure("frame_age_us", 2, [354_059, 354_059, 950_120, 950_120]),
        measure("stream_first_frame_us", 1, [950_000; 4]),
        measure("decode_us", 2, [41_000, 41_000, 52_000, 52_000]),
    ])
}

fn of_other() -> Value {
    json!([
        measure("decode_us", 1, [60_000; 4]),
        measure("acib_request_ms", 1, [401; 4]),
        measure("acib_command_ms", 1, [977; 4]),
        measure("child_cpu_us", 1, [46_000; 4]),
    ])
}

/// What the next captures of `state` say they measured, one each.
fn measures(state: &FakeState, timings: &[CaptureTiming]) {
    state
        .capture_timings
        .lock()
        .expect("capture timings")
        .extend(timings.iter().copied());
}

fn summary(event: &PersistedEvent) -> Option<Outcome> {
    let EventPayload::Runtime(RuntimePayload::LifecycleObserved(observed)) = event.payload() else {
        return None;
    };
    let RuntimeLifecyclePhase::DeviceStateObserved { outcome } = observed.phase() else {
        return None;
    };
    outcome
        .is(HostCode::CaptureTimingSummarized)
        .then_some(outcome)
}

/// The records of one successful run of two frames (the package takes one before its input and one
/// after it), which measured `timings`, one each.
fn run_of_two_frames(timings: &[CaptureTiming]) -> Vec<PersistedEvent> {
    let root = TempDir::new().expect("tempdir");
    let package = root.path().join("neutral-task.zip");
    fs::write(&package, neutral_contained_task_package(true)).expect("write package");
    let state = Arc::new(FakeState::default());
    state.physical_task_geometry.store(true, Ordering::Release);
    state
        .transition_capture_after_input
        .store(true, Ordering::Release);
    let host = host_with_state(&root, ALIAS, Arc::clone(&state));
    let mut client = TestClient::connect(&host);
    measures(&state, timings);
    let correlation = client.ids.mint_correlation_id().expect("correlation");
    let run = *correlation.transport();
    let request = client.request_with_correlation(
        correlation,
        RuntimeOperation::run_contained_task(
            ALIAS,
            client.ids.mint_holder_id().expect("holder"),
            ContainedTaskRequest::new(package.display().to_string()).expect("task request"),
        ),
    );
    let receipt = client.send(&request);
    assert_eq!(receipt.state(), RuntimeReceiptState::Completed);
    let events = host
        .query_persisted_events_for_test(EventQuery {
            correlation_id: Some(run),
            ..EventQuery::default()
        })
        .expect("the run's records");
    drop(client);
    host.close().expect("close host");
    events
}

fn of_type(events: &[PersistedEvent], event_type: EventType) -> Vec<&PersistedEvent> {
    events
        .iter()
        .filter(|event| event.event_type() == event_type)
        .collect()
}

/// The run's one summary is an info between its last capture and its terminal, linked as its
/// captures are to the run and the instance; neither capture's own record names a part.
#[test]
fn ct_host_1_a_run_ends_with_one_summary_of_what_its_frames_measured() {
    let events = run_of_two_frames(&[FIRST, SECOND]);
    let summaries = events
        .iter()
        .filter_map(|event| summary(event).map(|outcome| (event, outcome)))
        .collect::<Vec<_>>();
    let [(record, outcome)] = summaries.as_slice() else {
        panic!("one summary, not {}", summaries.len());
    };
    assert_eq!(record.severity(), EventSeverity::Info);
    assert_eq!(outcome.value("instance_id"), Some(&json!(ALIAS)));
    assert_eq!(outcome.value("capture_purpose"), Some(&json!("run")));
    assert_eq!(
        outcome.value("capture_measures"),
        Some(&of_first_and_second())
    );
    assert_eq!(outcome.value("elapsed_ms"), None);

    let captures = of_type(&events, EventType::CaptureCompleted);
    assert_eq!(captures.len(), 2);
    for capture in &captures {
        let written = serde_json::to_string(capture.payload()).expect("the record encodes");
        assert!(!written.contains("decode_us"), "{written}");
        assert!(capture.links().run_id().is_some());
        assert_eq!(capture.links().run_id(), record.links().run_id());
        assert_eq!(capture.links().instance_id(), record.links().instance_id());
    }
    let terminal = of_type(&events, EventType::TaskCompleted);
    assert_eq!(terminal.len(), 1);
    assert!(captures[1].sequence() < record.sequence());
    assert!(record.sequence() < terminal[0].sequence());
}

#[test]
fn ct_host_2_a_run_whose_frames_measured_nothing_has_no_summary() {
    let events = run_of_two_frames(&[]);
    assert_eq!(of_type(&events, EventType::CaptureCompleted).len(), 2);
    assert!(events.iter().all(|event| summary(event).is_none()));
}

/// A host whose loops the test runs itself, on a manual clock.
struct Outside {
    host: RuntimeHost,
    clock: Arc<ManualRuntimeClock>,
    state: Arc<FakeState>,
    instance: InstanceId,
    /// The first tick's time, when the first window begins: a second after the start.
    first_tick_unix_ms: u64,
    _root: TempDir,
}

impl Outside {
    fn start() -> Self {
        let root = TempDir::new().expect("tempdir");
        let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
        let state = Arc::new(FakeState::default());
        let instance = instance_id();
        let host = RuntimeHost::start(
            config(&root)
                .with_runtime_clock(clock.clone())
                .with_performance_ticks_held_for_test(),
            Arc::new(FakeProvider::one(ALIAS, instance, Arc::clone(&state))),
        )
        .expect("runtime host");
        host.hold_monitor_loop_for_test()
            .expect("hold the resident monitor loop");
        Self {
            host,
            clock,
            state,
            instance,
            first_tick_unix_ms: POLICY_NOW_UNIX_MS + 1_000,
            _root: root,
        }
    }

    /// One probe of the monitor, due because its interval becomes `interval_ms`, whose frame
    /// measured `timing`.
    fn probe(&self, interval_ms: u64, timing: Option<CaptureTiming>) {
        let mut client = TestClient::connect(&self.host);
        let configure = client.request(RuntimeOperation::ConfigureMonitor {
            instance_alias: ALIAS.to_owned(),
            policy: RuntimeMonitorPolicy::new(interval_ms, "home", false).expect("monitor policy"),
        });
        let receipt = client.send(&configure);
        assert_eq!(receipt.state(), RuntimeReceiptState::Completed);
        measures(&self.state, timing.as_slice());
        assert!(
            self.host
                .run_due_monitor_probe_for_test(ALIAS)
                .expect("a probe round")
        );
    }

    /// One observation of a client, whose frame measured `timing`.
    fn observe(&self, timing: CaptureTiming) {
        measures(&self.state, &[timing]);
        let mut client = TestClient::connect(&self.host);
        let request = client.request(RuntimeOperation::ObserveReadonly {
            instance_alias: ALIAS.to_owned(),
        });
        let receipt = client.send(&request);
        assert_eq!(receipt.state(), RuntimeReceiptState::Completed);
    }

    /// The performance loop's tick `after_ms` after its first.
    fn tick(&self, after_ms: u64) {
        let now = self.clock.unix_ms.load(Ordering::Acquire);
        let at = self.first_tick_unix_ms + after_ms;
        self.clock.advance(at - now);
        self.host
            .sample_performance_for_test(at)
            .expect("the performance tick");
    }

    /// Each summary so far: its purpose, the time it covers and its measures. Each is an info
    /// linked to the instance and to no run.
    fn summaries(&self) -> Vec<(Value, Value, Value)> {
        self.host
            .query_persisted_events_for_test(EventQuery {
                event_type: Some(EventType::RuntimeLifecycleObserved),
                ..EventQuery::default()
            })
            .expect("ledger events")
            .iter()
            .filter_map(|event| summary(event).map(|outcome| (event, outcome)))
            .map(|(event, outcome)| {
                assert_eq!(event.severity(), EventSeverity::Info);
                assert_eq!(event.links().instance_id(), Some(&self.instance));
                assert_eq!(event.links().run_id(), None);
                assert_eq!(outcome.value("instance_id"), Some(&json!(ALIAS)));
                let value = |key| outcome.value(key).cloned().unwrap_or(Value::Null);
                (
                    value("capture_purpose"),
                    value("elapsed_ms"),
                    value("capture_measures"),
                )
            })
            .collect()
    }
}

/// The captures of no run wait for the first tick a minute after the window began: two probes of the
/// monitor are one record and an observation another. A window without a capture, and one whose
/// capture measured nothing, write none, and the next record counts from nothing.
#[test]
fn ct_host_3_captures_of_no_run_are_summed_up_once_a_minute_by_purpose() {
    let outside = Outside::start();
    let [first_interval, second_interval] = INTERVALS_MS;
    outside.tick(0);
    outside.probe(first_interval, Some(FIRST));
    outside.probe(second_interval, Some(SECOND));
    outside.observe(OTHER);
    outside.tick(MINUTE_MS - 1);
    assert!(outside.summaries().is_empty());

    outside.tick(MINUTE_MS);
    let mut expected = vec![
        (json!("monitor"), json!(MINUTE_MS), of_first_and_second()),
        (json!("observation"), json!(MINUTE_MS), of_other()),
    ];
    assert_eq!(outside.summaries(), expected);

    outside.tick(2 * MINUTE_MS);
    outside.probe(first_interval, None);
    outside.tick(3 * MINUTE_MS);
    assert_eq!(outside.summaries(), expected);

    outside.probe(second_interval, Some(OTHER));
    outside.tick(4 * MINUTE_MS + 500);
    expected.push((json!("monitor"), json!(MINUTE_MS + 500), of_other()));
    assert_eq!(outside.summaries(), expected);
    outside.host.close().expect("close host");
}

/// Of the values 0 to 1024 the count, the least and the greatest are of all 1025. The 1025th finds
/// 1024 kept: every second one goes, and 0, 2, 4 to 1024 stay, 513 of them, whose median is their
/// 257th and whose 95th percentile their 488th. A number beyond what an outcome holds is the
/// greatest it holds.
#[test]
fn ct_host_4_past_its_bound_a_number_keeps_an_even_half_of_its_values() {
    let mut timings = CaptureTimings::default();
    for decode_us in 0..=1_024 {
        timings.add(&CaptureTiming {
            decode_us: Some(decode_us),
            ..CaptureTiming::default()
        });
    }
    timings.add(&CaptureTiming {
        acib_request_ms: Some(u64::MAX),
        ..CaptureTiming::default()
    });
    let outcome = timings
        .outcome(ALIAS, CapturePurpose::Run)
        .expect("a summary");
    assert_eq!(
        outcome.value("capture_measures"),
        Some(&json!([
            measure("decode_us", 1_025, [0, 512, 974, 1_024]),
            measure("acib_request_ms", 1, [i64::MAX.unsigned_abs(); 4]),
        ]))
    );
}
