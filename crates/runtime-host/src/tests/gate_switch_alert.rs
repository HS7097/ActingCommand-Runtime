// SPDX-License-Identifier: AGPL-3.0-only

//! SWITCH-ALERT (0.12.147; the coordinator's ruling of 12-09, A1 to A8; `contracts/device-group.md`,
//! "A switch that keeps failing"). A failed switch before a run starts no ladder and writes no
//! terminal, so a switch that failed at every try told nobody: an instance's failed switches in a
//! row are now kept in memory, and once two of them have lasted
//! `scheduling.unavailable_probe.attention_after_ms` (one hour as shipped) from the first, the lease
//! sweep tells a person once per series (`instance_switch_failing_awaiting_person`).
//!
//! - 1: failures in a row across the threshold tell exactly once; a later failure tells no more.
//! - 2: a success between them ends the series: nothing is told at the threshold, and the next
//!   failures count from their own first.
//! - 3: a failure whose step's own code is of the class `planned_stop` (the game's update dialog)
//!   counts nothing, while its cooldown runs as before.
//! - 4: one failure tells nobody however long it waits; a second one after the threshold is told at
//!   the next tick.
//! - 5: nothing is told while a pause owns the instance; the resume ends the series. Fix round 1:
//!   the resume ends it before it lifts the pause, so no sweep tick in between tells of it.
//!
//! Fix round 1 (the review's S2 and its note 6):
//!
//! - 6: a direct run that takes no switch (the test-only switch off) and succeeds ends the series.
//! - 7: a startup run, which the host starts itself, that succeeds ends nothing, and the switch's
//!   refused renewal after it adds one to the series.
//! - 8: an emulator alone that declares a startup package, on the policy path (`gate_mapp2b`'s
//!   SWITCH-LONE fixture): two failed switches of scheduled runs are told once past the threshold.
//!
//! The fixture of 1 to 7 is an iOS handset alone on its device (its entry naming a group of one),
//! on the host's fake provider, as `gate_479_ios_entry`'s, so a person's direct run of it takes the
//! switch before its run; here on a manual Runtime clock that the kernel's waits and the test's own
//! steps move. Without a startup package the switch of a handset whose application is not in front
//! fails at `startup_package` with `startup_package_missing` after its one read, and with its own
//! application in front it succeeds and the run completes on its home. Each tick of the sweep's step
//! is run by the test as well as by the lease sweep; the told series is told once whichever runs
//! first, and when the sweep does, its record may still be on its way to the ledger as the test's
//! own tick returns, so a test that expects the warning waits for it (`the_warning`). Neutral names
//! only.

use super::gate_369_s6c::{instance_scope, pause, resume, send};
use super::gate_373_nav6::{GameRoot, script};
use super::gate_398_rd1b::resolved_handset;
use super::gate_479_f3a::bound_ios;
use super::gate_479_ios_entry::{completed_run, ending_entry, home_package};
use super::gate_mapp2b::{Bench, C, LAUNCHER, TASK_C};
use super::instance_workers::wait_until;
use super::*;
use crate::codes::HostCode;
use crate::failure_identity::identifier_text;
use actingcommand_contract::RuntimePayload;
use actingcommand_contract::outcome::{LadderClass, Outcome};
use serde_json::{Value, json};

const ALIAS: &str = "neutral.handset";
/// The group of one the handset's entry names.
const GROUP: &str = "device.handset";
/// The application the fake assigns the handset.
const APP: &str = "neutral.application";
/// The first pixel of the shared interrupt page `notice`, `gate_373_nav6`'s.
const WHITE: [u8; 3] = [255, 255, 255];
const STARTUP_MISSING: &str = "startup_package_missing";
const UPDATE_REQUIRED: &str = "contained_task_application_update_required";
/// The scheduler's refusal of a renewal asked with a token it does not hold.
const LEASE_MISMATCH: &str = "lease_mismatch";
/// `scheduling.unavailable_probe.attention_after_ms` as shipped (the ruling: one hour).
const HOUR_MS: u64 = 3_600_000;
const MINUTE_MS: u64 = 60_000;
/// The clock's step before each run, past the fixture scheduler's takeover cooldown (40 ms).
const APART_MS: u64 = 1_000;

