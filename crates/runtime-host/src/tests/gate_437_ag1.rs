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
//
// Since 0.12.198 (contracts/runtime-config.md, "The `device_link` section"; production, 2026-12-28:
// after a start only one of a phone's two applications could be dispatched to): both members come back
// with their phone, and a member's availability names no link state the phone is not in.
// - ag1_h8: a start whose first list has the phone at `device`: both available, nothing more prepared
//   and no wait recorded.
// - ag1_h9: the last Runtime left both `unwatched` and B paused, so the next start passes B over: B's
//   availability names the self-check, not that state, and the phone's list opens nothing of B's; B's
//   resume prepares it once, and it is back.
// - ag1_h10: B's self-check fails, at the start and at its restore: B alone is unavailable, for its
//   self-check, and comes back by the restore's next try.
// - ag1_h11: the phone gone and back: both wait, both are withheld until they are prepared, both are
//   restored; under the global pause alike.
// - ag1_h12: the first list late: both `unwatched`, then restored with nobody asked.
// - ag1_h13: a person's self-check of A after the watch failed: A is available by it, B no longer under
//   `unwatched`, and the new watch's list brings both back.
// - ag1_h14: the phone back while it is held for an unconfirmed close of A's: B's restore waits for
//   the hold's end, told once, refused nothing and spending no try.
// - ag1_h15: B paused and A not, the phone gone and back or its first list late: A alone is prepared
//   and back, nothing of B's is opened until its resume.
// - ag1_h16: a pause that ends with no reconnect of its own: the link's restore prepares B.
// - ag1_h17: the last Runtime left both under a thermal hold and B paused: B's availability names no
//   hold that does not stand.

use super::gate_369_s6c::{instance_scope, pause, resume, send};
use super::gate_398_rd1b::{bound, last_availability, resolved_handset};
use super::gate_398_rd2::{fact, instance_facts};
use super::instance_workers::phases;
use super::*;
use crate::codes::{DeviceHold, DeviceStateHostCode, HostCode};
use actingcommand_contract::outcome::{Code, Outcome};
use actingcommand_contract::{
    DeviceLinkState, InstanceStuckRecovery, RuntimeConfigManifest, RuntimeLifecyclePhase,
    SchedulingPauseScope,
};
use actingcommand_device::codes::DeviceStateCode;
use actingcommand_device::{DeviceResourceQuiescence, DeviceStateRead, handset_label};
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
const GATE_WAIT: Duration = Duration::from_secs(120);
/// `device_link.settle_ms` and the first wait of `device_link.restore_retry_ms`, their defaults.
const SETTLE_MS: u64 = 3_000;
const RETRY_MS: u64 = 5_000;
/// The source of an availability withdrawn until a self-check that no open has made yet.
const UNCHECKED: &str = "backend_selfcheck:unchecked";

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
    Phone::new().start(Arc::default(), |settings| {
        settings.with_config_manifest(manifest(device_state, device_link))
    })
}

/// What a start of the group's host takes, and a start after it takes again: its root, its clock, and
/// the phone with its two applications.
struct Phone {
    root: TempDir,
    clock: Arc<ManualRuntimeClock>,
    handset: Arc<FakeHandset>,
    ids: BTreeMap<&'static str, InstanceId>,
    states: BTreeMap<&'static str, Arc<FakeState>>,
}

