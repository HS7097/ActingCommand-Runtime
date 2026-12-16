// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #437 AG-1 (0.12.135; the coordinator's rulings of 12-05, 2 to 5, and their acceptance
// scenarios; contracts/device-group.md, "Handsets of one Android device";
// contracts/runtime-config.md, "The `device_state` section"): two members A and B of one device
// group, each an Android handset bound to one device (one made-up serial) and each of its own
// application, through the host. The host is handed the member → device key map and the group's
// name as the assembly builds them; one fake handset answers the device state of both aliases, as
// one device does, and records every command that reaches it; the fake watch reports nothing by
// itself, so a test hands the host its lists. A manual Runtime clock moves only by the kernel's
// waits and by a test's own step; nothing sleeps. The sampler's own interval is an hour, so it stays
// quiet. The serial is a neutral fake, distinct from the other test modules', and no record names
// it.
//
// - ag1_h1: one sample reads the device once, through the device key's member, and writes the
//   device facts of both members.
// - ag1_h2: a sample that reads the device hot holds both members at once, each with its own record
//   and its availability withdrawn under `device_state:thermal`; one below the resume level lifts
//   both.
// - ag1_h3: A's start gate that meets a keyguard waiting for a person ends A's run `device_locked`
//   and holds B too (B's own `device_locked` record, both unavailable); the next sample after the
//   unlock lifts both.
// - ag1_h4: under the in-use gate, the second member's application (in id order) left in front is
//   no other application for the first one's run; another one holds both; once the second's
//   application is in front again, the look after the backoff, read through the first, lifts both.
// - ag1_h5: one `offline` episode of the device sends one reconnect, though both members wait, each
//   with its own `device_link_waiting`; the next episode sends one again.
// - ag1_h6: a person's launch of B with A's application in front stops A alone and starts B; then a
//   launch of A with B's in front stops B alone.
// - ag1_h7 (fix round 1, the coordinator's ruling 15): A's start gate that reads the phone hot, then
//   cooled but unplugged and low, ends A's runs with no input and holds B too, each time with B's
//   own record and both unavailable; A's gates lift both, the thermal hold once cooled and the
//   battery's once plugged in. The gate passed and A's input are B's too, and a sample skipped
//   while the device's link is not `device` puts off both members.

use super::gate_398_rd1b::{bound, last_availability, resolved_handset};
use super::gate_398_rd2::{fact, instance_facts};
use super::instance_workers::phases;
use super::*;
use crate::codes::{DeviceHold, DeviceStateHostCode, HostCode};
use actingcommand_contract::outcome::{Code, Outcome};
use actingcommand_contract::{DeviceLinkState, RuntimeConfigManifest, RuntimeLifecyclePhase};
use actingcommand_device::codes::DeviceStateCode;
use actingcommand_device::{DeviceStateRead, handset_label};
use actingcommand_execution_kernel::DeviceLinkWatchEvent;
use actingcommand_runtime_config::{
    DefaultsFile, annotate_settable, mechanism_rows, render_parameters,
};
use serde_json::{Value, json};

const A: &str = POLICY_INSTANCE_ALIAS;
const B: &str = POLICY_INSTANCE_ALIAS_B;
const GROUP: &str = "device.handset";
const APP_A: &str = "neutral.member.a";
const APP_B: &str = "neutral.member.b";
/// An application no member is assigned.
const APP_OTHER: &str = "com.example.other";
const SERIAL: &str = "TESTSERIAL4371";
const QUIET_MS: u64 = 3_600_000;
/// The in-use backoff of ag1_h4: the least the key takes.
const IN_USE_BACKOFF_MS: u64 = 10_000;

/// The configuration manifest of a start whose `device_state` section is `device_state` over the
/// sampler's quiet interval (an hour, and a TTL of at least that) and whose `device_link` section
/// is `device_link`, as actingd assembles it.
fn manifest(device_state: &Value, device_link: &Value) -> RuntimeConfigManifest {
    let mut merged = json!({
        "sample_interval_ms": QUIET_MS,
        "fact_ttl_ms": QUIET_MS
    });
    for (key, value) in device_state.as_object().expect("a section object") {
        merged[key] = value.clone();
    }
    let (_, defaults) = DefaultsFile::shipped().expect("the defaults file parses");
    let mut parameters = render_parameters(
        &mechanism_rows(),
        &[],
        &defaults,
        &json!({ "device_state": merged, "device_link": device_link }),
        &|_| None,
    )
    .expect("the sections resolve");
    annotate_settable(&mut parameters).expect("every key is in the key table");
    RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters,
    }
}