/// An iOS handset alone on its device, on a manual Runtime clock.
struct Handset {
    host: RuntimeHost,
    state: Arc<FakeState>,
    clock: Arc<ManualRuntimeClock>,
    instance: InstanceId,
    package: PathBuf,
    _root: TempDir,
}

impl Handset {
    /// With `startup`, the neutral package is the handset's startup package; with `interrupt`, the
    /// game root holds `gate_373_nav6`'s feature package and that one shared interrupt entry.
    fn start(startup: bool, interrupt: Option<Value>) -> Self {
        let root = TempDir::new().expect("tempdir");
        let package = home_package(root.path());
        let packs = interrupt.map(|entry| {
            let mut game = GameRoot::new(root.path());
            game.features().bundle().pages().interrupts(json!([entry]));
            game
        });
        let state = Arc::new(FakeState::default());
        state.observed_open.store(true, Ordering::Release);
        state.physical_task_geometry.store(true, Ordering::Release);
        let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
        let instance = instance_id();
        let provider = FakeProvider::one(ALIAS, instance, Arc::clone(&state))
            .with_resolved_for(ALIAS, resolved_handset(ALIAS, instance, bound_ios()));
        let mut host_config = config(&root)
            .with_runtime_clock(clock.clone())
            .with_standard_packs_root(packs.as_ref().map(|game| game.root.clone()))
            .with_device_keys(BTreeMap::from([(instance, instance)]))
            .with_device_group_names(BTreeMap::from([(ALIAS.to_owned(), GROUP.to_owned())]));
        if startup {
            let request = ContainedTaskRequest::new(package.to_string_lossy().into_owned())
                .expect("the startup package's request");
            host_config =
                host_config.with_startup_packages(BTreeMap::from([(ALIAS.to_owned(), request)]));
        }
        let host = RuntimeHost::start(host_config, Arc::new(provider)).expect("runtime host");
        Self {
            host,
            state,
            clock,
            instance,
            package,
            _root: root,
        }
    }

    /// The fake's foreground answers `front` from now on (`None`: nothing of the handset's in
    /// front).
    fn front(&self, front: Option<&'static str>) {
        *self
            .state
            .foreground_script
            .lock()
            .expect("foreground script") =
            Some(Arc::new(move |_: usize, _: usize| front.map(str::to_owned)));
    }

    fn now_unix_ms(&self) -> u64 {
        self.clock.sample().expect("manual clock").unix_ms
    }

    /// The clock moved on to `unix_ms` (never back).
    fn advance_to(&self, unix_ms: u64) {
        self.clock
            .advance(unix_ms.saturating_sub(self.now_unix_ms()));
    }

    /// A person's run of the neutral package on `connection`, `APART_MS` after whatever came last.
    fn run(&self, connection: u64) -> RuntimeReceipt {
        self.clock.advance(APART_MS);
        let ids = IdentifierIssuer::new().expect("identifier issuer");
        send(
            &self.host,
            RuntimeOperation::run_contained_task(
                ALIAS,
                ids.mint_holder_id().expect("holder"),
                ContainedTaskRequest::new(self.package.to_string_lossy().into_owned())
                    .expect("the run's request"),
            ),
            connection,
        )
    }

    /// A run on `connection` whose switch fails at `startup_package` with `failure_code`.
    #[track_caller]
    fn failed_switch(&self, connection: u64, failure_code: &str) {
        self.failed_switch_at(connection, "startup_package", failure_code);
    }

    /// A run on `connection` whose switch fails at `step` with `failure_code`.
    #[track_caller]
    fn failed_switch_at(&self, connection: u64, step: &str, failure_code: &str) {
        let receipt = self.run(connection);
        assert_eq!(receipt.state(), RuntimeReceiptState::Failed, "{receipt:?}");
        let outcome = receipt.outcome();
        assert_eq!(
            outcome.code().as_str(),
            HostCode::ApplicationSwitchFailed.as_str(),
            "{outcome:?}"
        );
        assert_eq!(
            outcome.value("application_switch_step"),
            Some(&json!(step)),
            "{outcome:?}"
        );
        assert_eq!(
            outcome.value("failure_code"),
            Some(&json!(failure_code)),
            "{outcome:?}"
        );
    }

