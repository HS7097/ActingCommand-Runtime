// SPDX-License-Identifier: AGPL-3.0-only

//! FG-LOST (the coordinator's ruling of 12-11; `contracts/device-group.md`, "Never a ladder from a
//! failed switch"; `contracts/emulator-control.md`, "Triggers"). A switch before a run whose
//! foreground read fails, and fences nothing, records the read's own
//! `application_foreground_unknown` under the instance with adb's own words, as the foreground gate
//! records its refusal, and the shipped trigger item `foreground_lost` (stage `stability_warnings`,
//! that code alone, three failures within 1 800 000 ms, from rung 2) counts it. Until then a guest
//! that stopped answering ADB failed every switch at its read and nothing climbed: only the series'
//! warning told a person after an hour.
//!
//! - T1: three lost reads, one switch cooldown apart, start one ladder by `foreground_lost` from
//!   rung 2; its application restart is skipped while ADB does not answer; its emulator restart
//!   stops and starts the emulator and runs the startup package to its home; the next switch reads
//!   the application in front, and its run completes.
//! - T2: two lost reads start no ladder; at the hour the series is told as before.
//! - T4: the emulator restart held by the start gate (the commit short of the reserve): an instance
//!   its idle wake brings back is stopped and handed to the idle planner; one no wake brings back is
//!   skipped before its Stop, with the reason.
//! - T5: a lost read's record carries adb's own words under the run's lease, and no
//!   `command.rejected` is written for it; the switch's own failure is as before.
//!
//! T3 (the foreground gate's refusal of an input, of the same code, goes to the same item) is
//! `host/recovery_ladder/tests.rs`' `fg_lost_t3_*`; T6 is the existing gates, unchanged.
//!
//! Fix round 1 (the review's M1 and S3): a ladder that brings the instance back ends its series of
//! failed switches, so an hour on from the first lost read, with no dispatch after the ladder,
//! nobody is told (T1's second test); so does the emulator restart that hands the instance to the
//! idle plan, whose wake is an automatic start the start gate holds too (T4). T2 reads direction
//! ①'s own window for its "no ladder" (the series' warning is told before the sweep admits a burst
//! in the same tick, so it says nothing of the burst), and T5's record carries the run's request,
//! the failure direction ① counts once.
//!
//! The fixture is the production shape: one emulator alone on its device (no device group, no iOS
//! handset), discovery-bound with emulator control from its start, its startup package declared,
//! on the policy path with the switch on, its frames and touch passing the self-check; the
//! configuration is the defaults file's (the switch cooldown 300 000 ms as shipped) with the
//! instance's own idle action and the emulator watch off, on a manual Runtime clock. From a chosen
//! moment its guest is lost: every foreground read and every ADB baseline probe fails, its cleanup
//! confirmed, until the emulator's next Stop. Every wait returns as soon as what it waits for is
//! recorded; the bound only stops a broken run. Neutral names only.

use super::gate_369_s6c::connectivity;
use super::gate_503_mem3::{
    Commit, GATE_READ_MS, GIB, assert_commit_short, assert_ladder_end, commit_at, emulator_rung,
    held_before_the_stop, reads,
};
use super::gate_idle1p::{emulator_starts, kept_rows, stops};
use super::instance_workers::{
    all_events, ladder_finished, ladder_setup, phases, rung_outcomes, wait_for_ladder_end,
    wait_until,
};
use super::*;
use crate::codes::HostCode;
use crate::idle_action::IdlePlan;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    FactScalar, RecoveryLadderOutcome, RecoveryRung, RecoveryRungOutcome, RecoveryRungPlan,
    RecoveryRungSkipReason, RecoveryRungState, RecoveryTriggerMatch, RecoveryTriggerStage,
    RuntimeConfigManifest, RuntimeLifecyclePhase, RuntimePayload,
};
use actingcommand_device::DeviceResourceQuiescence;
use actingcommand_host_metrics::NetworkConnectivity;
use actingcommand_runtime_config::{
    DefaultsFile, annotate_settable, mechanism_rows, render_parameters,
};
use actingcommand_scheduler::ClaimKind;
use serde_json::{Value, json};

