// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #513 (`contracts/runtime-config.md`, Key table; since 0.12.197), the host's half: a
//! `ConfigureSettings` of the capacity thresholds, of the frame classes' dedup switches or of the
//! performance monitor's sampling period is in force without a restart, and clearing it as well.
//!
//! - The thresholds (`contracts/capacity-admission.md`, "Changing the thresholds"): once the request
//!   is answered, a business admission, a lease and the Artifact store's bytes are decided by the
//!   new pair, with no tick of the monitor's loop between them, whichever way it moved; a refused
//!   change and an unchanged pair sample nothing. A change of any other key, or one that leaves the
//!   pair as it was, is answered while the monitor's lock is held, as a sample of slow disks holds
//!   it. A start checks its capacity by the file's pair first and by the restored one before it is
//!   ready; a file that changed the pair supersedes it.
//! - The sampling period (`contracts/performance-control.md`, "The sampling period"): the next tick
//!   takes it for the sleep after it, its capacity sample stays fresh for two of it, and the
//!   controller's window follows it from the tick after, so no sample is stale or fresh by a period
//!   it was not taken in.
//! - The dedup switches: what the cleaner's next pass begins with. The passes themselves are
//!   `host/frame_retention/tests/gate_513_hot2.rs`.
//!
//! Each host's performance loop is held; the test takes each tick at the time of the Runtime's
//! manual clock, which it moves, and says how much space is free. Nothing sleeps.

use super::gate_503_perf_gate::{SLOW_TAP_US, UnreadableProcesses, directive_of, later};
use super::*;
use crate::performance::PerformanceMonitor;
use actingcommand_contract::{
    CapacityAdmissionOutcome, CapacityThresholds, ConfigParameter, ConfigParameterSource,
    ConfigSettingChange, FactScalar, PerformanceCapacitySample, PerformancePayload,
    RuntimeConfigManifest,
};
use actingcommand_host_metrics::{
    CapacitySample, CapacityTarget, HostSample, HostSampler, ProcessLoadThresholds,
};
use actingcommand_ledger::FrameRetentionSwitches;
use actingcommand_runtime_config::capacity_thresholds::{HARD_BYTES, SOFT_BYTES};
use actingcommand_runtime_config::frame_retention::{DEDUP_ERROR, DEDUP_LAB};
use actingcommand_runtime_config::performance::monitor::{MonitorSettings, SAMPLE_INTERVAL_MS};
use actingcommand_runtime_config::{DefaultsFile, mechanism_rows, render_parameters};
use serde_json::{Value, json};

const ALIAS: &str = "node.a";
pub(super) const MIB: u64 = 1024 * 1024;

// The thresholds, the volumes, the file layer and the settings are also the closed gate's tests'
// (`gate_capacity_closed.rs`, `gate_486_asleep/capacity_closed.rs`).
pub(super) const fn pair(hard: u64, soft: u64) -> CapacityThresholds {
    CapacityThresholds {
        hard_bytes: hard * MIB,
        soft_bytes: soft * MIB,
    }
}

/// The configuration file's thresholds: 6 MiB free is under pressure and refused nothing.
const FILE: CapacityThresholds = pair(4, 8);
const FREE: u64 = 6 * MIB;

/// A host sampler whose every volume has the free bytes the test names, and whose host samples are
/// taken at the time each tick asks for.
pub(super) struct Volumes(pub(super) Arc<AtomicU64>);

impl HostSampler for Volumes {
    fn sample_capacity(&mut self, targets: &[CapacityTarget]) -> Vec<CapacitySample> {
        let free = self.0.load(Ordering::Acquire);
        actingcommand_host_metrics::sample_capacity(targets)
            .into_iter()
            .map(|mut sample| {
                if sample.available_bytes.is_ok() {
                    sample.available_bytes = Ok(free);
                }
                sample
            })
            .collect()
    }

    fn sample(
        &mut self,
        observed_at_unix_ms: u64,
        owned_processes: &BTreeMap<u32, String>,
        top_process_count: usize,
        thresholds: ProcessLoadThresholds,
    ) -> Result<HostSample, actingcommand_contract::outcome::Code> {
        UnreadableProcesses.sample(
            observed_at_unix_ms,
            owned_processes,
            top_process_count,
            thresholds,
        )
    }
}

