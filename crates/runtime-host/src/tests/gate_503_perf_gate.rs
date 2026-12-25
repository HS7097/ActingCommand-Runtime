// SPDX-License-Identifier: AGPL-3.0-only

//! #503 PERF-GATE (0.12.133; the coordinator's rulings of 12-05, 7, 10 and 11), the host's half:
//! an automatic emulator start that waits at its start gate for commit (#503 MEM) holds its
//! instance's key, renewed and with no deadline, and that no longer keeps the global level up once
//! it was raised to ShutdownRequested; back at Normal the other instance's dispatch is let through
//! again, and the start itself still waits.
//!
//! Each host is #503 MEM's (`gate_503_mem::mem_host`: the commit seam, here always 8 GiB available,
//! below the reserve; the Runtime's manual clock, which no test moves, so the waiting key never
//! lapses; internet access; instances emulator-controlled from their start) with no performance
//! monitor, so no loop of its own takes a tick. A test takes each tick's reads from a monitor of
//! its own (host samples scripted at the times it asks for, the pipeline samples it records) and
//! hands them to the host's step of that tick (`performance_tick_for_test`), as the monitor's tick
//! hands its own. Every time is an explicit unix ms before the manual clock's; nothing sleeps.
//!
//! #503 PERF-GATE-T (0.12.134; the coordinator's rulings of 12-05, 13) adds the host's own monitor
//! and its own tick. Each of these hosts runs the performance monitor with its loop held
//! (`with_performance_ticks_held_for_test`), so no tick of the wall clock reads the monitor: the
//! test takes each tick (`sample_performance_for_test`), or reads the monitor as a tick reads it
//! (`performance_control_observation_for_test`), at the times it names. Test 10: the admitted
//! dispatch's half of ruling 10, on the policy fixture's instance whose dispatch is admitted and
//! unsettled while no lease holds it, the monitor's sampler answering nothing. Test 11: the host's
//! judgement of a tap and of a handset, from the persisted records appended through the host's own
//! append on an emulator instance and on a bound handset, each stamped by the host's manual clock,
//! which the test moves.

use super::gate_369_s6c::{GATE_WAIT, stop};
use super::gate_398_rd1b::{bound, resolved_handset};
use super::gate_503_mem::{mem_host, scripted_commit};
use super::gate_idle1p::{emulator_starts, x_state};
use super::*;
use crate::codes::HostCode;
use crate::performance::{PerformanceMonitor, PipelineActivity};
use crate::{PolicyDispatchAdmission, PolicyTrigger};
use actingcommand_contract::{
    AuditInput, CapturePayloadDraft, EventAction, EventLinksDraft, InputPayloadDraft,
};
use actingcommand_host_metrics::{
    HostMetric, HostSample, HostSampler, ProcessLoadThresholds, ProcessMetricCoverage,
};
use serde_json::json;

/// The instance whose configured start waits at the start gate, its key in hand.
const WAITING: &str = "perf.instance.waiting";
/// Another instance, whose dispatch the level gates.
const OTHER: &str = "perf.instance.other";
const GIB: u64 = 1 << 30;
/// The first of the samples that raise the level.
const RISE_AT: u64 = POLICY_NOW_UNIX_MS - 200_000;
/// Twelve samples scored 960, two a level (the controller's own hysteresis): the last, at
/// `RISE_AT + 22 000`, raises the level to ShutdownRequested.
const RISE_SAMPLES: u64 = 12;
pub(super) const TICK_MS: u64 = 2_000;

/// The incident's host samples: taken at the time the monitor asks for, their process metrics
/// unreadable, so the third-party pressure stays unknown.
pub(super) struct UnreadableProcesses;