const ALIAS: &str = POLICY_INSTANCE_ALIAS;
const FOREGROUND_UNKNOWN: &str = "application_foreground_unknown";
const SWITCH_FAILED: &str = "application_switch_failed";
/// The shipped trigger item FG-LOST adds, its count and its window.
const RULE: &str = "foreground_lost";
const BURST_COUNT: u32 = 3;
const BURST_WINDOW_MS: u64 = 1_800_000;
/// `stability_burst`'s window, which three lost reads one cooldown apart do not fit in.
const STABILITY_WINDOW_MS: u64 = 600_000;
/// `scheduling.device_group.switch_failure_cooldown_ms` as shipped.
const COOLDOWN_MS: u64 = 300_000;
/// How far the Runtime clock moves between two dispatches: past the switch cooldown.
const APART_MS: u64 = COOLDOWN_MS + 1_000;
/// `scheduling.unavailable_probe.attention_after_ms` as shipped.
const HOUR_MS: u64 = 3_600_000;
/// The host's available commit while the start gate holds: below its 16 GiB reserve.
const SHORT: u64 = 8 * GIB;
/// adb's own words of a lost guest, as the fake answers them.
const ADB_TEXT: &str = "fixture adb: device offline";

fn id_text(instance: InstanceId) -> String {
    match serde_json::to_value(instance).expect("instance id encodes") {
        Value::String(text) => text,
        other => panic!("an instance id is a string: {other}"),
    }
}

fn value(outcome: &Outcome, key: &str) -> Value {
    outcome.value(key).cloned().unwrap_or(Value::Null)
}

/// The configuration actingd assembles over the defaults file: the instance's entry names its
/// configured emulator start and its idle action `action`; the emulator watch is off and the start
/// gate counts no share of emulators just started, so the commit alone holds it. Every other key,
/// the ladder's trigger items and the switch cooldown among them, is the defaults file's.
fn manifest(instance: InstanceId, action: &str) -> RuntimeConfigManifest {
    let id = id_text(instance);
    let file = json!({
        "instances": [{
            "instance_id": id,
            "start_emulator": true,
            "idle": {"action": action}
        }],
        "emulator_control": {"watch_enabled": false, "start_ramp_reserve_bytes": 0},
    });
    let (_, defaults) = DefaultsFile::shipped().expect("the defaults file parses");
    let mut parameters = render_parameters(
        &mechanism_rows(),
        std::slice::from_ref(&id),
        &defaults,
        &file,
        &|_| None,
    )
    .expect("the sections resolve");
    annotate_settable(&mut parameters).expect("every key is in the key table");
    RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters,
    }
}

/// The fixture catalog, its one task of the instance due at every evaluation (a local interval
/// clock of 1 ms, no cooldown of its own) and every activity profile's interval 1 ms, with room in
/// the budgets for every dispatch here; its failure rule is the fixture's but for an escalation
/// threshold no run here reaches.
fn sources() -> CatalogSources {
    let mut sources = policy_sources(1);
    let mut tasks: Value = serde_json::from_slice(&sources.tasks.bytes).expect("fixture tasks");
    let task = &mut tasks["tasks"][0];
    task["trigger"] = json!({
        "kind": "clock",
        "schedule": {"kind": "interval", "clock_source": {"kind": "local"},
                     "every_ms": 1, "anchor_ms": 0}
    });
    task["cooldown_ms"] = json!(0);
    task["on_failure"]["escalation_threshold"] = json!(1000);
    task["loop_budget"] = json!({
        "daily_limit": 48,
        "window_iteration_limit": 48,
        "max_runtime_ms": 300_000
    });
    sources.tasks.bytes = serde_json::to_vec_pretty(&tasks).expect("task bytes");
    let mut activity: Value =
        serde_json::from_slice(&sources.activity.bytes).expect("fixture activity");
    for profile in activity["profiles"]
        .as_array_mut()
        .expect("the activity profiles")
    {
        profile["daily_budget"] = json!(48);
        profile["max_window_iterations"] = json!(48);
        profile["minimum_interval_ms"] = json!(1);
        profile["maximum_interval_ms"] = json!(1);
    }
    sources.activity.bytes = serde_json::to_vec_pretty(&activity).expect("activity bytes");
    sources
}

/// The emulator alone on its device, on the manual Runtime clock.
struct Lost {
    host: RuntimeHost,
    state: Arc<FakeState>,
    clock: Arc<ManualRuntimeClock>,
    instance: InstanceId,
    request: ContainedTaskRequest,
    _root: TempDir,
}