/// The file layer actingd reports: the file's thresholds, and the other three keys' defaults.
pub(super) fn manifest(file: CapacityThresholds) -> RuntimeConfigManifest {
    let bytes = |bytes: u64| FactScalar::Integer(i64::try_from(bytes).expect("bytes"));
    let mut parameters = [
        (
            DEDUP_ERROR,
            FactScalar::Boolean(true),
            ConfigParameterSource::Default,
        ),
        (
            DEDUP_LAB,
            FactScalar::Boolean(false),
            ConfigParameterSource::Default,
        ),
        (
            SAMPLE_INTERVAL_MS,
            FactScalar::DurationMs(2_000),
            ConfigParameterSource::Default,
        ),
        (
            HARD_BYTES,
            bytes(file.hard_bytes),
            ConfigParameterSource::Explicit,
        ),
        (
            SOFT_BYTES,
            bytes(file.soft_bytes),
            ConfigParameterSource::Explicit,
        ),
    ]
    .into_iter()
    .map(|(key, value, source)| ConfigParameter {
        key: key.to_owned(),
        value,
        source,
        settable: false,
    })
    .collect::<Vec<_>>();
    actingcommand_runtime_config::annotate_settable(&mut parameters)
        .expect("every key is in the key table");
    RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters,
    }
}

fn start(
    root: &TempDir,
    instance: InstanceId,
    clock: &Arc<ManualRuntimeClock>,
    file: CapacityThresholds,
) -> RuntimeHost {
    RuntimeHost::start(
        config(root)
            .with_runtime_clock(clock.clone())
            .with_capacity_thresholds(file)
            .with_performance_monitor(PerformanceMonitorConfig::default())
            .with_performance_ticks_held_for_test()
            .with_config_manifest(manifest(file)),
        Arc::new(FakeProvider::one(
            ALIAS,
            instance,
            Arc::new(FakeState::default()),
        )),
    )
    .expect("runtime host")
}

fn sample_free(host: &RuntimeHost, free: u64) {
    host.replace_capacity_sampler_for_test(Box::new(Volumes(Arc::new(AtomicU64::new(free)))))
        .expect("the volumes' free space");
}

/// One request that sets each key to its value, or clears it.
fn configure(
    client: &mut TestClient,
    changes: &[(&str, Option<Value>)],
) -> actingcommand_contract::RuntimeReceipt {
    let request = client.request(RuntimeOperation::ConfigureSettings {
        changes: changes
            .iter()
            .map(|(key, value)| ConfigSettingChange {
                key: (*key).to_owned(),
                value: value.clone(),
            })
            .collect(),
        expected_version: None,
    });
    client.send(&request)
}

pub(super) fn set(client: &mut TestClient, changes: &[(&str, Option<Value>)]) {
    let receipt = configure(client, changes);
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
}

pub(super) fn set_pair(client: &mut TestClient, pair: CapacityThresholds) {
    set(
        client,
        &[
            (HARD_BYTES, Some(json!(pair.hard_bytes))),
            (SOFT_BYTES, Some(json!(pair.soft_bytes))),
        ],
    );
}

/// What new work, and one new byte of an Artifact in the state root, are answered now.
fn decided(
    host: &RuntimeHost,
    root: &TempDir,
) -> (CapacityAdmissionOutcome, CapacityAdmissionOutcome) {
    let business = host.admit_capacity_for_test().unwrap_or_else(|refused| {
        assert_eq!(refused.code(), "capacity_admission_refused");
        assert!(!refused.is_fatal());
        refused
            .lifecycle
            .capacity
            .clone()
            .expect("the refusal's decision")
    });
    let bytes = host
        .admit_artifact_bytes_for_test(root.path(), 1)
        .expect("the Artifact store's answer");
    for decision in [&business, &bytes] {
        decision.validate().expect("a valid decision");
    }
    (business.admission_result, bytes.admission_result)
}

/// The capacity samples this start recorded, in ledger order.
pub(super) fn recorded(host: &RuntimeHost) -> Vec<PerformanceCapacitySample> {
    let owner_epoch = host.runtime_info().owner_epoch();
    host.query_persisted_events_for_test(EventQuery {
        event_type: Some(EventType::PerformanceSummary),
        ..EventQuery::default()
    })
    .expect("the recorded summaries")
    .iter()
    .filter_map(|event| match event.payload() {
        EventPayload::Performance(PerformancePayload::Summary(payload)) => {
            payload.capacity().cloned()
        }
        _ => None,
    })
    .filter(|sample| sample.owner_epoch == owner_epoch)
    .collect()
}