/// The started host of the group A and B on one handset.
struct Group {
    root: TempDir,
    host: RuntimeHost,
    clock: Arc<ManualRuntimeClock>,
    handset: Arc<FakeHandset>,
    watches: Arc<FakeLinkWatches>,
    ids: BTreeMap<&'static str, InstanceId>,
    states: BTreeMap<&'static str, Arc<FakeState>>,
}

/// The group's host, its `device_state` section `device_state` and its `device_link` section
/// `device_link`.
fn group(device_state: &Value, device_link: &Value) -> Group {
    let root = TempDir::new().expect("tempdir");
    let handset = Arc::new(FakeHandset::default());
    let watches = Arc::new(FakeLinkWatches::default());
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let members = [(A, APP_A), (B, APP_B)];
    let ids = members
        .iter()
        .map(|(alias, _)| (*alias, instance_id()))
        .collect::<BTreeMap<_, _>>();
    let states = members
        .iter()
        .map(|(alias, application)| {
            let state = Arc::new(FakeState::default());
            state.observed_open.store(true, Ordering::Release);
            *state.application_id.lock().expect("fake application id") =
                Some((*application).to_owned());
            (*alias, state)
        })
        .collect::<BTreeMap<_, _>>();
    let device = ids[A].min(ids[B]);
    let mut provider = FakeProvider::from_entries(
        members
            .iter()
            .map(|(alias, _)| ((*alias).to_owned(), ids[alias], Arc::clone(&states[alias]))),
    )
    .with_device_endpoints()
    .with_link_watch(Arc::clone(&watches));
    for (alias, _) in members {
        provider = provider
            .with_resolved_for(
                alias,
                resolved_handset(alias, ids[alias], bound(alias, SERIAL)),
            )
            .with_handset(alias, Arc::clone(&handset));
    }
    let host = RuntimeHost::start(
        config(&root)
            .with_policy_inputs(PolicyInputSnapshot::new(
                pending_policy_facts(),
                pending_policy_resources(),
            ))
            .with_config_manifest(manifest(device_state, device_link))
            .with_runtime_clock(clock.clone())
            .with_device_keys(BTreeMap::from([(ids[A], device), (ids[B], device)]))
            .with_device_group_names(BTreeMap::from([
                (A.to_owned(), GROUP.to_owned()),
                (B.to_owned(), GROUP.to_owned()),
            ])),
        Arc::new(provider),
    )
    .expect("the group's host");
    Group {
        root,
        host,
        clock,
        handset,
        watches,
        ids,
        states,
    }
}

impl Group {
    /// The members in id order: the device key's member, the one each sample reads through, first.
    fn in_id_order(&self) -> (&'static str, &'static str) {
        if self.ids[A] < self.ids[B] {
            (A, B)
        } else {
            (B, A)
        }
    }

    /// One direct run of the neutral package on `alias`.
    fn run(&self, alias: &str) -> RuntimeReceipt {
        let package = super::gate_369s5::direct_run_package(&self.root, &self.states[alias]);
        let ids = IdentifierIssuer::new().expect("identifier issuer");
        self.host
            .process_request_for_test(
                &runtime_request(
                    &ids,
                    RuntimeOperation::run_contained_task(
                        alias,
                        ids.mint_holder_id().expect("holder"),
                        ContainedTaskRequest::new(package).expect("task request"),
                    ),
                ),
                ConnectionId::new(4371).expect("connection"),
            )
            .expect("the run's receipt")
    }

    /// A person's launch of `alias`'s application, completed.
    fn launch(&self, alias: &str) {
        let ids = IdentifierIssuer::new().expect("identifier issuer");
        let launched = self
            .host
            .process_request_for_test(
                &runtime_request(
                    &ids,
                    RuntimeOperation::application_lifecycle(
                        alias,
                        ids.mint_holder_id().expect("holder"),
                        ApplicationLifecycleAction::Launch,
                    ),
                ),
                ConnectionId::new(4372).expect("connection"),
            )
            .expect("the launch's receipt");
        assert_eq!(
            launched.state(),
            RuntimeReceiptState::Completed,
            "{launched:?}"
        );
    }