/// One scheduled run of the fixture's task: its context, its result, and the Runtime clock's
/// readings before its evaluation and after its run.
struct Dispatched {
    context: Box<PolicyRunContext>,
    result: RuntimeHostResult<RuntimeReceipt>,
    before_unix_ms: u64,
    after_unix_ms: u64,
}

impl Lost {
    /// The host of the fixture, its instance's idle action `action`; with `commit`, the start gate
    /// reads that commit (#503 MEM's seam), else it consults no gate. Returned once its start let
    /// the instance go.
    fn start(action: &str, commit: Option<&Commit>) -> Self {
        let root = TempDir::new().expect("tempdir");
        let (host_config, request) = ladder_setup(root.path());
        let state = Arc::new(FakeState::default());
        state.emulator_control.store(true, Ordering::Release);
        state.physical_task_geometry.store(true, Ordering::Release);
        state
            .transition_capture_after_input
            .store(true, Ordering::Release);
        state.observed_open.store(true, Ordering::Release);
        let instance = instance_id();
        let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
        let (read, _reads) = connectivity(Vec::new(), NetworkConnectivity::Internet);
        let mut host_config = host_config
            .with_runtime_clock(clock.clone())
            .with_emulator_autostart(vec![ALIAS.to_owned()])
            .with_network_connectivity_for_test(read)
            .with_config_manifest(manifest(instance, action));
        if let Some(commit) = commit {
            host_config = host_config.with_commit_sample_for_test(Arc::clone(&commit.seam));
        }
        let host = RuntimeHost::start(
            host_config,
            Arc::new(FakeProvider::from_entries([(
                ALIAS.to_owned(),
                instance,
                Arc::clone(&state),
            )])),
        )
        .expect("runtime host");
        host.activate_policy_catalog(&sources())
            .expect("activate the catalog");
        let lost = Self {
            host,
            state,
            clock,
            instance,
            request,
            _root: root,
        };
        lost.wait_free();
        lost
    }

    /// Nothing holds or waits for the instance.
    fn wait_free(&self) {
        wait_until("nothing to hold or wait for the instance", || {
            let (holder, queued) = self
                .host
                .instance_claims_for_test(ALIAS)
                .expect("instance claims");
            holder.is_none() && queued.is_empty()
        });
    }

    fn now_unix_ms(&self) -> u64 {
        self.clock.sample().expect("the manual clock").unix_ms
    }

    /// From now on the guest answers ADB no more, its cleanup confirmed, until the emulator's next
    /// Stop; its frames show the application's home, as before any input (what a startup run at the
    /// host's start may have tapped is forgotten).
    fn lose_adb(&self) {
        self.state.input_count.store(0, Ordering::Release);
        *self
            .state
            .adb_lost_until_emulator_stop
            .lock()
            .expect("the lost guest") = Some(
            DeviceError::transient(ADB_TEXT)
                .with_resource_summary(DeviceResourceQuiescence::Confirmed, 1),
        );
    }

    /// The task evaluated at the Runtime clock's reading once nothing holds or waits for the
    /// instance, its dispatch granted, and its run on the policy path.
    fn dispatch(&self, seed: u64) -> Dispatched {
        self.wait_free();
        let before_unix_ms = self.now_unix_ms();
        let sample_capacity = self
            .host
            .capacity_sampler_for_test()
            .expect("capacity owner");
        sample_capacity().expect("a capacity sample");
        let (_, intent, reasons) = evaluated_policy_dispatch_at(
            &self.host,
            PolicyTrigger::FactsChanged,
            before_unix_ms,
            seed,
        );
        record_policy_approval(&self.host, &intent);
        sample_capacity().expect("a capacity sample");
        let PolicyDispatchAdmission::Granted { context } = self
            .host
            .admit_scheduled_policy_dispatch(
                &intent,
                &reasons,
                &policy_context(&self.host, &intent),
                &self.request,
            )
            .expect("policy admission")
        else {
            panic!("a granted dispatch at {before_unix_ms}");
        };
        let result = self
            .host
            .run_scheduled_contained_task(&context, &self.request);
        Dispatched {
            context,
            result,
            before_unix_ms,
            after_unix_ms: self.now_unix_ms(),
        }
    }