impl HostSampler for UnreadableProcesses {
    fn sample(
        &mut self,
        observed_at_unix_ms: u64,
        _owned_processes: &BTreeMap<u32, String>,
        _top_process_count: usize,
        _thresholds: ProcessLoadThresholds,
    ) -> Result<HostSample, actingcommand_contract::outcome::Code> {
        Ok(HostSample {
            observed_at_unix_ms,
            cpu_total_basis_points: 2_000,
            cpu_per_core_basis_points: vec![2_000],
            ram_used_basis_points: 4_000,
            disk_queue_depth_milli: Some(500),
            disk_latency_micros: Some(1_000),
            gpu_basis_points: None,
            foreground: None,
            owned_processes: Vec::new(),
            third_party_high_load: Vec::new(),
            process_coverage: ProcessMetricCoverage {
                enumerated_processes: 100,
                sampled_processes: 1,
                audited_protected_processes_excluded: 0,
                unconfirmed_access_denied_processes: 99,
                unexpectedly_inaccessible_processes: 0,
                readable_basis_points: 100,
            },
            unavailable_metrics: vec![
                HostMetric::Gpu,
                HostMetric::ForegroundProcess,
                HostMetric::ProcessCpu,
                HostMetric::ProcessRam,
                HostMetric::ProcessIo,
            ],
        })
    }
}

/// A sampler no test here asks: its monitor takes no host sample.
struct NoSample;

impl HostSampler for NoSample {
    fn sample(
        &mut self,
        _observed_at_unix_ms: u64,
        _owned_processes: &BTreeMap<u32, String>,
        _top_process_count: usize,
        _thresholds: ProcessLoadThresholds,
    ) -> Result<HostSample, actingcommand_contract::outcome::Code> {
        unreachable!("the monitor takes no host sample")
    }
}

/// A host of WAITING and OTHER whose configured start of WAITING holds the start turn and
/// WAITING's key at the start gate (the commit stays short); with WAITING's fake device.
fn waiting_host(root: &TempDir) -> (RuntimeHost, Arc<FakeState>) {
    let (waiting, other) = (instance_id(), instance_id());
    let (waiting_state, other_state) = (x_state(), x_state());
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let commit = scripted_commit(Vec::new(), 8 * GIB);
    let host = mem_host(
        root,
        &[
            (WAITING, waiting, &waiting_state),
            (OTHER, other, &other_state),
        ],
        &[WAITING],
        &clock,
        &commit,
        |config| config,
    );
    stop(&host, WAITING, 5_031);
    assert_eq!(host.enqueue_emulator_autostart().expect("enqueue"), 1);
    host.emulator_autostart_reports()
        .await_lines_for_test(
            |lines| {
                lines.iter().any(|line| {
                    line.is(HostCode::EmulatorAutostartCommitShort)
                        && line.value("alias") == Some(&json!(WAITING))
                })
            },
            GATE_WAIT,
        )
        .expect("the configured start holds its key at the start gate");
    (host, waiting_state)
}

fn directive(host: &RuntimeHost) -> PerformanceControlDirective {
    directive_of(host, OTHER)
}

pub(super) fn directive_of(
    host: &RuntimeHost,
    instance_alias: &str,
) -> PerformanceControlDirective {
    host.performance_control_directive(instance_alias)
        .expect("the instance's directive")
}

/// Raises the global level to ShutdownRequested as the incident did; the other instance's
/// dispatch is then deferred and its business leases refused.
fn raise_to_shutdown(host: &RuntimeHost) {
    raise_to_shutdown_of(host, OTHER);
}

/// Raises the global level to ShutdownRequested as the incident did, twelve samples scored 960;
/// `instance_alias`'s dispatch is then deferred and its business leases refused.
fn raise_to_shutdown_of(host: &RuntimeHost, instance_alias: &str) {
    for index in 0..RISE_SAMPLES {
        host.observe_performance_control_for_test(PerformanceControlObservation {
            observed_at_unix_ms: RISE_AT + index * TICK_MS,
            host_responsiveness_basis_points: Some(960),
            third_party_pressure_basis_points: None,
            foreground_fullscreen: false,
        })
        .expect("a low score");
    }
    let raised = directive_of(host, instance_alias);
    assert_eq!(raised.level, PerformanceControlLevel::ShutdownRequested);
    assert!(raised.suspend_requested && raised.shutdown_requested);
}

/// The other instance's level after each of eighteen ticks that each count as a recovery sample:
/// three a level, the 4 s cooldown passed, one level a transition.
fn stepping_down() -> Vec<PerformanceControlLevel> {
    let steps = [
        PerformanceControlLevel::ShutdownRequested,
        PerformanceControlLevel::Suspended,
        PerformanceControlLevel::QosReduced,
        PerformanceControlLevel::YieldRequested,
        PerformanceControlLevel::Throttled,
        PerformanceControlLevel::DispatchPaused,
        PerformanceControlLevel::Normal,
    ];
    (0..18_usize).map(|index| steps[(index + 1) / 3]).collect()
}