impl Phone {
    fn new() -> Self {
        let members = [(A, APP_A), (B, APP_B)];
        Self {
            root: TempDir::new().expect("tempdir"),
            clock: Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0)),
            handset: Arc::default(),
            ids: members
                .iter()
                .map(|(alias, _)| (*alias, instance_id()))
                .collect(),
            states: members
                .iter()
                .map(|(alias, application)| {
                    let state = Arc::new(FakeState::default());
                    state.observed_open.store(true, Ordering::Release);
                    *state.application_id.lock().expect("fake application id") =
                        Some((*application).to_owned());
                    (*alias, state)
                })
                .collect(),
        }
    }

    /// The group's host, its watches opened into `watches` and its settings changed by `change`.
    fn start(
        self,
        watches: Arc<FakeLinkWatches>,
        change: impl FnOnce(RuntimeHostConfig) -> RuntimeHostConfig,
    ) -> Group {
        let Self {
            root,
            clock,
            handset,
            ids,
            states,
        } = self;
        let device = ids[A].min(ids[B]);
        let mut provider = FakeProvider::from_entries(
            [A, B].map(|alias| (alias.to_owned(), ids[alias], Arc::clone(&states[alias]))),
        )
        .with_device_endpoints()
        .with_link_watch(Arc::clone(&watches));
        for alias in [A, B] {
            provider = provider
                .with_resolved_for(
                    alias,
                    resolved_handset(alias, ids[alias], bound(alias, SERIAL)),
                )
                .with_handset(alias, Arc::clone(&handset));
        }
        let settings = config(&root)
            .with_policy_inputs(PolicyInputSnapshot::new(
                pending_policy_facts(),
                pending_policy_resources(),
            ))
            .with_runtime_clock(clock.clone())
            .with_device_keys(BTreeMap::from([(ids[A], device), (ids[B], device)]))
            .with_device_group_names(BTreeMap::from([
                (A.to_owned(), GROUP.to_owned()),
                (B.to_owned(), GROUP.to_owned()),
            ]));
        let host =
            RuntimeHost::start(change(settings), Arc::new(provider)).expect("the group's host");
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

    /// [`Self::start`] for the rows about the phone's link: the sections' defaults over the sampler's
    /// quiet interval, and no ladder, so what follows a failed preparation is its link's restore alone.
    fn linked(self, watches: Arc<FakeLinkWatches>) -> Group {
        let no_ladder = |alias: &str| {
            (
                alias.to_owned(),
                InstanceStuckRecovery {
                    enabled: false,
                    cooldown_secs: 600,
                },
            )
        };
        self.start(watches, |settings| {
            settings
                .with_config_manifest(manifest(&json!({}), &json!({})))
                .with_stuck_recovery(BTreeMap::from([no_ladder(A), no_ladder(B)]))
        })
    }
}

/// The group of the rows about the phone's link ([`Phone::linked`]).
fn linked() -> Group {
    Phone::new().linked(Arc::default())
}

impl Group {
    /// A clean stop, then a start of the same root a minute on by its clock, with a watch of its own.
    fn restart(self) -> Self {
        let Self {
            root,
            host,
            clock,
            handset,
            ids,
            states,
            ..
        } = self;
        assert!(host.fatal_error().expect("runtime health").is_none());
        host.close().expect("close the group's host");
        clock.advance(60_000);
        Phone {
            root,
            clock,
            handset,
            ids,
            states,
        }
        .linked(Arc::default())
    }

    /// The watch read an output of unknown shape: it is failed and both members are `unwatched`.
    #[track_caller]
    fn lose_the_watch(&self) {
        self.host
            .device_link_event_for_test(DeviceLinkWatchEvent::ProtocolInvalid)
            .expect("the host applies the watch's end");
        assert_both_held(self, "device_link:unwatched");
    }

    /// The Runtime clock `ms` on, and the link's timers due then (this tick or the lease sweep's).
    fn wait_ms(&self, ms: u64) {
        self.clock.advance(ms);
        self.host.device_link_tick_for_test().expect("tick");
    }

    /// How many events the ledger holds: a row reads those after a moment of its own.
    fn mark(&self) -> usize {
        self.events().len()
    }

    /// The labels of the `device_link_observed` records with `code` after `mark`, in label order.
    fn link_labels(&self, mark: usize, code: HostCode) -> Vec<String> {
        link_labels(&self.events()[mark..], code)
    }

    /// Waits until exactly the members of `labels` were restored after `mark`.
    fn wait_restored(&self, mark: usize, labels: &[String]) {
        wait_until(GATE_WAIT, || {
            self.link_labels(mark, HostCode::DeviceLinkRestored) == labels
        });
    }