    /// The handset's series of failed switches as the host keeps it: since when, how many, told.
    fn series(&self) -> Option<(u64, u32, bool)> {
        self.host
            .switch_failing_for_test(ALIAS)
            .expect("the series")
    }

    /// One tick of the sweep's step.
    fn tick(&self) {
        self.host
            .switch_failing_tick_for_test()
            .expect("the sweep's tick");
    }

    /// Every `instance_switch_failing_awaiting_person` record, in ledger order, with its outcome.
    fn told(&self) -> Vec<(PersistedEvent, Outcome)> {
        told(&self.host)
    }

    /// How many times the switch's entry was reached since the host started.
    fn switch_entries(&self) -> u64 {
        self.host
            .switch_entries_for_test()
            .expect("the switch's entries")
    }

    fn close(self) {
        assert!(self.host.fatal_error().expect("runtime health").is_none());
        self.host.close().expect("close runtime host");
    }
}

/// Every `instance_switch_failing_awaiting_person` record of `host`, in ledger order, with its
/// outcome.
fn told(host: &RuntimeHost) -> Vec<(PersistedEvent, Outcome)> {
    host.query_persisted_events_for_test(EventQuery::default())
        .expect("ledger events")
        .into_iter()
        .filter_map(|event| {
            let outcome = match event.payload() {
                EventPayload::Runtime(RuntimePayload::Failed(record))
                    if record.outcome().code().as_str()
                        == HostCode::InstanceSwitchFailingAwaitingPerson.as_str() =>
                {
                    record.outcome().clone()
                }
                _ => return None,
            };
            Some((event, outcome))
        })
        .collect()
}

/// The one `instance_switch_failing_awaiting_person` record of `host`, with its outcome, once the
/// ledger holds it. The sweep's step marks the series told and then records it, and the Runtime's
/// own sweep thread (every 50 ms) may be the one that did, so that the test's own tick finds the
/// series told already with the record still to come. The wait ends at the record; one more tick of
/// the test's own then records whatever the step would still tell, and the ledger must hold that
/// one warning and no second.
#[track_caller]
fn the_warning(host: &RuntimeHost) -> (PersistedEvent, Outcome) {
    wait_until("the warning that a person is told", || {
        !told(host).is_empty()
    });
    host.switch_failing_tick_for_test()
        .expect("the sweep's tick");
    let mut records = told(host);
    assert_eq!(records.len(), 1, "one warning: {records:#?}");
    records.remove(0)
}

fn value(outcome: &Outcome, key: &str) -> Value {
    outcome.value(key).cloned().unwrap_or(Value::Null)
}

/// The ruling's A8 ①: two failed switches in a row, the second half an hour after the first, tell
/// nobody a millisecond short of the threshold; at it, exactly one warning under the handset, with
/// how long, the threshold, the failures counted and the latest step and code; the series stays,
/// told. A third failure and another hour tell no more. Fix round 1 (the review's S3): the series
/// begins at its first failure, between two reads of the clock around it, so the threshold below
/// is not the tested code's own word.
#[test]
fn switch_alert_1_failures_in_a_row_past_the_threshold_tell_once_and_no_more() {
    let shipped = actingcommand_runtime_config::DefaultsFile::shipped()
        .expect("the shipped defaults file parses")
        .1;
    assert_eq!(
        shipped["scheduling"]["unavailable_probe"]["attention_after_ms"],
        json!(HOUR_MS),
        "the threshold the series reads, one hour as shipped"
    );
    let handset = Handset::start(false, None);
    handset.front(None);
    let before = handset.now_unix_ms();
    handset.failed_switch(5101, STARTUP_MISSING);
    let after = handset.now_unix_ms();
    let (since, count, told) = handset.series().expect("the first failure begins a series");
    assert_eq!((count, told), (1, false));
    assert!(
        before < since && since <= after,
        "the series begins at its first failure: {before} {since} {after}"
    );
    handset.advance_to(since + HOUR_MS / 2);
    handset.failed_switch(5102, STARTUP_MISSING);
    assert_eq!(handset.series(), Some((since, 2, false)));
    handset.tick();
    assert!(handset.told().is_empty(), "short of the threshold");

    handset.advance_to(since + HOUR_MS - 1);
    handset.tick();
    assert!(handset.told().is_empty(), "a millisecond short of it");
    handset.clock.advance(1);
    handset.tick();
    let (event, outcome) = &the_warning(&handset.host);
    assert_eq!(event.severity(), EventSeverity::Warning);
    assert_eq!(event.links().instance_id(), Some(&handset.instance));
    assert_eq!(
        (
            value(outcome, "instance_id"),
            value(outcome, "elapsed_ms"),
            value(outcome, "limit_ms"),
            value(outcome, "count"),
            value(outcome, "application_switch_step"),
            value(outcome, "failure_code"),
        ),
        (
            json!(identifier_text(&handset.instance)),
            json!(HOUR_MS),
            json!(HOUR_MS),
            json!(2),
            json!("startup_package"),
            json!(STARTUP_MISSING),
        )
    );
    assert_eq!(handset.series(), Some((since, 2, true)), "told, it stays");

    handset.failed_switch(5103, STARTUP_MISSING);
    handset.clock.advance(HOUR_MS);
    handset.tick();
    assert_eq!(handset.told().len(), 1, "once per series");
    assert_eq!(handset.series(), Some((since, 3, true)));
    handset.close();
}