    /// A dispatch whose switch fails at its foreground read: `application_switch_failed` at
    /// `foreground_read`, the step's own code `application_foreground_unknown`, not fatal.
    #[track_caller]
    fn failed_switch(&self, seed: u64) -> Dispatched {
        let dispatched = self.dispatch(seed);
        let error = dispatched
            .result
            .as_ref()
            .expect_err("the switch fails at its read");
        assert!(!error.is_fatal(), "{}", error.code());
        assert_eq!(error.code(), SWITCH_FAILED);
        let outcome = error.outcome();
        assert_eq!(
            (
                value(&outcome, "application_switch_step"),
                value(&outcome, "failure_code"),
            ),
            (json!("foreground_read"), json!(FOREGROUND_UNKNOWN)),
            "{outcome:?}"
        );
        dispatched
    }

    /// The guest lost, then three dispatches one switch cooldown apart, each failing its switch at
    /// the read; the ladder they start, waited out to its end. The ledger then.
    fn climb(&self) -> Vec<PersistedEvent> {
        self.lose_adb();
        self.failed_switch(1);
        for seed in [2, 3] {
            self.clock.advance(APART_MS);
            self.failed_switch(seed);
        }
        wait_until("the ladder's end", || {
            ladder_finished(&all_events(&self.host)).is_some()
        });
        all_events(&self.host)
    }

    fn close(self) {
        assert!(self.host.fatal_error().expect("runtime health").is_none());
        self.host.close().expect("close the host");
    }
}

/// Every ladder that started, was suppressed or ended among `events`.
fn ladder_records(events: &[PersistedEvent]) -> Vec<RuntimeLifecyclePhase> {
    phases(events)
        .into_iter()
        .map(|(_, phase)| phase)
        .filter(|phase| {
            matches!(
                phase,
                RuntimeLifecyclePhase::RecoveryLadderStarted { .. }
                    | RuntimeLifecyclePhase::RecoveryLadderSuppressed { .. }
                    | RuntimeLifecyclePhase::RecoveryLadderFinished { .. }
            )
        })
        .collect()
}

/// The `runtime.failed` records of `application_foreground_unknown` under `instance` among
/// `events`, in ledger order, with their outcomes.
fn lost_records(
    events: &[PersistedEvent],
    instance: InstanceId,
) -> Vec<(&PersistedEvent, Outcome)> {
    events
        .iter()
        .filter(|event| event.links().instance_id() == Some(&instance))
        .filter_map(|event| match event.payload() {
            EventPayload::Runtime(RuntimePayload::Failed(record))
                if record.outcome().code().as_str() == FOREGROUND_UNKNOWN =>
            {
                Some((event, record.outcome().clone()))
            }
            _ => None,
        })
        .collect()
}

/// The outcomes of the `instance_switch_failing_awaiting_person` records among `events`.
fn told_records(events: &[PersistedEvent]) -> Vec<Outcome> {
    events
        .iter()
        .filter_map(|event| match event.payload() {
            EventPayload::Runtime(RuntimePayload::Failed(record))
                if record.outcome().code().as_str()
                    == HostCode::InstanceSwitchFailingAwaitingPerson.as_str() =>
            {
                Some(record.outcome().clone())
            }
            _ => None,
        })
        .collect()
}

/// `outcome` carries adb's own words of the lost guest, as the switch read them.
#[track_caller]
fn assert_adb_words(outcome: &Outcome) {
    let texts = outcome_raw_texts(outcome);
    assert!(
        texts
            .iter()
            .any(|text| text.contains("adb_failed=") && text.contains(ADB_TEXT)),
        "adb's own words on the record: {texts:?}"
    );
}