    /// `alias`'s device reports `front` in the foreground from now on.
    fn front(&self, alias: &str, front: &'static str) {
        *self.states[alias]
            .foreground_script
            .lock()
            .expect("foreground script") =
            Some(Arc::new(move |_: usize, _: usize| Some(front.to_owned())));
    }

    /// Every application command that reached `alias`'s application.
    fn actions(&self, alias: &str) -> Vec<ApplicationLifecycleAction> {
        self.states[alias]
            .application_actions
            .lock()
            .expect("fake application actions")
            .clone()
    }

    fn sample(&self) {
        self.host.device_state_sample_for_test().expect("a sample");
    }

    /// What the machine keeps of `alias`'s times: its last interaction, the screen-off timeout it
    /// knows, and when its next sample is due.
    fn times(&self, alias: &str) -> (Option<u64>, Option<u64>, u64) {
        let times = self
            .host
            .device_state_times_for_test(self.ids[alias])
            .expect("the machine")
            .expect("a member the machine watches");
        (
            times.last_interaction_ms,
            times.screen_off_timeout_ms,
            times.next_sample_ms,
        )
    }

    /// How many power reads reached the handset.
    fn power_reads(&self) -> usize {
        self.handset
            .commands()
            .into_iter()
            .filter(|command| *command == FakeHandsetCommand::Read(DeviceStateRead::Power))
            .count()
    }

    /// One list of the watch: both members' links in `state`, as the watch reports one serial.
    fn list(&self, state: DeviceLinkState) {
        self.host
            .device_link_event_for_test(DeviceLinkWatchEvent::Links(BTreeMap::from([
                (A.to_owned(), state),
                (B.to_owned(), state),
            ])))
            .expect("the host applies the list");
    }

    fn events(&self) -> Vec<PersistedEvent> {
        self.host
            .query_persisted_events_for_test(EventQuery::default())
            .expect("ledger events")
    }

    /// Both members' availability: `(available, source)` of each.
    fn availability(&self) -> [(bool, String); 2] {
        let events = self.events();
        [last_availability(&events, A), last_availability(&events, B)]
    }

    fn close(self) {
        assert!(self.host.fatal_error().expect("runtime health").is_none());
        for event in self.events() {
            let shown = format!("{:?}", event.payload());
            assert!(
                !shown.contains(SERIAL),
                "a record names the serial: {shown}"
            );
        }
        self.host.close().expect("close the group's host");
    }
}