/// The ruling's A8 ②: two failed switches, then a run whose switch finds the handset's own
/// application in front and which completes: the series ends, and at the first failure's threshold
/// nobody is told. The next two failures begin a series of their own, told at its own threshold,
/// counted from its own first failure.
#[test]
fn switch_alert_2_a_success_between_ends_the_series_and_the_next_one_counts_anew() {
    let handset = Handset::start(false, None);
    handset.front(None);
    handset.failed_switch(5201, STARTUP_MISSING);
    let (first, _, _) = handset.series().expect("a series");
    handset.failed_switch(5202, STARTUP_MISSING);
    assert_eq!(handset.series(), Some((first, 2, false)));

    handset.front(Some(APP));
    completed_run(&handset.run(5203));
    assert_eq!(handset.series(), None, "the success ends the series");
    handset.advance_to(first + HOUR_MS);
    handset.tick();
    assert!(
        handset.told().is_empty(),
        "nobody is told of an ended series"
    );

    handset.front(None);
    handset.failed_switch(5204, STARTUP_MISSING);
    let (again, count, told) = handset.series().expect("a series of its own");
    assert_eq!((count, told), (1, false));
    assert!(again >= first + HOUR_MS, "it begins anew: {again} {first}");
    handset.failed_switch(5205, STARTUP_MISSING);
    handset.advance_to(again + HOUR_MS - 1);
    handset.tick();
    assert!(
        handset.told().is_empty(),
        "counted from its own first failure"
    );
    handset.clock.advance(1);
    handset.tick();
    let (_, outcome) = &the_warning(&handset.host);
    assert_eq!(
        (value(outcome, "elapsed_ms"), value(outcome, "count")),
        (json!(HOUR_MS), json!(2))
    );
    handset.close();
}

/// The ruling's A8 ③: a startup run that meets the game's update dialog fails the switch with
/// `contained_task_application_update_required`, a code of the class `planned_stop`; two such
/// failures an hour apart begin no series and tell nobody, while each starts the switch cooldown as
/// before.
#[test]
fn switch_alert_3_a_planned_stop_counts_nothing() {
    assert_eq!(
        actingcommand_runtime_config::ladder_class_of(UPDATE_REQUIRED),
        Some(LadderClass::PlannedStop)
    );
    let handset = Handset::start(true, Some(ending_entry("application_update_required")));
    script(&handset.state, |_, _| vec![(0, WHITE)]);
    handset.front(None);
    handset.failed_switch(5301, UPDATE_REQUIRED);
    assert!(
        handset
            .host
            .switch_cooldown_remaining_ms_for_test(ALIAS)
            .expect("the cooldown")
            .is_some(),
        "the cooldown runs as before"
    );
    assert_eq!(handset.series(), None, "it does not count");
    let first = handset.now_unix_ms();
    handset.advance_to(first + HOUR_MS);
    handset.failed_switch(5302, UPDATE_REQUIRED);
    assert_eq!(handset.series(), None, "neither does the second");
    handset.tick();
    assert!(handset.told().is_empty(), "nobody is told");
    handset.close();
}