    /// Whether each preparation of `alias` that ended after `mark` passed, in order.
    fn preparations(&self, mark: usize, alias: &str) -> Vec<bool> {
        phases(&self.events()[mark..])
            .into_iter()
            .filter(|(event, _)| event.links().instance_id() == Some(&self.ids[alias]))
            .filter_map(|(_, phase)| match phase {
                RuntimeLifecyclePhase::InstancePreparationFinished { outcome, .. } => {
                    Some(outcome.is_none())
                }
                _ => None,
            })
            .collect()
    }

    /// `alias`'s capture backend does not open from now on, or opens again.
    fn capture_opens(&self, alias: &str, opens: bool) {
        *self.states[alias]
            .capture_open_error
            .lock()
            .expect("capture open error") = (!opens).then(|| {
            DeviceError::fatal("fixture capture backend does not open")
                .with_resource_summary(DeviceResourceQuiescence::Confirmed, 1)
        });
    }

    /// Whether `alias`'s restore waits for the time of its next try.
    fn waits_for_a_try(&self, alias: &str) -> bool {
        self.host
            .device_link_retry_due_for_test(self.ids[alias])
            .expect("the link's machine")
            .is_some()
    }

    /// How often `alias`'s input and capture backends were asked to open.
    fn opens(&self, alias: &str) -> usize {
        let state = &self.states[alias];
        state.open_count.load(Ordering::Acquire) + state.capture_open_count.load(Ordering::Acquire)
    }

    /// An instance pause of `alias`, released before it answers.
    fn pause(&self, alias: &str) {
        let paused = pause(&self.host, instance_scope(alias), 4373);
        assert_eq!(paused.state(), RuntimeReceiptState::Completed, "{paused:?}");
    }

    /// `alias`'s pause resumed; the resume answers once its reconnect ended.
    fn resume(&self, alias: &str) {
        let resumed = resume(&self.host, instance_scope(alias), 4375);
        assert_eq!(
            resumed.state(),
            RuntimeReceiptState::Completed,
            "{resumed:?}"
        );
    }

    /// Waits until a tick found that `alias`'s pause keeps its restore's preparation back.
    fn wait_kept_by_its_pause(&self, alias: &str) {
        wait_until(GATE_WAIT, || {
            self.host
                .device_link_waits_out_a_pause_for_test(self.ids[alias])
                .expect("the link's machine")
        });
    }

    /// The records of `device_held_for_member_close` after `mark`: the instance each is of, and the
    /// member it names.
    fn told_held(&self, mark: usize) -> Vec<(Option<InstanceId>, Option<String>)> {
        self.events()[mark..]
            .iter()
            .filter_map(|event| {
                let outcome = event.payload().outcome()?;
                let held = outcome.code().as_str() == HostCode::DeviceHeldForMemberClose.as_str();
                held.then(|| {
                    (
                        event.links().instance_id().copied(),
                        outcome_str(outcome, "alias").map(str::to_owned),
                    )
                })
            })
            .collect()
    }

    /// Both members' link is `device`, and `device.connected` true.
    #[track_caller]
    fn assert_both_linked(&self) {
        for alias in [A, B] {
            let facts = instance_facts(&self.host, self.ids[alias]);
            assert_eq!(
                fact(&facts, "device.link"),
                Some(ContractFactValue::String("device".to_owned())),
                "{alias}"
            );
            assert_eq!(
                fact(&facts, "device.connected"),
                Some(ContractFactValue::Boolean(true)),
                "{alias}"
            );
        }
    }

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
    link_labels(events, HostCode::DeviceLinkWaiting)
}