fn thresholds(host: &RuntimeHost) -> Vec<CapacityThresholds> {
    recorded(host)
        .iter()
        .map(|sample| sample.thresholds)
        .collect()
}

#[test]
fn hot2_changed_thresholds_decide_every_admission_once_the_request_is_answered() {
    use CapacityAdmissionOutcome::{Allowed, HardPressure, SoftPressure};
    let root = TempDir::new().expect("tempdir");
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let host = start(&root, instance_id(), &clock, FILE);
    sample_free(&host, FREE);
    let mut client = TestClient::connect(&host);
    assert_eq!(decided(&host, &root), (SoftPressure, SoftPressure));
    let before = recorded(&host).len();

    // Raised past the free space: refused from here on, a lease too.
    let raised = pair(7, 16);
    set_pair(&mut client, raised);
    assert_eq!(decided(&host, &root), (HardPressure, HardPressure));
    let holder = client.ids.mint_holder_id().expect("holder id");
    let request = client.request(RuntimeOperation::acquire_lease(ALIAS, holder));
    let receipt = client.send(&request);
    assert_eq!(receipt.state(), RuntimeReceiptState::Denied, "{receipt:?}");
    assert_eq!(
        receipt.outcome().code().as_str(),
        "capacity_admission_refused"
    );
    // One sample recorded for the change; the same pair again, and a pair refused, record none.
    assert_eq!(recorded(&host).len(), before + 1);
    assert_eq!(thresholds(&host).last(), Some(&raised));
    set_pair(&mut client, raised);
    let refused = configure(&mut client, &[(HARD_BYTES, Some(json!(raised.soft_bytes)))]);
    assert_eq!(refused.state(), RuntimeReceiptState::Denied);
    assert_eq!(
        refused.outcome().value("config_key"),
        Some(&json!(HARD_BYTES))
    );
    assert_eq!(recorded(&host).len(), before + 1);
    assert_eq!(decided(&host, &root), (HardPressure, HardPressure));

    // Lowered below the free space: let through again, with no pressure left.
    set_pair(&mut client, pair(1, 2));
    assert_eq!(decided(&host, &root), (Allowed, Allowed));
    let (_, token) = client.acquire(ALIAS);
    let release = client.request(RuntimeOperation::ReleaseLease { token });
    assert_eq!(
        client.send(&release).state(),
        RuntimeReceiptState::Completed
    );

    // Cleared: the file's again.
    set(&mut client, &[(HARD_BYTES, None), (SOFT_BYTES, None)]);
    assert_eq!(decided(&host, &root), (SoftPressure, SoftPressure));
    assert_eq!(thresholds(&host).last(), Some(&FILE));
    assert!(host.fatal_error().expect("runtime health").is_none());
    drop(client);
    host.close().expect("close host");
}

#[test]
fn hot2_a_change_that_leaves_the_thresholds_waits_for_no_sample_and_takes_none() {
    let root = TempDir::new().expect("tempdir");
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let host = start(&root, instance_id(), &clock, FILE);
    sample_free(&host, FREE);
    let mut client = TestClient::connect(&host);
    let set_before = pair(5, 16);
    set_pair(&mut client, set_before);
    let before = recorded(&host).len();

    // The monitor's lock is held throughout: a request that took it would not be answered.
    let sampling = host
        .hold_performance_monitor_for_test()
        .expect("the monitor's lock");
    set(&mut client, &[(DEDUP_LAB, Some(json!(true)))]);
    set(&mut client, &[(SAMPLE_INTERVAL_MS, Some(json!(5_000)))]);
    set(
        &mut client,
        &[(DEDUP_LAB, None), (SAMPLE_INTERVAL_MS, None)],
    );
    set_pair(&mut client, set_before);
    drop(sampling);
    assert_eq!(recorded(&host).len(), before);
    assert_eq!(thresholds(&host).last(), Some(&set_before));

    // A change that moves the pair beside another key takes its sample all the same.
    set(
        &mut client,
        &[
            (DEDUP_LAB, Some(json!(true))),
            (HARD_BYTES, None),
            (SOFT_BYTES, None),
        ],
    );
    assert_eq!(recorded(&host).len(), before + 1);
    assert_eq!(thresholds(&host).last(), Some(&FILE));
    assert!(host.fatal_error().expect("runtime health").is_none());
    drop(client);
    host.close().expect("close host");
}