/// The ruling's A8 ④: one failed switch and two hours with no task due tell nobody, the series
/// holding the one failure, untold; a second failure is told at the next tick, with how long the
/// series has lasted.
#[test]
fn switch_alert_4_one_failure_tells_nobody_and_a_second_is_told_at_the_next_tick() {
    let handset = Handset::start(false, None);
    handset.front(None);
    handset.failed_switch(5401, STARTUP_MISSING);
    let (since, _, _) = handset.series().expect("a series");
    handset.advance_to(since + 2 * HOUR_MS);
    handset.tick();
    assert!(handset.told().is_empty(), "one failure tells nobody");
    assert_eq!(handset.series(), Some((since, 1, false)));

    handset.failed_switch(5402, STARTUP_MISSING);
    handset.tick();
    let (_, outcome) = &the_warning(&handset.host);
    let elapsed = outcome
        .value("elapsed_ms")
        .and_then(Value::as_u64)
        .expect("elapsed_ms");
    assert!(elapsed >= 2 * HOUR_MS, "{outcome:?}");
    assert_eq!(value(outcome, "count"), json!(2));
    assert_eq!(handset.series(), Some((since, 2, true)));
    handset.close();
}

/// The ruling's A8 ⑤: two failed switches, then a person's pause of the handset: at the threshold
/// nobody is told, the series untold and still there; the resume ends it, and nobody is told after
/// it.
#[test]
fn switch_alert_5_a_pause_holds_the_word_and_the_resume_ends_the_series() {
    let handset = Handset::start(false, None);
    handset.front(None);
    handset.failed_switch(5501, STARTUP_MISSING);
    let (since, _, _) = handset.series().expect("a series");
    handset.failed_switch(5502, STARTUP_MISSING);
    let paused = pause(&handset.host, instance_scope(ALIAS), 5503);
    assert_eq!(paused.state(), RuntimeReceiptState::Completed, "{paused:?}");

    handset.advance_to(since + HOUR_MS);
    handset.tick();
    assert!(handset.told().is_empty(), "the pause owns the handset");
    assert_eq!(handset.series(), Some((since, 2, false)), "untold, kept");

    let resumed = resume(&handset.host, instance_scope(ALIAS), 5504);
    assert_eq!(
        resumed.state(),
        RuntimeReceiptState::Completed,
        "{resumed:?}"
    );
    assert_eq!(handset.series(), None, "the resume ends the series");
    handset.tick();
    assert!(handset.told().is_empty(), "nobody is told after it");
    handset.close();
}

/// Fix round 1 (the review's S2): two failed switches, then the test-only switch off and a
/// person's run of the handset that takes no switch (the switch's entry not reached) and completes:
/// the run's own success ends the series, the only thing here that can (no switch ran, nothing was
/// resumed or removed), and at the first failure's threshold nobody is told.
#[test]
fn switch_alert_6_a_run_that_succeeds_with_no_switch_ends_the_series() {
    let handset = Handset::start(false, None);
    handset.front(None);
    handset.failed_switch(5601, STARTUP_MISSING);
    let (since, _, _) = handset.series().expect("a series");
    handset.failed_switch(5602, STARTUP_MISSING);
    assert_eq!(handset.series(), Some((since, 2, false)));

    handset
        .host
        .switch_off_for_test(true)
        .expect("the test-only switch");
    handset.front(Some(APP));
    let entries = handset.switch_entries();
    completed_run(&handset.run(5603));
    assert_eq!(handset.switch_entries(), entries, "the run took no switch");
    assert_eq!(handset.series(), None, "the run's success ends the series");
    handset.advance_to(since + HOUR_MS);
    handset.tick();
    assert!(
        handset.told().is_empty(),
        "nobody is told of an ended series"
    );
    handset.close();
}