/// The one ladder among `events` was started at `stability_warnings` by `foreground_lost` with the
/// code, its burst three failures within the item's window, its return-home rung skipped before
/// the start rung; the burst's first and last failure.
#[track_caller]
fn started_by_foreground_lost(events: &[PersistedEvent]) -> (u64, u64) {
    let started = phases(events)
        .into_iter()
        .filter_map(|(_, phase)| match phase {
            RuntimeLifecyclePhase::RecoveryLadderStarted { trigger, rungs, .. } => {
                Some((trigger, rungs))
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    let [(trigger, rungs)] = started.as_slice() else {
        panic!("one ladder: {started:?}");
    };
    assert_eq!(trigger.stage, RecoveryTriggerStage::StabilityWarnings);
    assert_eq!(trigger.rule.as_deref(), Some(RULE));
    assert_eq!(trigger.failure_code.as_str(), FOREGROUND_UNKNOWN);
    let Some(RecoveryTriggerMatch::WarningBurst {
        count,
        window_ms,
        first_unix_ms,
        last_unix_ms,
    }) = trigger.matched
    else {
        panic!("a warning burst: {trigger:?}");
    };
    assert_eq!((count, window_ms), (BURST_COUNT, BURST_WINDOW_MS));
    assert_eq!(
        rungs.first(),
        Some(&RecoveryRungPlan {
            rung: RecoveryRung::ReturnHome,
            state: RecoveryRungState::Skipped,
            reason: Some(RecoveryRungSkipReason::BeforeStartRung),
        }),
        "the climb starts at rung 2: {rungs:?}"
    );
    (first_unix_ms, last_unix_ms)
}

/// The application restart rung skipped because ADB does not answer its entry probe.
fn adb_skipped() -> (RecoveryRung, RecoveryRungOutcome, Option<String>) {
    (
        RecoveryRung::ApplicationRestart,
        RecoveryRungOutcome::Skipped,
        Some(
            HostCode::RecoveryRungSkippedAdbUnavailable
                .as_str()
                .to_owned(),
        ),
    )
}

/// Whether `row` of `host.idle_state` keeps the instance closed after `action`.
fn kept_after(row: &BTreeMap<String, FactScalar>, action: &str) -> bool {
    row.get("instance_alias") == Some(&FactScalar::String(ALIAS.to_owned()))
        && row.get("action") == Some(&FactScalar::String(action.to_owned()))
}

/// Fix round 1 (the review's S3): the wake of the instance, asleep after `stop_emulator`, is due
/// (an idle check with a task due now asks for it, unless the host's own check asked already),
/// and the Runtime clock moves one read of the start gate on (so a claim already at the gate reads
/// again); returned once the wake's automatic start holds the instance's key and the gate has read
/// `commit` for it since.
fn wake_at_the_gate(lost: &Lost, commit: &Commit) {
    let before = reads(commit);
    let due = IdlePlan {
        evaluated_at_unix_ms: lost.now_unix_ms(),
        due_now: true,
        next_wake_unix_ms: None,
        reading_due_unix_ms: None,
    };
    lost.host
        .check_idle_instances_for_test(&BTreeMap::from([(ALIAS.to_owned(), due)]))
        .expect("the idle check");
    lost.clock.advance(GATE_READ_MS);
    wait_until("the wake's automatic start at the start gate", || {
        let (holder, _) = lost
            .host
            .instance_claims_for_test(ALIAS)
            .expect("instance claims");
        holder == Some(ClaimKind::Autostart) && reads(commit) > before
    });
}

/// T1. The guest lost, three dispatches one switch cooldown apart each fail their switch at the
/// read; the three failures lie beyond `stability_burst`'s ten minutes and within
/// `foreground_lost`'s thirty, so one ladder starts, by `foreground_lost`, the burst from the first
/// failure to the third, its return-home rung skipped before the start rung. Its application
/// restart is skipped (`adb_unavailable`); its emulator restart stops and starts the emulator (the
/// guest back) and runs the startup package to its home, and the ladder ends recovered. Each lost
/// read left its own record with adb's words. The next dispatch's switch reads the application in
/// front and its run completes; the series of failed switches is over.
#[test]
fn fg_lost_t1_three_lost_reads_start_a_ladder_from_rung_two_that_restarts_the_emulator() {
    let (_, shipped) = DefaultsFile::shipped().expect("the defaults file parses");
    assert_eq!(
        shipped["scheduling"]["device_group"]["switch_failure_cooldown_ms"],
        json!(COOLDOWN_MS),
        "the switch cooldown as shipped"
    );
    let lost = Lost::start("none", None);
    lost.lose_adb();

    let first = lost.failed_switch(11);
    assert!(
        ladder_records(&all_events(&lost.host)).is_empty(),
        "one lost read starts no ladder"
    );
    lost.clock.advance(APART_MS);
    lost.failed_switch(12);
    lost.clock.advance(APART_MS);
    let third = lost.failed_switch(13);

    wait_for_ladder_end(&lost.host, ALIAS);
    let events = all_events(&lost.host);
    let (first_unix_ms, last_unix_ms) = started_by_foreground_lost(&events);
    assert!(
        (first.before_unix_ms..=first.after_unix_ms).contains(&first_unix_ms),
        "the burst's first failure is the first read's: {first_unix_ms}"
    );
    assert!(
        (third.before_unix_ms..=third.after_unix_ms).contains(&last_unix_ms),
        "the burst's last failure is the third read's: {last_unix_ms}"
    );
    assert!(
        last_unix_ms - first_unix_ms > STABILITY_WINDOW_MS,
        "the three lie beyond stability_burst's window: {first_unix_ms} {last_unix_ms}"
    );
    let rungs = rung_outcomes(&events);
    assert!(rungs.contains(&adb_skipped()), "{rungs:?}");
    assert!(
        rungs.contains(&(
            RecoveryRung::EmulatorRestart,
            RecoveryRungOutcome::Recovered,
            None
        )),
        "the emulator restart ran the startup package to its home: {rungs:?}"
    );
    assert!(
        rungs
            .iter()
            .all(|(rung, result, _)| *rung != RecoveryRung::ReturnHome
                || *result == RecoveryRungOutcome::Skipped),
        "{rungs:?}"
    );
    assert_eq!(
        (stops(&lost.state), emulator_starts(&lost.state)),
        (1, 1),
        "the emulator restart's Stop and Start"
    );
    let (_, ended, _) = ladder_finished(&events).expect("the ladder's end");
    assert_eq!(ended, RecoveryLadderOutcome::Recovered);
    let records = lost_records(&events, lost.instance);
    assert_eq!(
        records.len(),
        3,
        "one record of each lost read: {records:#?}"
    );
    for (_, outcome) in &records {
        assert_adb_words(outcome);
    }

    // The restarted application at its home, as the fake's frames show it before any input.
    lost.wait_free();
    lost.state.input_count.store(0, Ordering::Release);
    lost.clock.advance(APART_MS);
    let next = lost.dispatch(14);
    let receipt = next.result.as_ref().expect("the next run completes");
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    lost.host
        .complete_scheduled_policy_run(&next.context, receipt)
        .expect("the run settles");
    assert_eq!(
        lost.host
            .switch_failing_for_test(ALIAS)
            .expect("the series"),
        None,
        "the switch read the application in front and the series is over"
    );
    assert_eq!(
        lost_records(&all_events(&lost.host), lost.instance).len(),
        3,
        "the next read found the application in front"
    );
    lost.close();
}

/// T1, fix round 1 (the review's M1). The guest lost, three lost reads one switch cooldown apart
/// start the ladder by `foreground_lost`, and its emulator restart runs the startup package to its
/// home: the ladder ends recovered, and its end ended the instance's series of failed switches.
/// With no dispatch after it, the Runtime clock moves an hour on: the sweep's step, run by the test
/// as by the lease sweep, tells nobody (no `instance_switch_failing_awaiting_person`).
#[test]
fn fg_lost_t1_a_recovered_ladder_ends_the_series_and_the_hour_tells_nobody() {
    let lost = Lost::start("none", None);
    let events = lost.climb();
    started_by_foreground_lost(&events);
    let (_, ended, _) = ladder_finished(&events).expect("the ladder's end");
    assert_eq!(ended, RecoveryLadderOutcome::Recovered);
    assert_eq!(
        lost.host
            .switch_failing_for_test(ALIAS)
            .expect("the series"),
        None,
        "the recovered ladder ended the series of failed switches"
    );

    lost.wait_free();
    lost.clock.advance(HOUR_MS);
    lost.host
        .switch_failing_tick_for_test()
        .expect("the sweep's tick");
    assert_eq!(
        lost.host
            .switch_failing_for_test(ALIAS)
            .expect("the series"),
        None,
        "no failed switch since the ladder"
    );
    assert!(
        told_records(&all_events(&lost.host)).is_empty(),
        "nobody told of an instance the ladder brought back"
    );
    lost.close();
}

/// T2. Two lost reads one switch cooldown apart start no ladder. At the hour from the first the
/// lease sweep tells a person of the series as before (`instance_switch_failing_awaiting_person`,
/// two failures, the step and its code), and by then nothing climbs, holds or waits for the
/// instance as a ladder; each read left its own record. Fix round 1 (the review's S3): that no
/// burst was registered is read in direction ①'s own window of `foreground_lost`, after the reads
/// and again after the warning: it still holds both failures (a burst empties it) and no burst of
/// the instance waits for the sweep.
#[test]
fn fg_lost_t2_two_lost_reads_start_no_ladder_and_the_hour_still_tells_a_person() {
    let lost = Lost::start("none", None);
    let no_burst = |when: &str| {
        let (window, bursts) = lost
            .host
            .stability_window_for_test(ALIAS, RULE)
            .expect("the counter's window");
        assert_eq!(
            (window.len(), bursts),
            (2, 0),
            "{when}: two failures in the window, no burst: {window:?}"
        );
    };
    lost.lose_adb();
    lost.failed_switch(21);
    lost.clock.advance(APART_MS);
    lost.failed_switch(22);
    no_burst("after the reads");
    assert!(
        ladder_records(&all_events(&lost.host)).is_empty(),
        "two lost reads start no ladder"
    );
    let (since, count, told) = lost
        .host
        .switch_failing_for_test(ALIAS)
        .expect("the series")
        .expect("a series of failed switches");
    assert_eq!((count, told), (2, false));

    lost.clock
        .advance((since + HOUR_MS).saturating_sub(lost.now_unix_ms()));
    wait_until("the series told at its threshold", || {
        !told_records(&all_events(&lost.host)).is_empty()
    });
    no_burst("after the warning");
    let events = all_events(&lost.host);
    assert!(ladder_records(&events).is_empty(), "no ladder");
    let (holder, queued) = lost
        .host
        .instance_claims_for_test(ALIAS)
        .expect("instance claims");
    assert_ne!(holder, Some(ClaimKind::Ladder));
    assert!(!queued.contains(&ClaimKind::Ladder), "{queued:?}");
    let told = told_records(&events);
    let [outcome] = told.as_slice() else {
        panic!("told once: {told:#?}");
    };
    assert_eq!(
        (
            value(outcome, "count"),
            value(outcome, "application_switch_step"),
            value(outcome, "failure_code"),
        ),
        (
            json!(2),
            json!("foreground_read"),
            json!(FOREGROUND_UNKNOWN)
        )
    );
    assert_eq!(lost_records(&events, lost.instance).len(), 2);
    lost.close();
}

/// T4, an instance its idle wake brings back (`stop_emulator`, a configured emulator start, its
/// startup package): three lost reads start the ladder by `foreground_lost`, its application
/// restart is skipped (`adb_unavailable`), and its emulator restart, with the host's commit 8 GiB
/// below the 16 GiB reserve, stops the emulator and is held before its Start: failed with
/// `recovery_ladder_interrupted` caused by `recovery_emulator_start_commit_short` (the read, the
/// limit, the reserve), the ladder ended at warning, the instance handed to the idle planner,
/// asleep after `stop_emulator`, its wake an automatic start the gate holds too. Fix round 1 (the
/// review's M1 and S3): handed to the idle plan, its series of failed switches has ended; and its
/// wake, once due, holds the instance's key at the start gate, which reads the commit for it and
/// holds its Start (no Start of the emulator).
#[test]
fn fg_lost_t4_a_held_start_stops_an_instance_its_wake_brings_back_and_hands_it_to_the_idle_plan() {
    let commit = commit_at(SHORT);
    let lost = Lost::start("stop_emulator", Some(&commit));
    let events = lost.climb();
    started_by_foreground_lost(&events);
    let rungs = rung_outcomes(&events);
    assert!(rungs.contains(&adb_skipped()), "{rungs:?}");
    assert_eq!(
        (stops(&lost.state), emulator_starts(&lost.state)),
        (1, 0),
        "the rung's Stop and no Start"
    );
    let (result, outcome) = emulator_rung(&events);
    assert_eq!(result, RecoveryRungOutcome::Failed, "{outcome:?}");
    let outcome = outcome.expect("the rung's outcome");
    assert!(
        outcome.is(HostCode::RecoveryLadderInterrupted),
        "{outcome:?}"
    );
    let held = outcome
        .causes()
        .first()
        .map(|link| link.outcome().clone())
        .expect("what held the Start");
    assert_commit_short(&held, SHORT);
    assert_ladder_end(
        &events,
        EventSeverity::Warning,
        HostCode::RecoveryLadderInterrupted,
    );
    let rows = kept_rows(&lost.host).unwrap_or_default();
    assert!(
        rows.iter().any(|row| kept_after(row, "stop_emulator")),
        "the instance sleeps after stop_emulator: {rows:?}"
    );
    assert_eq!(
        lost.host
            .switch_failing_for_test(ALIAS)
            .expect("the series"),
        None,
        "handed to the idle plan, the series of failed switches is over"
    );
    wake_at_the_gate(&lost, &commit);
    assert_eq!(
        emulator_starts(&lost.state),
        0,
        "the wake's Start held at the gate"
    );
    lost.close();
}

/// T4, an instance no wake brings back (`close_app`, a configured emulator start, its startup
/// package): three lost reads start the ladder by `foreground_lost`, its application restart is
/// skipped (`adb_unavailable`), and its emulator restart, with the host's commit 8 GiB below the
/// 16 GiB reserve and no credit for its own Stop, is skipped before its Stop with
/// `recovery_rung_skipped_start_held` caused by `recovery_emulator_start_commit_short`: nothing
/// stopped or started, nothing asleep, the ladder exhausted at error.
#[test]
fn fg_lost_t4_a_held_start_skips_the_restart_of_an_instance_no_wake_brings_back_and_says_why() {
    let commit = commit_at(SHORT);
    let lost = Lost::start("close_app", Some(&commit));
    let events = lost.climb();
    started_by_foreground_lost(&events);
    let rungs = rung_outcomes(&events);
    assert!(rungs.contains(&adb_skipped()), "{rungs:?}");
    assert_eq!(
        (stops(&lost.state), emulator_starts(&lost.state)),
        (0, 0),
        "nothing stopped or started"
    );
    assert_commit_short(&held_before_the_stop(&events), SHORT);
    assert_ladder_end(
        &events,
        EventSeverity::Error,
        HostCode::RecoveryLadderExhausted,
    );
    assert!(
        kept_rows(&lost.host).unwrap_or_default().is_empty(),
        "nothing sleeps"
    );
    lost.close();
}

/// T5. One lost read: the switch fails as before (`application_switch_failed` at
/// `foreground_read`, caused by `application_foreground_unknown`), and the read is recorded as
/// itself once: a `runtime.failed` of `application_foreground_unknown` at error under the instance
/// and the run's lease, its lifecycle failure naming the instance, adb's own words its foreign
/// text; no `command.rejected` is written, since no input was asked for. Fix round 1 (the review's
/// S3): the record names the run's request, minted for this dispatch under its correlation, and
/// no run, so direction ① counts it as that request's failure, once.
#[test]
fn fg_lost_t5_a_lost_read_is_recorded_as_itself_with_adbs_own_words() {
    let lost = Lost::start("none", None);
    lost.lose_adb();
    let mark = all_events(&lost.host)
        .last()
        .map_or(0, PersistedEvent::sequence);
    let failed = lost.failed_switch(51);
    let error = failed
        .result
        .as_ref()
        .expect_err("the switch fails at its read");
    assert!(
        error
            .outcome()
            .codes()
            .iter()
            .any(|code| code.as_str() == FOREGROUND_UNKNOWN),
        "the switch's failure is caused by the read: {:?}",
        error.outcome()
    );
    let events = all_events(&lost.host);
    let records = lost_records(&events, lost.instance);
    let [(event, outcome)] = records.as_slice() else {
        panic!("one record of the lost read: {records:#?}");
    };
    assert!(event.sequence() > mark);
    assert_eq!(event.severity(), EventSeverity::Error);
    assert_eq!(
        event.links().lease_id(),
        Some(&failed.context.lease_token().lease_id())
    );
    assert!(
        event.links().request_id().is_some(),
        "the run's request names the failure: {:?}",
        event.links()
    );
    assert_eq!(event.links().run_id(), None, "no run is linked");
    assert_eq!(
        event.links().correlation_id(),
        Some(&failed.context.correlation_id()),
        "the dispatch's correlation"
    );
    assert_adb_words(outcome);
    match event.payload() {
        EventPayload::Runtime(RuntimePayload::Failed(record)) => assert_eq!(
            record
                .lifecycle_failure()
                .and_then(|failure| failure.instance_id()),
            Some(lost.instance)
        ),
        other => panic!("a runtime.failed record: {other:?}"),
    }
    assert!(
        !events.iter().any(
            |event| event.sequence() > mark && event.event_type() == EventType::CommandRejected
        ),
        "no command.rejected: no input was asked for"
    );
    lost.close();
}