#[test]
fn hot2_a_start_checks_capacity_by_the_file_first_and_by_the_restored_thresholds_before_work() {
    use CapacityAdmissionOutcome::{Allowed, HardPressure};
    let root = TempDir::new().expect("tempdir");
    let instance = instance_id();
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let raised = pair(7, 16);
    let host = start(&root, instance, &clock, FILE);
    assert_eq!(thresholds(&host), [FILE]);
    let mut client = TestClient::connect(&host);
    set_pair(&mut client, raised);
    drop(client);
    host.close().expect("close the first host");

    // The same file: its first check is the file's, the restored pair is in force once it is ready.
    clock.advance(60_000);
    let host = start(&root, instance, &clock, FILE);
    assert_eq!(thresholds(&host), [FILE, raised]);
    sample_free(&host, FREE);
    assert_eq!(decided(&host, &root), (HardPressure, HardPressure));
    host.close().expect("close the second host");

    // A file that changed the pair: the file's is the only one.
    clock.advance(60_000);
    let changed = pair(2, 3);
    let host = start(&root, instance, &clock, changed);
    assert_eq!(thresholds(&host), [changed]);
    sample_free(&host, FREE);
    assert_eq!(decided(&host, &root), (Allowed, Allowed));
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the third host");
}

/// One performance tick at the manual clock's time, `ms` after the last; answers that time.
fn tick(host: &RuntimeHost, clock: &ManualRuntimeClock, ms: u64) -> u64 {
    let at = later(clock, ms);
    host.sample_performance_for_test(at)
        .expect("the host's performance tick");
    at
}

/// How long the monitor's loop sleeps after the last tick, in milliseconds.
fn next_period_ms(host: &RuntimeHost) -> u128 {
    host.next_sample_interval_for_test(Duration::ZERO)
        .expect("the next sleep")
        .as_millis()
}