/// Back at Normal: the other instance's dispatch and its leases are let through again, and the
/// configured start still waits for commit, its key in hand (ruling 11).
fn assert_let_through(host: RuntimeHost, waiting_state: &FakeState) {
    let normal = directive(&host);
    assert_eq!(normal.level, PerformanceControlLevel::Normal);
    assert!(!normal.suspend_requested && !normal.shutdown_requested);
    assert_eq!(emulator_starts(waiting_state), 0);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

/// Ruling 10, scenario six (the host's half): no tick has a fresh host sample; WAITING's key is
/// held throughout. While the newest pipeline sample (the last low score's) lies within 60 000 ms
/// the key counts as owned work and no tick moves the level; past it the key no longer counts,
/// and the ticks bring the level back to Normal under the controller's hysteresis.
#[test]
fn perf_gate_6_a_held_key_keeps_the_level_only_while_a_pipeline_sample_is_within_60_000_ms() {
    let root = TempDir::new().expect("tempdir");
    let (host, waiting_state) = waiting_host(&root);
    raise_to_shutdown(&host);
    let newest = RISE_AT + (RISE_SAMPLES - 1) * TICK_MS;
    let mut monitor =
        PerformanceMonitor::enabled(PerformanceMonitorConfig::default(), Ok(Box::new(NoSample)))
            .expect("monitor");
    monitor
        .record_pipeline_signal(
            PipelinePerformanceSignal::new(WAITING, newest, 100).expect("a pipeline sample"),
        )
        .expect("the newest pipeline sample");
    let tick = |monitor: &mut PerformanceMonitor, at: u64| {
        let observation = monitor
            .control_observation(at)
            .expect("the controller's read");
        assert_eq!(observation, None, "no fresh sample at {at}");
        let pipeline: PipelineActivity = monitor
            .pipeline_activity(at)
            .expect("the pipeline's activity");
        host.performance_tick_for_test(at, observation, pipeline)
            .expect("the tick's control step");
    };

    let mut at = newest;
    while at < newest + 60_000 {
        at += TICK_MS;
        tick(&mut monitor, at);
        assert_eq!(
            directive(&host).level,
            PerformanceControlLevel::ShutdownRequested,
            "{} ms after the newest pipeline sample",
            at - newest
        );
    }
    assert_eq!(at, newest + 60_000);
    let mut levels = Vec::new();
    for _ in 0..18 {
        at += TICK_MS;
        tick(&mut monitor, at);
        levels.push(directive(&host).level);
    }
    assert_eq!(levels, stepping_down());
    assert_let_through(host, &waiting_state);
}

/// Rulings 7 and 11, scenario seven: the incident's host. WAITING's key is held at the start gate
/// and the level was raised to ShutdownRequested; every tick then has a fresh host sample whose
/// process metrics could not be read, and no score. Each tick is a recovery sample whatever the
/// held key: the level steps back to Normal, the other instance is let through again, and the
/// configured start still waits.
#[test]
fn perf_gate_7_a_key_held_at_the_start_gate_keeps_no_level_up_and_the_other_is_let_through() {
    let root = TempDir::new().expect("tempdir");
    let (host, waiting_state) = waiting_host(&root);
    raise_to_shutdown(&host);
    let mut monitor = PerformanceMonitor::enabled(
        PerformanceMonitorConfig::default(),
        Ok(Box::new(UnreadableProcesses)),
    )
    .expect("monitor");
    let mut levels = Vec::new();
    for index in 0..18 {
        let at = RISE_AT + (RISE_SAMPLES + index) * TICK_MS;
        monitor.tick(at).expect("a host sample");
        let observation = monitor
            .control_observation(at)
            .expect("the controller's read");
        assert!(
            observation.as_ref().is_some_and(|observation| {
                observation.host_responsiveness_basis_points.is_none()
                    && observation.third_party_pressure_basis_points.is_none()
            }),
            "at {at}: {observation:?}"
        );
        let pipeline = monitor
            .pipeline_activity(at)
            .expect("the pipeline's activity");
        host.performance_tick_for_test(at, observation, pipeline)
            .expect("the tick's control step");
        levels.push(directive(&host).level);
    }
    assert_eq!(levels, stepping_down());
    assert_let_through(host, &waiting_state);
}

// ---- #503 PERF-GATE-T (0.12.134; the coordinator's rulings of 12-05, 13).

/// The emulator instance of the wiring host: its ADB endpoint bound, no handset.
pub(super) const EMULATOR: &str = "perf.instance.emulator";
/// The bound handset of the wiring host.
const HANDSET: &str = "perf.instance.handset";
/// The handset's neutral fake serial, distinct from the other test modules' so the process-wide
/// label of each stays its own.
const HANDSET_SERIAL: &str = "TESTSERIAL0503";
/// The incident's swipe on an emulator, in microseconds: the gesture's own declared span.
const SWIPE_US: u64 = 1_044_781;
/// The incident's slow tap on an emulator: 960 against the 100 ms target.
pub(super) const SLOW_TAP_US: u64 = 1_041_466;
/// The incident's tap on a handset: 794 against the 100 ms target, were it scored.
const HANDSET_TAP_US: u64 = 1_258_038;
/// A slow acquisition: 6 184 against the 250 ms target, on an instance whose frames score.
const SLOW_ACQUIRE_US: u64 = 404_257;
/// The time between two records of the wiring test, within the control freshness window.
const STEP_MS: u64 = 1_000;

/// A sampler that answers no sample: the monitor's first three ticks record its failure and stop
/// sampling, as a sampler that stopped does, so no tick has a fresh host sample.
struct StoppedSampler;

impl HostSampler for StoppedSampler {
    fn sample(
        &mut self,
        _observed_at_unix_ms: u64,
        _owned_processes: &BTreeMap<u32, String>,
        _top_process_count: usize,
        _thresholds: ProcessLoadThresholds,
    ) -> Result<HostSample, actingcommand_contract::outcome::Code> {
        Err(HostCode::PerformanceSamplerUnavailable.code())
    }
}

/// A host of the policy fixture's instance on the Runtime's manual clock, the performance monitor
/// on with its loop held and its sampler stopped. The fixture's dispatch is admitted and its lease
/// ended as its agent ends one, so the dispatch stays admitted and unsettled while no lease holds
/// the instance and none waits for it.
fn admitted_dispatch_host(root: &TempDir) -> RuntimeHost {
    let host = RuntimeHost::start(
        config(root)
            .with_runtime_clock(Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0)))
            .with_performance_monitor(PerformanceMonitorConfig::default())
            .with_performance_ticks_held_for_test(),
        Arc::new(FakeProvider::one(
            POLICY_INSTANCE_ALIAS,
            instance_id(),
            Arc::new(FakeState::default()),
        )),
    )
    .expect("runtime host");
    host.replace_capacity_sampler_for_test(Box::new(StoppedSampler))
        .expect("the stopped sampler");
    host.activate_policy_catalog(&policy_sources(1))
        .expect("activate the policy catalog");
    let (_, intent, reasons) = evaluated_policy_dispatch(&host, PolicyTrigger::FactsChanged);
    record_policy_approval(&host, &intent);
    let PolicyDispatchAdmission::Granted { context } = host
        .admit_policy_dispatch(&intent, &reasons, &policy_context(&host, &intent))
        .expect("the admission")
    else {
        panic!("a granted admission");
    };
    host.release_policy_dispatch_lease_for_test(&context)
        .expect("end the dispatch's lease");
    assert_eq!(
        host.instance_claims_for_test(POLICY_INSTANCE_ALIAS)
            .expect("the instance's claims"),
        (None, Vec::new()),
        "no lease holds the instance and no claim waits"
    );
    host
}

