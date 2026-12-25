// SPDX-License-Identifier: AGPL-3.0-only

//! PERF-TICK-ORDER (the coordinator's ruling; `contracts/performance-control.md`, "A tick's
//! time"), the host's half: a performance tick whose clock was read before another thread's record
//! was taken in ends no Runtime; the tick takes the record's time. The host is #503 PERF-GATE-T's
//! (`gate_503_perf_gate::wiring_host`): its performance loop held, its records stamped by its
//! manual clock, which the test moves. The test hands each tick the time its clock read; no wall
//! clock is read and nothing sleeps.

use super::gate_503_perf_gate::{
    EMULATOR, SLOW_TAP_US, TICK_MS, UnreadableProcesses, append_input, directive_of, later,
    wiring_host,
};
use super::*;
use actingcommand_contract::{EventAction, PerformancePayload};
use actingcommand_host_metrics::{HostSample, HostSampler, ProcessLoadThresholds};
use std::sync::Mutex;

/// Host samples taken at the time each tick asks for, which it keeps: the tick's own time.
struct AskedAt(Arc<Mutex<Vec<u64>>>);

impl HostSampler for AskedAt {
    fn sample(
        &mut self,
        observed_at_unix_ms: u64,
        owned_processes: &BTreeMap<u32, String>,
        top_process_count: usize,
        thresholds: ProcessLoadThresholds,
    ) -> Result<HostSample, actingcommand_contract::outcome::Code> {
        self.0
            .lock()
            .expect("the times asked for")
            .push(observed_at_unix_ms);
        UnreadableProcesses.sample(
            observed_at_unix_ms,
            owned_processes,
            top_process_count,
            thresholds,
        )
    }
}

/// The incident's order, twice: the tick reads its clock, another thread's record is stamped 1 ms
/// later and taken in, then the tick reads the monitor. Neither tick fails; each is taken at the
/// record's time, and the controller reads the record at it: the second low score raises the level
/// with that time. A later tick whose clock is past every record is taken at its own time. No
/// record is lost and the monitor degrades by nothing.
#[test]
fn tick_order_1_a_tick_whose_clock_was_read_before_a_record_takes_the_records_time() {
    let root = TempDir::new().expect("tempdir");
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let (host, emulator, _) = wiring_host(&root, &clock);
    let asked = Arc::new(Mutex::new(Vec::new()));
    host.replace_capacity_sampler_for_test(Box::new(AskedAt(Arc::clone(&asked))))
        .expect("the sampler that keeps the times asked for");
    let ids = IdentifierIssuer::new().expect("identifiers");

    let first = later(&clock, 10_000);
    append_input(&host, &ids, emulator, EventAction::InputTap, SLOW_TAP_US);
    host.sample_performance_for_test(first - 1)
        .expect("a tick whose clock was read before the record");
    assert_eq!(
        directive_of(&host, EMULATOR).level,
        PerformanceControlLevel::Normal
    );

    let second = later(&clock, TICK_MS);
    append_input(&host, &ids, emulator, EventAction::InputTap, SLOW_TAP_US);
    host.sample_performance_for_test(second - 1)
        .expect("a second tick whose clock was read before the record");
    assert_eq!(
        directive_of(&host, EMULATOR).level,
        PerformanceControlLevel::DispatchPaused
    );

    let third = later(&clock, TICK_MS);
    host.sample_performance_for_test(third)
        .expect("a tick whose clock is past every record");
    assert_eq!(
        *asked.lock().expect("the times asked for"),
        [first, second, third]
    );

    let context = host
        .performance_context_for_test(EMULATOR, third)
        .expect("the emulator's context");
    assert_eq!(context.sample_count, 3);
    assert_eq!(context.max_touch_response_us, Some(SLOW_TAP_US));
    let events = host
        .query_persisted_events_for_test(EventQuery::default())
        .expect("ledger events");
    let transitions = events
        .iter()
        .filter_map(|event| match event.payload() {
            EventPayload::Performance(PerformancePayload::BalanceChanged(payload)) => Some((
                payload.observed_at_unix_ms(),
                payload.level(),
                payload.host_responsiveness_basis_points(),
            )),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        transitions,
        vec![(second, PerformanceControlLevel::DispatchPaused, Some(960))]
    );
    assert!(
        !events
            .iter()
            .any(|event| event.event_type() == EventType::PerformanceMonitorDegraded),
        "the monitor took every record and every sample"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}