/// Fix round 1 (the review's S2): with the startup package declared and nothing of the handset's
/// in front, each switch runs the startup package, a run the host starts itself, which reaches its
/// home (its restart the device's one command each time); the renewal after it is refused
/// (`lease_mismatch`, the test-only hook), so the switch fails at `lease_renewal`, which it reaches
/// only after a startup run that succeeded. That success ends nothing: the second such switch adds
/// one to the series the first began, from the same first failure.
#[test]
fn switch_alert_7_a_startup_run_that_succeeds_ends_nothing_and_a_refused_renewal_counts() {
    let handset = Handset::start(true, None);
    handset.front(None);
    handset
        .host
        .refuse_next_switch_renewal_for_test()
        .expect("the renewal is refused");
    handset.failed_switch_at(5701, "lease_renewal", LEASE_MISMATCH);
    let (since, count, told) = handset.series().expect("a series");
    assert_eq!((count, told), (1, false));

    handset
        .host
        .refuse_next_switch_renewal_for_test()
        .expect("the renewal is refused");
    handset.failed_switch_at(5702, "lease_renewal", LEASE_MISMATCH);
    let actions = handset
        .state
        .application_actions
        .lock()
        .expect("fake application actions")
        .clone();
    assert_eq!(
        actions,
        [
            ApplicationLifecycleAction::Restart,
            ApplicationLifecycleAction::Restart
        ],
        "each switch's startup run ran, and no task's run"
    );
    assert_eq!(
        handset.series(),
        Some((since, 2, false)),
        "the startup run's success ended nothing, and the refused renewal counts"
    );
    handset.close();
}

/// Fix round 1 (the review's note 6): the case that brought the ruling, an emulator alone that
/// declares a startup package, on the policy path (`gate_mapp2b`'s SWITCH-LONE fixture, its
/// instance C). A launcher is in front and C's startup run reaches no home (its frames show no
/// page it knows), so the switches of two scheduled runs of C fail at `startup_package`, the second
/// forty minutes after the first (past C's switch cooldown, which the Runtime's monotonic clock
/// ends). A millisecond short of an hour from the first failure nobody is told; at it, exactly one
/// warning under C, with the two failures and the latest step and code.
#[test]
fn switch_alert_8_an_emulator_alone_on_the_policy_path_is_told_once() {
    let bench = Bench::lone_startup();
    let evaluation = bench.evaluate(POLICY_NOW_UNIX_MS);
    let context = bench.grant(&evaluation, TASK_C);
    bench.front(C, Some(LAUNCHER));
    bench
        .state(C)
        .unknown_capture
        .store(true, Ordering::Release);
    let first = bench.run(&context).expect_err("the switch fails");
    assert_eq!(
        first.code(),
        HostCode::ApplicationSwitchFailed.as_str(),
        "{first:?}"
    );
    let series = || bench.host.switch_failing_for_test(C).expect("C's series");
    let (since, count, told_yet) = series().expect("a series");
    assert_eq!((count, told_yet), (1, false));

    bench.clock().advance(40 * MINUTE_MS);
    let again_unix_ms = bench.clock().sample().expect("manual clock").unix_ms;
    let again = bench.evaluate(again_unix_ms);
    let context = bench.grant(&again, TASK_C);
    let second = bench.run(&context).expect_err("the switch fails again");
    assert_eq!(
        second.code(),
        HostCode::ApplicationSwitchFailed.as_str(),
        "{second:?}"
    );
    let failure_code = second
        .outcome()
        .value("failure_code")
        .cloned()
        .expect("the step's own code");
    assert_eq!(series(), Some((since, 2, false)));

    bench.clock().set_unix_ms(since + HOUR_MS - 1);
    bench
        .host
        .switch_failing_tick_for_test()
        .expect("the sweep's tick");
    assert!(told(&bench.host).is_empty(), "a millisecond short of it");
    bench.clock().set_unix_ms(since + HOUR_MS);
    bench
        .host
        .switch_failing_tick_for_test()
        .expect("the sweep's tick");
    let (event, outcome) = &the_warning(&bench.host);
    assert_eq!(event.links().instance_id(), Some(&bench.id(C)));
    assert_eq!(
        (
            value(outcome, "count"),
            value(outcome, "application_switch_step"),
            value(outcome, "failure_code"),
        ),
        (json!(2), json!("startup_package"), failure_code)
    );
    assert_eq!(series(), Some((since, 2, true)));
    assert!(bench.host.fatal_error().expect("runtime health").is_none());
    bench.close();
}