/// The `device_label` of each `device_link_observed` record with `code`, in label order.
fn link_labels(events: &[PersistedEvent], code: HostCode) -> Vec<String> {
    let mut labels = phases(events)
        .into_iter()
        .filter_map(|(_, phase)| match phase {
            RuntimeLifecyclePhase::DeviceLinkObserved { outcome }
                if outcome.code().as_str() == code.as_str() =>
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

/// A available, and B withheld until its self-check.
#[track_caller]
fn assert_b_alone_unchecked(group: &Group) {
    let [a, b] = group.availability();
    assert!(a.0, "{A}: {}", a.1);
    assert_eq!(b, (false, UNCHECKED.to_owned()), "{B}");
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
    // The offline phone is still bound to both applications. Asking does not reopen it.
    let opens = [group.opens(A), group.opens(B)];
    let read = send(
        &group.host,
        RuntimeOperation::status_with_handset_bindings(),
        4375,
    );
    let Some(RuntimeResult::Status { status }) = read.result() else {
        panic!("status with handset bindings");
    };
    let rows = status.handset_bindings().expect("asked for bindings");
    assert_eq!(rows.len(), 2);
    for alias in [A, B] {
        let member = rows
            .iter()
            .find(|row| row.instance_alias == alias)
            .expect("a member");
        assert_eq!(member.instance_id, group.ids[alias]);
        assert_eq!(member.device_group.as_deref(), Some(GROUP));
        assert!(member.device_key.is_some());
    }
    assert_eq!(rows[0].device_key, rows[1].device_key);
    assert_eq!([group.opens(A), group.opens(B)], opens);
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

/// Since 0.12.198: the start prepared both members before the watch opened, so its first list, with the
/// phone at `device`, finds both available: their link is recorded, nothing waits, and nothing is
/// prepared again however long the link stays.
#[test]
fn ag1_h8_a_start_that_finds_the_phone_listed_has_both_members_available() {
    let group = linked();
    group.list(DeviceLinkState::Device);
    group.wait_ms(SETTLE_MS);
    group.wait_ms(RETRY_MS);
    assert_both_available(&group);
    group.assert_both_linked();
    for alias in [A, B] {
        assert_eq!(group.preparations(0, alias), [true], "{alias}: its start's");
    }
    assert!(waiting_labels(&group.events()).is_empty());
    group.close();
}

/// Since 0.12.198 (production, 2026-12-28): the last Runtime's watch had failed, so both members'
/// availability was withdrawn under `unwatched`, and B was paused. The next start prepares A and passes
/// B over; B keeps the passed self-check of the last Runtime, and its availability names the self-check
/// it still needs, not a link state of the last Runtime's. The first list has the phone at `device`: A
/// is not prepared again, and nothing of B's is opened however long its pause stands; the self-check of
/// the last Runtime is dropped, so it gives nothing back. B's resume prepares it, once, and it is back:
/// the link's restore has nothing left to do, and no wait was recorded.
#[test]
fn ag1_h9_a_member_the_start_passed_over_is_left_alone_and_comes_back_at_its_resume() {
    let group = linked();
    group.list(DeviceLinkState::Device);
    group.lose_the_watch();
    group.pause(B);
    let mark = group.mark();
    let group = group.restart();
    let stored = || {
        fact(
            &instance_facts(&group.host, group.ids[B]),
            "backend.selfcheck.capture.status",
        )
    };
    assert_eq!(
        stored(),
        Some(ContractFactValue::String("passed".to_owned())),
        "a clean restart keeps it"
    );
    assert_b_alone_unchecked(&group);
    assert_eq!(group.preparations(mark, A), [true], "its start's");

    let opens = group.opens(B);
    group.list(DeviceLinkState::Device);
    group.wait_ms(SETTLE_MS);
    group.wait_kept_by_its_pause(B);
    group.wait_ms(RETRY_MS);
    assert_b_alone_unchecked(&group);
    assert_eq!(stored(), None);
    assert!(group.preparations(mark, B).is_empty());
    assert_eq!(group.opens(B), opens, "nothing of B's was opened");

    group.resume(B);
    group.wait_restored(mark, &[handset_label(B)]);
    assert_both_available(&group);
    group.assert_both_linked();
    group.wait_ms(SETTLE_MS);
    group.wait_ms(RETRY_MS);
    assert_eq!(group.preparations(mark, A), [true], "its start's alone");
    assert_eq!(group.preparations(mark, B), [true], "its resume's alone");
    assert!(
        group
            .link_labels(mark, HostCode::DeviceLinkWaiting)
            .is_empty()
    );
    group.close();
}

/// Since 0.12.198: B's capture backend does not open, at a start after the last Runtime left both
/// members `unwatched` and at the restore that follows its first list. A is available from its start on;
/// B alone is unavailable, for its self-check and not for that state, and is one of the instances the
/// probes take up. Once it opens, the restore's next try brings B back.
#[test]
fn ag1_h10_a_member_whose_self_check_fails_is_the_only_one_unavailable_and_for_that() {
    let group = linked();
    group.list(DeviceLinkState::Device);
    group.lose_the_watch();
    group.capture_opens(B, false);
    let mark = group.mark();
    let group = group.restart();
    let assert_b_alone_held = |moment: &str| {
        let [a, (b_available, b_source)] = group.availability();
        assert!(a.0, "{moment}: {a:?}");
        assert!(!b_available, "{moment}");
        assert!(
            b_source.starts_with("backend_selfcheck:"),
            "{moment}: {b_source}"
        );
        for (alias, probed) in [(A, false), (B, true)] {
            assert_eq!(
                group
                    .host
                    .unavailable_for_test(alias)
                    .expect("the probes' state")
                    .is_some(),
                probed,
                "{moment}: {alias}"
            );
        }
    };
    assert_b_alone_held("the start's");

    group.list(DeviceLinkState::Device);
    group.wait_ms(SETTLE_MS);
    wait_until(GATE_WAIT, || group.waits_for_a_try(B));
    assert_eq!(group.preparations(mark, A), [true]);
    assert_eq!(group.preparations(mark, B), [false, false]);
    assert_b_alone_held("the restore's");
    assert!(
        group
            .link_labels(mark, HostCode::DeviceLinkRestored)
            .is_empty()
    );

    group.capture_opens(B, true);
    group.wait_ms(RETRY_MS);
    group.wait_restored(mark, &[handset_label(B)]);
    assert_both_available(&group);
    group.close();
}

/// Since 0.12.198: the phone gone and back. Both members wait under the state it left for; back at
/// `device` neither is under that state any more, and both are withheld until their own preparation,
/// one after the other on the phone's one queue, passes: both restored, each prepared once. The global
/// pause, which is no member's own, changes nothing of it.
#[test]
fn ag1_h11_a_phone_that_leaves_and_comes_back_brings_both_members_back() {
    for paused_globally in [false, true] {
        let group = linked();
        group.list(DeviceLinkState::Device);
        if paused_globally {
            let paused = pause(&group.host, SchedulingPauseScope::Global, 4376);
            assert_eq!(paused.state(), RuntimeReceiptState::Completed, "{paused:?}");
        }
        let mark = group.mark();
        group.list(DeviceLinkState::Absent);
        assert_both_held(&group, "device_link:absent");
        assert_eq!(
            group.link_labels(mark, HostCode::DeviceLinkWaiting),
            both_labels()
        );
        group.list(DeviceLinkState::Device);
        assert_both_held(&group, UNCHECKED);
        group.wait_ms(SETTLE_MS);
        group.wait_restored(mark, &both_labels());
        assert_both_available(&group);
        group.assert_both_linked();
        for alias in [A, B] {
            assert_eq!(group.preparations(mark, alias), [true], "{alias}");
        }
        assert_eq!(
            group.link_labels(mark, HostCode::DeviceLinkWaiting),
            both_labels(),
            "no other wait"
        );
        group.close();
    }
}

/// Since 0.12.198: the watch's first list comes after its time. Both members are `unwatched`; the list
/// takes both out of that state, withheld until their preparation, and both are restored with nobody
/// asked and no watch opened again.
#[test]
fn ag1_h12_a_late_first_list_brings_both_members_back() {
    const WITHIN_MS: u64 = 12_000;
    let watches = Arc::new(FakeLinkWatches::default());
    *watches.first_list_within.lock().expect("fake first list") =
        Some(Duration::from_millis(WITHIN_MS));
    let group = Phone::new().linked(Arc::clone(&watches));
    group.wait_ms(WITHIN_MS);
    // This tick or the lease sweep's told it; a member's wait is the last it records of it.
    wait_until(GATE_WAIT, || {
        waiting_labels(&group.events()) == both_labels()
    });
    assert_both_held(&group, "device_link:unwatched");
    let mark = group.mark();
    group.list(DeviceLinkState::Device);
    assert_both_held(&group, UNCHECKED);
    group.wait_ms(SETTLE_MS);
    group.wait_restored(mark, &both_labels());
    assert_both_available(&group);
    group.assert_both_linked();
    assert_eq!((watches.opened(), watches.stopped()), (1, 0));
    group.close();
}

/// Since 0.12.198: the watch failed, and a person checks A. A is available by that self-check; B, which
/// nobody checked, is no longer under `unwatched` and is withheld until its preparation. The watch
/// started again lists the phone: A stays available until its own restore, and both are restored.
#[test]
fn ag1_h13_a_persons_self_check_of_one_member_brings_both_back() {
    let group = linked();
    group.list(DeviceLinkState::Device);
    group.lose_the_watch();
    let mark = group.mark();
    let checked = send(
        &group.host,
        RuntimeOperation::SelfCheckInstance {
            instance_alias: A.to_owned(),
            accept_name: None,
        },
        4374,
    );
    assert_eq!(
        checked.state(),
        RuntimeReceiptState::Completed,
        "{checked:?}"
    );
    let assert_a_alone_available = || {
        let [a, b] = group.availability();
        assert!(a.0, "{a:?}");
        assert_eq!(b, (false, UNCHECKED.to_owned()));
    };
    assert_a_alone_available();
    group.wait_ms(1);
    // The record of the watch's restart is the last step of its opening.
    wait_until(GATE_WAIT, || {
        phases(&group.events()[mark..]).iter().any(|(_, phase)| {
            matches!(
                phase,
                RuntimeLifecyclePhase::DeviceLinkObserved { outcome }
                    if outcome.code().as_str() == HostCode::DeviceWatchRestarted.as_str()
            )
        })
    });
    group.list(DeviceLinkState::Device);
    assert_a_alone_available();
    group.wait_ms(SETTLE_MS);
    group.wait_restored(mark, &both_labels());
    assert_both_available(&group);
    group.assert_both_linked();
    group.close();
}

/// Since 0.12.198 (Workflow #437 G1; contracts/device-group.md, "A failure stays where it belongs"):
/// the phone comes back while it is held for an unconfirmed close of A's, and A's own preparation does
/// not pass yet. B's restore stays owed and asks for nothing, however many ticks look at it: one record
/// of B's names A, no claim of B's is refused and no try is spent. A's next try passes and lifts A's
/// fence, and B is then prepared and restored too, without another wait.
#[test]
fn ag1_h14_a_member_waits_for_the_other_ones_hold_of_the_phone_and_comes_back_after_it() {
    let group = linked();
    group.list(DeviceLinkState::Device);
    group.list(DeviceLinkState::Absent);
    let mark = group.mark();
    group.capture_opens(A, false);
    group
        .host
        .fence_instance_unconfirmed_for_test(A)
        .expect("fence A for an unconfirmed close");
    group.list(DeviceLinkState::Device);
    group.wait_ms(SETTLE_MS);
    let told = [(Some(group.ids[B]), Some(A.to_owned()))];
    wait_until(GATE_WAIT, || {
        group.waits_for_a_try(A) && !group.told_held(mark).is_empty()
    });
    group.wait_ms(1);
    group.wait_ms(1);
    assert_eq!(group.told_held(mark), told, "told once");
    assert_eq!(group.preparations(mark, A), [false]);
    assert!(group.preparations(mark, B).is_empty(), "held");

    group.capture_opens(A, true);
    group.wait_ms(RETRY_MS);
    group.wait_restored(mark, &both_labels());
    assert_both_available(&group);
    assert_eq!(group.preparations(mark, B), [true], "its first try");
    assert_eq!(
        group.told_held(mark),
        told,
        "no other, and no claim refused"
    );
    // The host keeps an unconfirmed close's owner at its own close (`gate_437_g1`), not this row's.
    assert!(group.host.fatal_error().expect("runtime health").is_none());
    let _closed = group.host.close();
}

/// Since 0.12.198 (contracts/scheduling-pause.md, "Restore at start"): B is paused, a person or an agent
/// at the phone, and A is not. The phone goes and comes back, or its watch's first list comes late: A
/// alone is prepared and restored, not kept waiting by B, and nothing of B's is opened, which stays
/// withheld until its self-check. B's resume prepares it once, and it is back too.
#[test]
fn ag1_h15_the_member_that_is_not_paused_comes_back_alone_and_the_paused_one_is_not_touched() {
    const WITHIN_MS: u64 = 12_000;
    for late in [false, true] {
        let watches = Arc::new(FakeLinkWatches::default());
        if late {
            *watches.first_list_within.lock().expect("fake first list") =
                Some(Duration::from_millis(WITHIN_MS));
        }
        let group = Phone::new().linked(watches);
        group.pause(B);
        if late {
            group.wait_ms(WITHIN_MS);
        } else {
            group.list(DeviceLinkState::Device);
            group.list(DeviceLinkState::Absent);
        }
        wait_until(GATE_WAIT, || {
            waiting_labels(&group.events()) == both_labels()
        });
        let mark = group.mark();
        let opens = group.opens(B);
        group.list(DeviceLinkState::Device);
        group.wait_ms(SETTLE_MS);
        group.wait_restored(mark, &[handset_label(A)]);
        group.wait_kept_by_its_pause(B);
        assert_b_alone_unchecked(&group);
        assert_eq!(group.preparations(mark, A), [true], "late {late}");
        assert!(group.preparations(mark, B).is_empty(), "late {late}");
        assert_eq!(group.opens(B), opens, "late {late}: nothing of B's");

        group.resume(B);
        group.wait_restored(mark, &both_labels());
        assert_both_available(&group);
        group.assert_both_linked();
        assert_eq!(group.preparations(mark, A), [true], "late {late}");
        assert_eq!(group.preparations(mark, B), [true], "late {late}");
        group.close();
    }
}

/// Since 0.12.198: B's pause ends with no reconnect, as one lifted before it was `released` does. The
/// preparation the pause kept back is the link's restore's then, whose settle wait is long over: B is
/// prepared at once, once, and restored.
#[test]
fn ag1_h16_a_pause_that_ends_with_no_reconnect_leaves_the_preparation_to_the_links_restore() {
    let group = linked();
    group.pause(B);
    group.list(DeviceLinkState::Device);
    group.list(DeviceLinkState::Absent);
    let mark = group.mark();
    group.list(DeviceLinkState::Device);
    group.wait_ms(SETTLE_MS);
    group.wait_restored(mark, &[handset_label(A)]);
    group.wait_kept_by_its_pause(B);
    assert_b_alone_unchecked(&group);
    group
        .host
        .lift_instance_pause_for_test(B)
        .expect("lift B's pause");
    group.wait_restored(mark, &both_labels());
    assert_both_available(&group);
    assert_eq!(group.preparations(mark, B), [true]);
    group.close();
}

/// Since 0.12.198: the last Runtime left both members under a thermal hold, and B paused. The phone is
/// cool at the next start: A is prepared and available; B, passed over, is withheld until its
/// self-check and no longer under a hold that does not stand, so the phone's list does not take it for
/// prepared. Its resume brings it back.
#[test]
fn ag1_h17_a_device_state_hold_of_the_last_runtime_gives_way_at_the_start() {
    let group = linked();
    group.handset.script(|state| state.thermal_status = 3);
    group.sample();
    assert_both_held(&group, "device_state:thermal");
    group.pause(B);
    group.handset.script(|state| state.thermal_status = 1);
    let mark = group.mark();
    let group = group.restart();
    assert_b_alone_unchecked(&group);
    group.list(DeviceLinkState::Device);
    group.wait_ms(SETTLE_MS);
    group.wait_kept_by_its_pause(B);
    assert_b_alone_unchecked(&group);
    assert!(group.preparations(mark, B).is_empty());
    group.resume(B);
    group.wait_restored(mark, &[handset_label(B)]);
    assert_both_available(&group);
    assert_eq!(group.preparations(mark, B), [true]);
    group.close();
}