/// The `device_label` of each `device_state_observed` record with `code`, in label order (the
/// members' records follow their id order, which the fixture does not fix).
fn state_labels(events: &[PersistedEvent], code: impl Into<Code> + Copy) -> Vec<String> {
    let mut labels = phases(events)
        .into_iter()
        .filter_map(|(_, phase)| match phase {
            RuntimeLifecyclePhase::DeviceStateObserved { outcome } if outcome.is(code) => {
                outcome_str(&outcome, "device_label").map(str::to_owned)
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    labels.sort();
    labels
}

/// The `device_hold` of each `device_hold_lifted` record, by its `device_label`, in label order.
fn lifted(events: &[PersistedEvent]) -> Vec<(String, String)> {
    let mut lifted = phases(events)
        .into_iter()
        .filter_map(|(_, phase)| match phase {
            RuntimeLifecyclePhase::DeviceStateObserved { outcome }
                if outcome.is(DeviceStateHostCode::HoldLifted) =>
            {
                Some((
                    outcome_str(&outcome, "device_label")?.to_owned(),
                    outcome_str(&outcome, "device_hold")?.to_owned(),
                ))
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    lifted.sort();
    lifted
}

/// The `device_label` of each `device_link_waiting` record, in label order.
fn waiting_labels(events: &[PersistedEvent]) -> Vec<String> {
    let mut labels = phases(events)
        .into_iter()
        .filter_map(|(_, phase)| match phase {
            RuntimeLifecyclePhase::DeviceLinkObserved { outcome }
                if outcome.code().as_str() == HostCode::DeviceLinkWaiting.as_str() =>
            {
                outcome_str(&outcome, "device_label").map(str::to_owned)
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    labels.sort();
    labels
}

/// Both members' labels, in label order.
fn both_labels() -> Vec<String> {
    let mut labels = vec![handset_label(A), handset_label(B)];
    labels.sort();
    labels
}

/// Both members' `device_hold_lifted` of `hold`, in label order.
fn both_lifted(hold: DeviceHold) -> Vec<(String, String)> {
    both_labels()
        .into_iter()
        .map(|label| (label, hold.as_str().to_owned()))
        .collect()
}

/// The run did not start: it failed before its first step with `code`, not fatally.
fn assert_refused(receipt: &RuntimeReceipt, code: impl Into<Code> + Copy) -> Outcome {
    assert_eq!(receipt.state(), RuntimeReceiptState::Failed, "{receipt:?}");
    assert!(!receipt.error_projection().expect("the run's failure").fatal);
    let outcome = receipt.outcome().clone();
    assert!(outcome.is(code), "{outcome:?}");
    outcome
}

fn assert_completed(receipt: &RuntimeReceipt) {
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
}

/// Both members unavailable under `source`.
#[track_caller]
fn assert_both_held(group: &Group, source: &str) {
    for (alias, availability) in [A, B].into_iter().zip(group.availability()) {
        assert_eq!(availability, (false, source.to_owned()), "{alias}");
    }
}

/// Both members available.
#[track_caller]
fn assert_both_available(group: &Group) {
    for (alias, (available, source)) in [A, B].into_iter().zip(group.availability()) {
        assert!(available, "{alias}: {source}");
    }
}

/// The acceptance scenario "one sample cycle reads the device once": the sample of both members is
/// one consultation of the handset and one power read (through the device key's member); both
/// members' device facts are written from it.
#[test]
fn ag1_h1_one_sample_reads_the_device_once_and_writes_both_members_facts() {
    let group = group(&json!({}), &json!({}));
    let (consulted, reads) = (group.handset.consulted(), group.power_reads());
    group.sample();
    assert_eq!(group.handset.consulted() - consulted, 1, "one consultation");
    assert_eq!(group.power_reads() - reads, 1, "one power read");
    for alias in [A, B] {
        let facts = instance_facts(&group.host, group.ids[alias]);
        assert_eq!(
            fact(&facts, "device.thermal"),
            Some(ContractFactValue::String("none".to_owned())),
            "{alias}"
        );
        assert_eq!(
            fact(&facts, "device.screen"),
            Some(ContractFactValue::String("awake".to_owned())),
            "{alias}"
        );
    }
    group.close();
}

/// The acceptance scenario "a sample reads the device hot": one read holds both members at once,
/// each with its own `device_thermal_hold` record and its availability withdrawn under
/// `device_state:thermal`; a sample below the resume level lifts both, each with its own
/// `device_hold_lifted`, and both are available again.
#[test]
fn ag1_h2_a_hot_sample_holds_both_members_and_a_cool_one_lifts_both() {
    let group = group(&json!({}), &json!({}));
    group.handset.script(|state| state.thermal_status = 3);
    let consulted = group.handset.consulted();
    group.sample();
    assert_eq!(group.handset.consulted() - consulted, 1, "one read");
    assert_eq!(
        state_labels(&group.events(), DeviceStateHostCode::ThermalHold),
        both_labels()
    );
    assert_both_held(&group, "device_state:thermal");

    group.handset.script(|state| state.thermal_status = 1);
    group.sample();
    assert_eq!(lifted(&group.events()), both_lifted(DeviceHold::Thermal));
    assert_both_available(&group);
    group.close();
}

/// The acceptance scenario "a start gate finds the handset locked": A's run meets a keyguard that
/// waits for a person, ends `device_locked` before any input (A's own record of it is its run's
/// failure), and B is held too: B's `device_locked` record, both unavailable under
/// `device_state:locked`. Once a person unlocked the phone, the next sample lifts both.
#[test]
fn ag1_h3_a_member_whose_start_gate_finds_the_phone_locked_holds_the_other_member_too() {
    let group = group(&json!({}), &json!({}));
    group.handset.script(|state| {
        state.keyguard_showing = true;
        state.keyguard_secure = true;
    });
    let refused = assert_refused(&group.run(A), DeviceStateCode::DeviceLocked);
    assert_eq!(
        outcome_str(&refused, "device_label"),
        Some(handset_label(A).as_str())
    );
    assert_eq!(
        group.states[A].input_count.load(Ordering::Acquire),
        0,
        "no input"
    );
    assert_eq!(
        state_labels(&group.events(), DeviceStateCode::DeviceLocked),
        [handset_label(B)]
    );
    assert_both_held(&group, "device_state:locked");

    group.handset.script(|state| state.keyguard_showing = false);
    group.sample();
    assert_eq!(lifted(&group.events()), both_lifted(DeviceHold::Locked));
    assert_both_available(&group);
    group.close();
}

/// The acceptance scenario "the in-use gate is on", the members in id order `first` (the device key's
/// member, which each sample reads through) and `second`: the second's application left in front by
/// its last run is no other application, so the first's run starts; an application no member is
/// assigned holds the first's run (`device_in_use`) and the second too (its own `device_in_use`
/// record, both unavailable under `device_state:in_use`); with the second's application in front
/// again, the sample's look after the backoff, read through the first, finds no other application
/// and lifts both.
#[test]
fn ag1_h4_another_members_application_in_front_is_no_other_application() {
    let group = group(
        &json!({"in_use_gate": true, "in_use_backoff_ms": IN_USE_BACKOFF_MS}),
        &json!({}),
    );
    let (first, second) = group.in_id_order();
    let second_application = if second == A { APP_A } else { APP_B };
    group
        .handset
        .script(|state| state.foreground = Some(second_application));
    assert_completed(&group.run(first));
    assert!(
        state_labels(&group.events(), DeviceStateHostCode::InUse).is_empty(),
        "nothing is held"
    );
    assert_both_available(&group);

    group
        .handset
        .script(|state| state.foreground = Some(APP_OTHER));
    assert_refused(&group.run(first), DeviceStateHostCode::InUse);
    assert_eq!(
        state_labels(&group.events(), DeviceStateHostCode::InUse),
        [handset_label(second)]
    );
    assert_both_held(&group, "device_state:in_use");

    group
        .handset
        .script(|state| state.foreground = Some(second_application));
    group.clock.advance(IN_USE_BACKOFF_MS);
    group.sample();
    assert_eq!(lifted(&group.events()), both_lifted(DeviceHold::InUse));
    assert_both_available(&group);
    group.close();
}

/// The acceptance scenario "one link drop sends one reconnect": under `kick_once`, the device's
/// `offline` reported for both members sends one reconnect, A's, though each member waits with its
/// own `device_link_waiting`; the same list again sends nothing; back at `device` and `offline`
/// again, one more.
#[test]
fn ag1_h5_one_offline_episode_of_the_device_sends_one_reconnect() {
    let group = group(&json!({}), &json!({"offline_action": "kick_once"}));
    let (first, _) = group.in_id_order();
    group.list(DeviceLinkState::Device);
    group.list(DeviceLinkState::Offline);
    assert_eq!(group.watches.reconnects(), [first.to_owned()]);
    assert_eq!(
        waiting_labels(&group.events()),
        both_labels(),
        "each member waits"
    );
    group.list(DeviceLinkState::Offline);
    assert_eq!(group.watches.reconnects(), [first.to_owned()]);
    group.list(DeviceLinkState::Device);
    group.list(DeviceLinkState::Offline);
    assert_eq!(
        group.watches.reconnects(),
        [first.to_owned(), first.to_owned()]
    );
    group.close();
}

/// The acceptance scenario "two Android members take turns": B's launch while its device reports
/// A's package in front stops A alone and launches B; A's launch while it reports B's stops B
/// alone and launches A.
#[test]
fn ag1_h6_a_member_in_front_named_by_its_package_is_the_one_stopped() {
    let group = group(&json!({}), &json!({}));
    group.front(B, APP_A);
    group.launch(B);
    assert_eq!(group.actions(A), [ApplicationLifecycleAction::Stop]);
    assert_eq!(group.actions(B), [ApplicationLifecycleAction::Launch]);

    group.front(A, APP_B);
    group.launch(A);
    assert_eq!(
        group.actions(A),
        [
            ApplicationLifecycleAction::Stop,
            ApplicationLifecycleAction::Launch
        ]
    );
    assert_eq!(
        group.actions(B),
        [
            ApplicationLifecycleAction::Launch,
            ApplicationLifecycleAction::Stop
        ]
    );
    group.close();
}

/// Fix round 1 (the coordinator's ruling 15): what A's start gate reads of the device's power is
/// B's too. A's gate that reads the phone hot ends A's run `device_thermal_hold` with no input and
/// holds B (its own `device_thermal_hold` record, both unavailable under `device_state:thermal`);
/// A's next gate reads it cooled below the resume level but unplugged and low: the thermal hold of
/// both lifts (a `device_hold_lifted` each), A's run ends `device_battery_low` with no input and B
/// is held (its own `device_battery_low` record, both unavailable under
/// `device_state:battery_low`); plugged in again, A's gate lifts that of both and A's run
/// completes, both available. That gate passed is B's too (the screen-off timeout it read), A's
/// input, one step of the clock after it, is B's last interaction, and a sample skipped because the
/// device's link is not `device` puts off both members' next samples. Workflow #515 NO-WAKE: under
/// `device_state.screen_asleep` `wake`, the one value under which the start gate reads the
/// screen-off timeout.
#[test]
fn ag1_h7_a_start_gate_that_reads_the_phone_hot_or_low_holds_and_lifts_the_other_member_too() {
    const TIMEOUT_MS: u64 = 300_000;
    const STEP_MS: u64 = 1;
    let group = group(&json!({"screen_asleep": "wake"}), &json!({}));
    group.handset.script(|state| state.thermal_status = 3);
    let refused = assert_refused(&group.run(A), DeviceStateHostCode::ThermalHold);
    assert_eq!(outcome_str(&refused, "thermal_status"), Some("severe"));
    assert_eq!(
        group.states[A].input_count.load(Ordering::Acquire),
        0,
        "no input"
    );
    assert_eq!(
        state_labels(&group.events(), DeviceStateHostCode::ThermalHold),
        [handset_label(B)]
    );
    assert_both_held(&group, "device_state:thermal");

    group.handset.script(|state| {
        state.thermal_status = 1;
        state.ac_powered = false;
        state.usb_powered = false;
        state.battery_status = 3;
        state.battery_level = 10;
    });
    let refused = assert_refused(&group.run(A), DeviceStateHostCode::BatteryLow);
    assert_eq!(
        refused.value("battery_percent").and_then(Value::as_i64),
        Some(10)
    );
    assert_eq!(
        group.states[A].input_count.load(Ordering::Acquire),
        0,
        "no input"
    );
    assert_eq!(lifted(&group.events()), both_lifted(DeviceHold::Thermal));
    assert_eq!(
        state_labels(&group.events(), DeviceStateHostCode::BatteryLow),
        [handset_label(B)]
    );
    assert_both_held(&group, "device_state:battery_low");

    group.handset.script(|state| {
        state.usb_powered = true;
        state.battery_status = 4;
        state.screen_off_timeout_ms = TIMEOUT_MS;
    });
    let clock = Arc::clone(&group.clock);
    *group.states[A].capture_hook.lock().expect("capture hook") =
        Some(Box::new(move || clock.advance(STEP_MS)));
    assert_completed(&group.run(A));
    let mut both = both_lifted(DeviceHold::Thermal);
    both.extend(both_lifted(DeviceHold::BatteryLow));
    both.sort();
    assert_eq!(lifted(&group.events()), both);
    assert_both_available(&group);
    let (a_last, _, _) = group.times(A);
    let (b_last, b_timeout, _) = group.times(B);
    assert_eq!(b_timeout, Some(TIMEOUT_MS), "the gate passed is B's too");
    assert_eq!(b_last, a_last, "A's input is B's last interaction");

    group.list(DeviceLinkState::Device);
    group.list(DeviceLinkState::Offline);
    group.clock.advance(STEP_MS);
    group.sample();
    let (_, _, a_next) = group.times(A);
    let (_, _, b_next) = group.times(B);
    assert_eq!(b_next, a_next, "the skipped sample puts off both members");
    group.close();
}