/// Ruling 10, scenario six, the admitted dispatch's half: no lease holds the instance, its
/// dispatch is admitted and unsettled, the level was raised to ShutdownRequested, and the
/// monitor's sampler answers nothing, so no tick has a fresh host sample. Every tick is the host's
/// own (`sample_performance`). While the newest pipeline sample lies within 60 000 ms the dispatch
/// counts as owned work and no tick moves the level; past it the dispatch no longer counts, and the
/// ticks bring the level back to Normal under the controller's hysteresis.
#[test]
fn perf_gate_10_an_admitted_dispatch_without_a_lease_keeps_the_level_only_while_a_pipeline_sample_is_within_60_000_ms()
 {
    let root = TempDir::new().expect("tempdir");
    let host = admitted_dispatch_host(&root);
    raise_to_shutdown_of(&host, POLICY_INSTANCE_ALIAS);
    let newest = RISE_AT + (RISE_SAMPLES - 1) * TICK_MS;
    host.record_pipeline_performance(
        PipelinePerformanceSignal::new(POLICY_INSTANCE_ALIAS, newest, 100)
            .expect("a pipeline sample"),
    )
    .expect("the newest pipeline sample");

    let mut at = newest;
    while at < newest + 60_000 {
        at += TICK_MS;
        host.sample_performance_for_test(at)
            .expect("the host's performance tick");
        assert_eq!(
            directive_of(&host, POLICY_INSTANCE_ALIAS).level,
            PerformanceControlLevel::ShutdownRequested,
            "{} ms after the newest pipeline sample",
            at - newest
        );
    }
    assert_eq!(at, newest + 60_000);
    let mut levels = Vec::new();
    for _ in 0..18 {
        at += TICK_MS;
        host.sample_performance_for_test(at)
            .expect("the host's performance tick");
        levels.push(directive_of(&host, POLICY_INSTANCE_ALIAS).level);
    }
    assert_eq!(levels, stepping_down());
    let normal = directive_of(&host, POLICY_INSTANCE_ALIAS);
    assert!(!normal.suspend_requested && !normal.shutdown_requested);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

/// A host of EMULATOR (its ADB endpoint bound, no handset) and HANDSET (a bound handset) on the
/// Runtime's manual clock `clock`, which stamps every record, the performance monitor on with its
/// loop held; with each instance's registered identifier.
pub(super) fn wiring_host(
    root: &TempDir,
    clock: &Arc<ManualRuntimeClock>,
) -> (RuntimeHost, InstanceId, InstanceId) {
    let (emulator, handset) = (instance_id(), instance_id());
    let provider = FakeProvider::from_entries([
        (
            EMULATOR.to_owned(),
            emulator,
            Arc::new(FakeState::default()),
        ),
        (HANDSET.to_owned(), handset, Arc::new(FakeState::default())),
    ])
    .with_resolved_for(
        EMULATOR,
        ResolvedExecutionInstance::new(emulator, "127.0.0.1:16384").with_adb_endpoint(
            actingcommand_execution_kernel::ResolvedAdbEndpoint::new("127.0.0.1", 16384, false),
        ),
    )
    .with_resolved_for(
        HANDSET,
        resolved_handset(HANDSET, handset, bound(HANDSET, HANDSET_SERIAL)),
    );
    let host = RuntimeHost::start(
        config(root)
            .with_runtime_clock(clock.clone())
            .with_performance_monitor(PerformanceMonitorConfig::default())
            .with_performance_ticks_held_for_test(),
        Arc::new(provider),
    )
    .expect("the host of an emulator and a handset");
    (host, emulator, handset)
}

/// The links of one record of the registered `instance`: the instance and an action of its own.
fn record_links(ids: &IdentifierIssuer, instance: InstanceId) -> EventLinksDraft {
    EventLinksDraft::default()
        .with_instance_id(ids.issue_registered_instance(instance))
        .with_action_id(ids.mint_action_id().expect("an action"))
}

/// One `input.committed` of `instance` through the host's own append: `action`, its backend
/// response `touch_response_us`.
pub(super) fn append_input(
    host: &RuntimeHost,
    ids: &IdentifierIssuer,
    instance: InstanceId,
    action: EventAction,
    touch_response_us: u64,
) {
    host.append_pipeline_event_for_test(
        EventSource::Runtime,
        OriginModule::Runtime,
        record_links(ids, instance),
        InputPayloadDraft::committed_with_touch_response(
            action,
            EffectDisposition::Performed,
            Some(touch_response_us),
            AuditInput::new(),
        ),
    )
    .expect("the input's record");
}

/// One frame of `instance` through the host's own append: its `capture.requested` and its
/// `capture.completed`, the frame acquired in `capture_acquire_us`.
fn append_frame(
    host: &RuntimeHost,
    ids: &IdentifierIssuer,
    instance: InstanceId,
    capture_acquire_us: u64,
) {
    let links = record_links(ids, instance).with_frame_id(ids.mint_frame_id().expect("a frame"));
    host.append_pipeline_event_for_test(
        EventSource::Device,
        OriginModule::Capture,
        links.clone(),
        CapturePayloadDraft::requested(EventAction::CaptureObserve, AuditInput::new()),
    )
    .expect("the frame's request");
    host.append_pipeline_event_for_test(
        EventSource::Device,
        OriginModule::Capture,
        links,
        CapturePayloadDraft::completed_with_capture_acquire(
            EventAction::CaptureObserve,
            EffectDisposition::Performed,
            1280,
            720,
            Some(capture_acquire_us),
            AuditInput::new(),
        ),
    )
    .expect("the frame's completion");
}

/// Moves the Runtime's manual clock `ms` on; answers its time, the next record's.
pub(super) fn later(clock: &ManualRuntimeClock, ms: u64) -> u64 {
    clock.advance(ms);
    clock.sample().expect("the manual clock").unix_ms
}

/// The score the host's own monitor reads for the controller at `at`, as a tick reads it: `None`
/// when no fresh record scores.
fn score_at(host: &RuntimeHost, at: u64) -> Option<u16> {
    host.performance_control_observation_for_test(at)
        .expect("the host monitor's read")
        .and_then(|observation| observation.host_responsiveness_basis_points)
}

/// Rulings 1 and 2, the host's half: on a host of an emulator instance and a bound handset, the
/// records appended through the host's own append reach its monitor judged by the host, the tap by
/// the record's action and the handset by the instance's registration. Read after each record, as
/// a tick reads the monitor: the emulator's swipe scores nothing, the handset's tap and frame score
/// nothing, the emulator's slow tap scores 960 and its slow frame 6 184. Every span stays in its
/// instance's context, and the monitor records no failure.
#[test]
fn perf_gate_11_the_host_scores_an_emulators_slow_tap_and_frame_and_no_swipe_or_handset_span() {
    let root = TempDir::new().expect("tempdir");
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let (host, emulator, handset) = wiring_host(&root, &clock);
    let ids = IdentifierIssuer::new().expect("identifiers");
    // Past the control freshness window of anything the start recorded.
    let at = later(&clock, 10_000);
    assert_eq!(score_at(&host, at), None, "before the first record");

    let at = later(&clock, STEP_MS);
    append_input(&host, &ids, emulator, EventAction::InputSwipe, SWIPE_US);
    assert_eq!(score_at(&host, at), None, "the emulator's swipe");

    let at = later(&clock, STEP_MS);
    append_input(&host, &ids, handset, EventAction::InputTap, HANDSET_TAP_US);
    assert_eq!(score_at(&host, at), None, "the handset's tap");

    let at = later(&clock, STEP_MS);
    append_frame(&host, &ids, handset, SLOW_ACQUIRE_US);
    assert_eq!(score_at(&host, at), None, "the handset's frame");

    let at = later(&clock, STEP_MS);
    append_input(&host, &ids, emulator, EventAction::InputTap, SLOW_TAP_US);
    assert_eq!(score_at(&host, at), Some(960), "the emulator's slow tap");

    let at = later(&clock, STEP_MS);
    append_frame(&host, &ids, emulator, SLOW_ACQUIRE_US);
    assert_eq!(
        score_at(&host, at),
        Some(6_184),
        "the emulator's slow frame"
    );

    let emulator_context = host
        .performance_context_for_test(EMULATOR, at)
        .expect("the emulator's context");
    assert_eq!(emulator_context.max_touch_response_us, Some(SWIPE_US));
    assert_eq!(
        emulator_context.max_capture_acquire_us,
        Some(SLOW_ACQUIRE_US)
    );
    let handset_context = host
        .performance_context_for_test(HANDSET, at)
        .expect("the handset's context");
    assert_eq!(handset_context.max_touch_response_us, Some(HANDSET_TAP_US));
    assert_eq!(
        handset_context.max_capture_acquire_us,
        Some(SLOW_ACQUIRE_US)
    );
    let degraded = host
        .query_persisted_events_for_test(EventQuery::default())
        .expect("ledger events")
        .iter()
        .filter(|event| event.event_type() == EventType::PerformanceMonitorDegraded)
        .count();
    assert_eq!(degraded, 0, "the monitor took every record");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}