#[test]
fn hot2_a_changed_period_is_the_next_tick_s_and_its_sample_stays_fresh_for_two_of_it() {
    use CapacityAdmissionOutcome::SoftPressure;
    let root = TempDir::new().expect("tempdir");
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let host = start(&root, instance_id(), &clock, FILE);
    sample_free(&host, FREE);
    let mut client = TestClient::connect(&host);
    tick(&host, &clock, 2_000);
    assert_eq!(next_period_ms(&host), 2_000);

    // Set, it is the next tick's; that tick's sample (recorded, a minute after the last summary)
    // stays fresh for two of the new period.
    set(&mut client, &[(SAMPLE_INTERVAL_MS, Some(json!(5_000)))]);
    assert_eq!(next_period_ms(&host), 2_000);
    tick(&host, &clock, 60_000);
    assert_eq!(next_period_ms(&host), 5_000);
    let samples = recorded(&host);
    assert_eq!(
        samples.last().map(|sample| sample.freshness_ms),
        Some(10_000)
    );
    // Through the whole sleep, and to its double, no admission finds the sample stale and samples
    // again.
    for _ in 0..2 {
        later(&clock, 5_000);
        assert_eq!(decided(&host, &root), (SoftPressure, SoftPressure));
        assert_eq!(recorded(&host).len(), samples.len());
    }

    // Cleared, the file's two seconds are the next tick's, and its sample is stale past two of them:
    // the admission then samples once and decides on that.
    set(&mut client, &[(SAMPLE_INTERVAL_MS, None)]);
    tick(&host, &clock, 5_000);
    assert_eq!(next_period_ms(&host), 2_000);
    let count = recorded(&host).len();
    later(&clock, 4_000);
    assert_eq!(decided(&host, &root), (SoftPressure, SoftPressure));
    assert_eq!(recorded(&host).len(), count);
    later(&clock, 1);
    assert_eq!(decided(&host, &root), (SoftPressure, SoftPressure));
    let samples = recorded(&host);
    assert_eq!(samples.len(), count + 1);
    assert_eq!(
        samples.last().map(|sample| sample.freshness_ms),
        Some(4_000)
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    drop(client);
    host.close().expect("close host");
}

/// A slow tap of the instance at `at`, a score of 960.
fn slow_tap(at: u64) -> PipelinePerformanceSignal {
    PipelinePerformanceSignal::measured(ALIAS, at)
        .with_touch_response(SLOW_TAP_US)
        .expect("a slow tap")
}

#[test]
fn hot2_the_controller_s_window_covers_the_period_that_ended_at_the_tick() {
    let root = TempDir::new().expect("tempdir");
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let host = start(&root, instance_id(), &clock, FILE);
    sample_free(&host, FREE);
    let mut client = TestClient::connect(&host);
    set(&mut client, &[(SAMPLE_INTERVAL_MS, Some(json!(5_000)))]);
    let at = tick(&host, &clock, 2_000);
    assert_eq!(next_period_ms(&host), 5_000);

    // A slow tap 4.5 s before the next tick, past two periods of 2 s, is within two of 5 s: the
    // first low score.
    host.record_pipeline_performance(slow_tap(at + 500))
        .expect("the first slow tap");
    let at = tick(&host, &clock, 5_000);
    assert_eq!(
        directive_of(&host, ALIAS).level,
        PerformanceControlLevel::Normal
    );

    // Changed to 1 s during the next sleep: the tick after it still judges that sleep's taps by the
    // period it lasted. The second low score raises the level; a window of 1 s periods would have
    // found nothing.
    set(&mut client, &[(SAMPLE_INTERVAL_MS, Some(json!(1_000)))]);
    host.record_pipeline_performance(slow_tap(at + 500))
        .expect("the second slow tap");
    let at = tick(&host, &clock, 5_000);
    assert_eq!(
        directive_of(&host, ALIAS).level,
        PerformanceControlLevel::DispatchPaused
    );
    assert_eq!(next_period_ms(&host), 1_000);

    // From then on the window is two periods of 1 s.
    host.record_pipeline_performance(slow_tap(at + 500))
        .expect("the third slow tap");
    let read = |at| {
        host.performance_control_observation_for_test(at)
            .expect("the controller's read")
            .and_then(|observation| observation.host_responsiveness_basis_points)
    };
    assert_eq!(read(at + 2_501), None);
    assert_eq!(read(at + 2_500), Some(960));
    assert!(host.fatal_error().expect("runtime health").is_none());
    drop(client);
    host.close().expect("close host");
}

#[test]
fn hot2_a_freshness_multiplier_that_fitted_the_start_s_period_stops_nothing_at_a_longer_one() {
    // The largest multiplier whose window of 2 s periods fits in 64 bits.
    let multiplier = u64::MAX / 2_000;
    let (_, defaults) = DefaultsFile::shipped().expect("the shipped defaults file");
    let parameters = render_parameters(
        &mechanism_rows(),
        &[],
        &defaults,
        &json!({"performance": {"monitor": {"control_freshness_multiplier": multiplier}}}),
        &|_| None,
    )
    .expect("every key resolves");
    let settings = MonitorSettings::parse(&|key: &str| {
        parameters
            .iter()
            .find(|parameter| parameter.key == key)
            .map(|parameter| parameter.value.clone())
    })
    .expect("the monitor's row");
    let mut monitor = PerformanceMonitor::enabled(
        PerformanceMonitorConfig::default().with_settings(&settings),
        Ok(Box::new(UnreadableProcesses)),
    )
    .expect("the window fits");
    monitor.take_sample_interval(Duration::from_secs(5));
    monitor
        .record_pipeline_signal(slow_tap(1_000))
        .expect("a slow tap");
    assert_eq!(
        monitor
            .control_observation(3_600_000)
            .expect("the controller's read")
            .and_then(|observation| observation.host_responsiveness_basis_points),
        Some(960)
    );
}

#[test]
fn hot2_the_cleaner_s_next_pass_begins_with_the_dedup_switches_in_effect() {
    let switches = |dedup_error, dedup_lab| FrameRetentionSwitches {
        dedup_error,
        dedup_lab,
    };
    let root = TempDir::new().expect("tempdir");
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let host = start(&root, instance_id(), &clock, FILE);
    let mut client = TestClient::connect(&host);
    // What the cleaner holds does not matter while the configuration carries the switches.
    let next = |host: &RuntimeHost| {
        host.frame_dedup_switches_for_test(switches(false, true))
            .expect("the next pass's switches")
    };
    assert_eq!(next(&host), switches(true, false));
    set(&mut client, &[(DEDUP_ERROR, Some(json!(false)))]);
    assert_eq!(next(&host), switches(false, false));
    set(&mut client, &[(DEDUP_LAB, Some(json!(true)))]);
    assert_eq!(next(&host), switches(false, true));
    set(&mut client, &[(DEDUP_ERROR, None), (DEDUP_LAB, None)]);
    assert_eq!(next(&host), switches(true, false));
    drop(client);
    host.close().expect("close host");
}
