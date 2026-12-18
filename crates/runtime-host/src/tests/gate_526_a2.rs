// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #526 A2 (`contracts/runtime-config.md`, "The `idle` section"): `idle.action`
//! `return_home` on a handset alone on its device. The planner on a manual clock with the
//! scheduler's plan as a fixed input, and the host with one handset on the fake provider: an
//! Android handset bound to a neutral fake serial (its device state a fake that records every
//! command that reaches it; the sampler's interval and the facts' lifetime an hour, so it stays
//! quiet), or an iOS handset bound by a neutral key, each with a startup package and the neutral
//! standard-pack root of `gate_373_nav3a` (game `neutral`, server `test`). A handset "may rest" when
//! it is bound, no device-link or device-state hold holds it, its stored self-check passes, no
//! fence holds it and, an Android one, its latest screen reading is awake and fresh.
//!
//! - The planner: on a handset `return_home` alone acts, `close_app`, `auto` and `stop_emulator`
//!   take nothing; an emulator's instance rests as before (p1). A handset that may not rest at the
//!   check that would rest it gives the stretch up: nothing then, nor later in the stretch; work
//!   starts the next one; given up on the rest's key alike (p2).
//! - Through the host: an Android handset that may rest rests once by the declared return-home
//!   package, recorded as A1's rest, nothing sent to its device state (h1); under `close_app` or
//!   `auto` nothing (h2); a fresh dark reading under `wait` and under `wake`: no claim, no wake key,
//!   the stretch given up (h3, h4); an awake reading older than `device_state.fact_ttl_ms`: no rest
//!   (h5); a link at `unauthorized`, a thermal hold, a failed self-check: no rest each (h6); dark on
//!   the rest's key: the claim ends with nothing pressed or recorded, and no rest later in the
//!   stretch (h7); an iOS handset rests (h8); a stretch given up gets no rest later, the next one
//!   after work does (h9).
//! - The rest's own run (fix round 1): wakes nothing, dismisses nothing and holds nothing. Read
//!   awake, the screen dark since: under `wait` and under `wake` it ends `device_asleep` at its
//!   start gate, nothing sent, no hold, rested (h10); awake on a keyguard without a credential under
//!   `dismiss`: it ends `device_locked` likewise (h11); another application in front: its first
//!   press is refused, nothing pressed, its failure recorded, rested (h12).
//! - Fix round 2: the rest's run is a run the host starts itself, so a failure before its terminal
//!   writes no `task.failed`; it is recorded as every host run's failure, one `runtime.failed`
//!   under the handset with its code on top (h10, h11). h12's records are asserted as the list of
//!   the handset's error records, so a failure shows what was recorded.
//!
//! Every wait returns as soon as what it waits for has happened; `GATE_WAIT` only bounds a broken
//! run. Nothing names a device.

use super::gate_369_s6c::{GATE_WAIT, claims_after, head};
use super::gate_373_nav3a::{AWAY, MENU, RETURN_HOME, screens};
use super::gate_398_rd1b::{bound, resolved_handset};
use super::gate_479_f3a::bound_ios;
use super::gate_idle2_auto_host::{admitted, idle_outcomes, packs, rest_record};
use super::*;
use crate::idle_action::{HandsetRest, IdlePlan, IdlePlanner, IdleStep, IdleView};
use actingcommand_contract::{
    DeviceLinkState, InstanceStuckRecovery, RuntimeConfigManifest, RuntimeFactRecord,
    RuntimeFactScope,
};
use actingcommand_device::codes::DeviceStateCode;
use actingcommand_execution_kernel::{DeviceLinkWatchEvent, HandsetEndpoint};
use actingcommand_runtime_config::{
    AutoGaps, DefaultsFile, IdleAction, IdleConfig, annotate_settable, mechanism_rows,
    render_parameters,
};
use serde_json::{Value, json};

/// The Android handset's alias and its neutral fake serial, distinct from the other modules'.
const PHONE: &str = "a2.phone";
const SERIAL: &str = "TESTSERIAL0526";
/// The iOS handset's alias.
const IPHONE: &str = "a2.iphone";
/// The manual clock's first Unix reading; its monotonic reading starts at 0.
const NOW_UNIX_MS: u64 = 1_800_000_000_000;
const MINUTE_MS: u64 = 60_000;
/// A day, the longest gap the scheduler plans.
const DAY_MS: u64 = 24 * 60 * MINUTE_MS;
/// `device_state.sample_interval_ms` and `device_state.fact_ttl_ms` here: an hour.
const QUIET_MS: u64 = 3_600_000;
/// `idle.return_home_min_gap_ms`'s default.
const HOME_MS: u64 = 10 * MINUTE_MS;
/// `idle.min_gap_ms`'s default.
const CLOSE_MS: u64 = 30 * MINUTE_MS;
/// The two wake leads' defaults.
const WAKE_LEAD_MS: u64 = 5 * MINUTE_MS;

// ---- The planner.

/// The idle keys in effect with `action` and the defaults otherwise.
const fn idle_keys(action: IdleAction) -> IdleConfig {
    IdleConfig {
        action,
        min_gap_ms: CLOSE_MS,
        close_app_wake_lead_ms: WAKE_LEAD_MS,
        stop_emulator_wake_lead_ms: WAKE_LEAD_MS,
    }
}

/// `return_home` with the default threshold.
const fn return_home() -> IdleConfig {
    idle_keys(IdleAction::ReturnHome(HOME_MS))
}

/// A handset in no one's use that shows `shows`; every action could bring it back, so what keeps
/// an action off it is its being a handset alone.
fn handset(shows: HandsetRest) -> IdleView {
    IdleView {
        app_wakeable: true,
        emulator_wakeable: true,
        handset: Some(shows),
        ..IdleView::default()
    }
}

/// A plan evaluated at `at` with no due task and the instance's next wake `next_wake`.
const fn plan(at: u64, next_wake: Option<u64>) -> Option<IdlePlan> {
    Some(IdlePlan {
        evaluated_at_unix_ms: at,
        due_now: false,
        next_wake_unix_ms: next_wake,
        reading_due_unix_ms: None,
    })
}

/// The rest for a next due task at `next_due`, bounded by the threshold.
const fn rest(next_due: Option<u64>) -> IdleStep {
    IdleStep::Rest {
        next_due_unix_ms: next_due,
        within_ms: HOME_MS,
    }
}

// p1: a handset that may rest rests under `return_home`, as an emulator's instance does; under
// `close_app` (the default), `auto` and `stop_emulator` the same handset takes nothing at any check,
// rests nothing and is kept nowhere. An emulator's instance under `return_home` rests as before.
#[test]
fn a2_p1_on_a_handset_return_home_alone_acts() {
    let far = Some(NOW_UNIX_MS + DAY_MS);
    assert_eq!(
        IdlePlanner::default().check(
            PHONE,
            &return_home(),
            handset(HandsetRest::Ready),
            plan(NOW_UNIX_MS, far),
            NOW_UNIX_MS,
        ),
        Some(rest(far))
    );
    let auto = IdleAction::Auto(AutoGaps {
        return_home_min_gap_ms: HOME_MS,
        stop_emulator_min_gap_ms: 4 * 60 * MINUTE_MS,
    });
    for action in [IdleAction::CloseApp, auto, IdleAction::StopEmulator] {
        let mut planner = IdlePlanner::default();
        for (now, next_wake) in [
            (NOW_UNIX_MS, far),
            (NOW_UNIX_MS + MINUTE_MS, Some(NOW_UNIX_MS + 20 * MINUTE_MS)),
            (NOW_UNIX_MS + 2 * MINUTE_MS, None),
        ] {
            assert_eq!(
                planner.check(
                    PHONE,
                    &idle_keys(action),
                    handset(HandsetRest::Ready),
                    plan(now, next_wake),
                    now,
                ),
                None,
                "{action:?} at {now}"
            );
        }
        assert!(!planner.rested(PHONE), "{action:?}");
        assert!(planner.closed().is_empty(), "{action:?}");
        assert!(planner.owing_wakes().is_empty(), "{action:?}");
    }
    let emulator = IdleView {
        emulator_on: true,
        app_wakeable: true,
        emulator_wakeable: true,
        ..IdleView::default()
    };
    assert_eq!(
        IdlePlanner::default().check(
            PHONE,
            &return_home(),
            emulator,
            plan(NOW_UNIX_MS, far),
            NOW_UNIX_MS,
        ),
        Some(rest(far))
    );
}

// p2: before any plan, and below the threshold, nothing is decided, so nothing is given up. At the
// check that would rest it, a handset that may not rest takes nothing and its stretch is given up;
// a later check of the same stretch on which it may rest takes nothing either. Work holding it ends
// the stretch, and a plan made after the work rests it. Given up on the rest's key, the stretch
// takes nothing more; no wake is owed and nothing is kept.
#[test]
fn a2_p2_a_handset_that_may_not_rest_as_it_is_decided_gives_the_stretch_up() {
    let far = Some(NOW_UNIX_MS + DAY_MS);
    let mut planner = IdlePlanner::default();
    let unready = handset(HandsetRest::Unready);
    assert_eq!(
        planner.check(PHONE, &return_home(), unready, None, NOW_UNIX_MS),
        None
    );
    assert_eq!(
        planner.check(
            PHONE,
            &return_home(),
            unready,
            plan(NOW_UNIX_MS, Some(NOW_UNIX_MS + HOME_MS - 1)),
            NOW_UNIX_MS,
        ),
        None
    );
    assert!(!planner.rested(PHONE), "nothing decided, nothing given up");

    assert_eq!(
        planner.check(
            PHONE,
            &return_home(),
            unready,
            plan(NOW_UNIX_MS, far),
            NOW_UNIX_MS
        ),
        None
    );
    assert!(planner.rested(PHONE), "the stretch is given up");
    let later = NOW_UNIX_MS + MINUTE_MS;
    assert_eq!(
        planner.check(
            PHONE,
            &return_home(),
            handset(HandsetRest::Ready),
            plan(later, far),
            later,
        ),
        None,
        "no rest later in the stretch"
    );

    let worked = later + MINUTE_MS;
    let busy = IdleView {
        leased: true,
        ..handset(HandsetRest::Ready)
    };
    assert_eq!(
        planner.check(PHONE, &return_home(), busy, plan(worked, far), worked),
        None
    );
    assert!(!planner.rested(PHONE), "work ended the stretch");
    let settled = worked + MINUTE_MS;
    assert_eq!(
        planner.check(
            PHONE,
            &return_home(),
            handset(HandsetRest::Ready),
            plan(settled, far),
            settled,
        ),
        Some(rest(far)),
        "the next stretch rests"
    );

    planner.rest_forgone(PHONE);
    assert!(planner.rested(PHONE), "given up on the key");
    let after = settled + MINUTE_MS;
    assert_eq!(
        planner.check(
            PHONE,
            &return_home(),
            handset(HandsetRest::Ready),
            plan(after, far),
            after,
        ),
        None
    );
    assert_eq!(planner.planned_wake(PHONE), None, "no wake owed");
    assert!(planner.closed().is_empty(), "nothing kept");
}

// ---- The host.

fn instance_text(instance: InstanceId) -> String {
    match serde_json::to_value(instance).expect("instance id encodes") {
        Value::String(text) => text,
        other => panic!("an instance id is a string: {other}"),
    }
}

/// The configuration actingd assembles over the defaults file: the `device_state` section
/// `section` over the quiet hour, and the instance `id`'s entry with the idle action `action`.
fn manifest(id: InstanceId, action: &str, section: &Value) -> RuntimeConfigManifest {
    let id = instance_text(id);
    let mut device_state = json!({
        "sample_interval_ms": QUIET_MS,
        "fact_ttl_ms": QUIET_MS
    });
    for (key, value) in section.as_object().expect("a section object") {
        device_state[key] = value.clone();
    }
    let file = json!({
        "device_state": device_state,
        "instances": [{"instance_id": id, "idle": {"action": action}}]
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

/// A started host whose one instance is the handset `alias`, bound as `endpoint`.
struct Phone {
    _root: TempDir,
    alias: &'static str,
    clock: Arc<ManualRuntimeClock>,
    host: RuntimeHost,
    state: Arc<FakeState>,
    handset: Arc<FakeHandset>,
    id: InstanceId,
}

/// The start of [`Phone`]: the handset `alias` bound as `endpoint`, under the idle action
/// `action` and the `device_state` section `section`, its frames `away` then, after an input,
/// `menu`; its stuck recovery off; a device-link watch into `link_watch` when given.
fn start_phone(
    alias: &'static str,
    endpoint: HandsetEndpoint,
    action: &str,
    section: &Value,
    link_watch: Option<&Arc<FakeLinkWatches>>,
) -> Phone {
    let root = TempDir::new().expect("tempdir");
    let clock = Arc::new(ManualRuntimeClock::new(NOW_UNIX_MS, 0));
    let id = instance_id();
    let state = Arc::new(FakeState::default());
    state.observed_open.store(true, Ordering::Release);
    state.physical_task_geometry.store(true, Ordering::Release);
    state
        .transition_capture_after_input
        .store(true, Ordering::Release);
    screens(&state, vec![AWAY, MENU]);
    let handset = Arc::new(FakeHandset::default());
    let package_path = root.path().join("a2-startup-package.zip");
    fs::write(&package_path, neutral_contained_task_package(true)).expect("write startup package");
    let startup = ContainedTaskRequest::new(package_path.to_string_lossy().into_owned())
        .and_then(|request| request.with_response_deadline_ms(60_000))
        .expect("startup package request");
    let provider = FakeProvider::from_entries([(alias.to_owned(), id, Arc::clone(&state))])
        .with_device_endpoints()
        .with_resolved_for(alias, resolved_handset(alias, id, endpoint))
        .with_handset(alias, Arc::clone(&handset));
    let provider = match link_watch {
        Some(watches) => provider.with_link_watch(Arc::clone(watches)),
        None => provider,
    };
    let host = RuntimeHost::start(
        config(&root)
            .with_runtime_clock(clock.clone())
            .with_stuck_recovery(BTreeMap::from([(
                alias.to_owned(),
                InstanceStuckRecovery {
                    enabled: false,
                    cooldown_secs: 600,
                },
            )]))
            .with_startup_packages(BTreeMap::from([(alias.to_owned(), startup)]))
            .with_standard_packs_root(Some(packs(root.path(), true)))
            .with_config_manifest(manifest(id, action, section)),
        Arc::new(provider),
    )
    .expect("the start");
    Phone {
        _root: root,
        alias,
        clock,
        host,
        state,
        handset,
        id,
    }
}

/// The Android handset under `action` and `section`, with no link watch.
fn android(action: &str, section: &Value) -> Phone {
    start_phone(PHONE, bound(PHONE, SERIAL), action, section, None)
}

impl Phone {
    /// One sample of the device state now, as the sampler takes it.
    fn sample(&self) {
        self.host.device_state_sample_for_test().expect("a sample");
    }

    /// One idle check at `at`, the handset's next task `gap` away (none: none planned), its policy
    /// identity the neutral game and server.
    fn check(&self, at: u64, gap: Option<u64>) {
        self.host
            .check_idle_instances_with_identities_for_test(
                &BTreeMap::from([(
                    self.alias.to_owned(),
                    IdlePlan {
                        evaluated_at_unix_ms: at,
                        due_now: false,
                        next_wake_unix_ms: gap.map(|gap| at + gap),
                        reading_due_unix_ms: None,
                    },
                )]),
                &BTreeMap::from([(
                    self.alias.to_owned(),
                    ("neutral".to_owned(), "test".to_owned()),
                )]),
            )
            .expect("the idle check");
    }

    /// Whether the handset rested in its current idle stretch, or gave it up.
    fn rested(&self) -> bool {
        self.host
            .idle_rested_for_test(self.alias)
            .expect("the idle planner")
    }

    /// The inputs the handset received.
    fn inputs(&self) -> usize {
        self.state.input_count.load(Ordering::Acquire)
    }

    /// How many times the handset's application was stopped.
    fn application_stops(&self) -> usize {
        self.state
            .application_actions
            .lock()
            .expect("application actions")
            .iter()
            .filter(|action| **action == ApplicationLifecycleAction::Stop)
            .count()
    }

    /// Nothing was taken on the handset after `before`: no claim, no idle record, no command that
    /// changes its device (a wake key, a keyguard dismissed), its application not stopped.
    fn assert_nothing_taken(&self, before: u64) {
        assert!(
            claims_after(&self.host, self.id, before).is_empty(),
            "no claim"
        );
        assert!(
            idle_outcomes(&self.host, self.id, before).is_empty(),
            "nothing recorded"
        );
        assert!(self.handset.actions().is_empty(), "nothing sent");
        assert_eq!(self.application_stops(), 0, "nothing stopped");
    }

    /// One check at `at` with a day to the next task takes nothing and gives the stretch up.
    fn assert_given_up_at(&self, at: u64) {
        let before = head(&self.host);
        self.check(at, Some(DAY_MS));
        self.assert_nothing_taken(before);
        assert!(self.rested(), "the stretch is given up");
    }

    /// Whether a device-state hold holds the handset.
    fn held(&self) -> bool {
        self.host
            .device_state_hold_for_test(self.id)
            .expect("the device-state machine")
            .is_some()
    }

    /// The top codes of the handset's `runtime.failed` records after `after`, in ledger order.
    /// The rest's run is a run the host starts itself (`HostPackageRun::IdleReturnHome`): a
    /// failure that carries no task failure evidence (a start gate's refusal) writes no terminal,
    /// so no `task.failed` (`policy_run_boundary_terminal` admits no host run), and the failure is
    /// recorded as every host run's (`record_startup_package_failure`): one `runtime.failed` under
    /// the handset's instance, the failure's own code on top.
    fn failed_runs(&self, after: u64) -> Vec<String> {
        self.host
            .query_persisted_events_for_test(EventQuery {
                event_type: Some(EventType::RuntimeFailed),
                ..EventQuery::default()
            })
            .expect("runtime.failed records")
            .iter()
            .filter(|event| {
                event.sequence() > after && event.links().instance_id() == Some(&self.id)
            })
            .map(|event| {
                event
                    .payload()
                    .outcome()
                    .map(|outcome| outcome.code().as_str().to_owned())
                    .unwrap_or_default()
            })
            .collect()
    }

    /// Every record under the handset after `after` whose severity is an error, as its event type
    /// and its outcome's top code, in ledger order: what a failure of a check shows it recorded.
    fn error_records(&self, after: u64) -> Vec<(EventType, Option<String>)> {
        self.host
            .query_persisted_events_for_test(EventQuery::default())
            .expect("the ledger")
            .iter()
            .filter(|event| {
                event.sequence() > after
                    && event.links().instance_id() == Some(&self.id)
                    && event.severity() == EventSeverity::Error
            })
            .map(|event| {
                (
                    event.event_type(),
                    event
                        .payload()
                        .outcome()
                        .map(|outcome| outcome.code().as_str().to_owned()),
                )
            })
            .collect()
    }

    /// A check after `before` took the rest, and the rest's own run ended: one claim.
    fn assert_rest_ended(&self, before: u64) {
        assert_eq!(
            self.host.await_idle_action_ends_for_test(1, GATE_WAIT),
            Some(1),
            "the rest ended"
        );
        assert_eq!(
            claims_after(&self.host, self.id, before).len(),
            1,
            "the rest's claim"
        );
    }

    /// A check after `before` took the rest, whose own run then failed at its start gate with the
    /// code `ended`: one claim, the run's failure recorded once as a host run's (`runtime.failed`,
    /// [`Self::failed_runs`]), and nothing else taken ([`Self::assert_rest_took_nothing`]).
    fn assert_rest_failed(&self, before: u64, inputs: usize, ended: &str) {
        self.assert_rest_ended(before);
        assert_eq!(
            self.failed_runs(before),
            [ended],
            "the rest's run; the handset's error records: {:?}",
            self.error_records(before)
        );
        self.assert_rest_took_nothing(before, inputs);
    }

    /// After the rest's run after `before` ended: no input past `inputs`, nothing sent to the
    /// device state (no wake key, no keyguard dismissed), no hold, no `instance_idle_action`, and
    /// the stretch rested.
    fn assert_rest_took_nothing(&self, before: u64, inputs: usize) {
        assert_eq!(self.inputs(), inputs, "nothing pressed");
        assert!(
            self.handset.actions().is_empty(),
            "nothing sent: {:?}",
            self.handset.commands()
        );
        assert!(!self.held(), "no hold");
        assert!(
            idle_outcomes(&self.host, self.id, before).is_empty(),
            "no rest recorded as carried out"
        );
        assert!(self.rested(), "the stretch is rested");
    }

    fn close(self) {
        assert!(
            self.host.fatal_error().expect("runtime health").is_none(),
            "the Runtime goes on"
        );
        self.host.close().expect("close the host");
    }
}

// h1: an Android handset whose screen a sample read awake, under `return_home`, a day to its next
// task: one claim, the return-home package its game declares runs on it, one `instance_idle_action`
// (`run_idle_action`, `return_home`), nothing but reads reaches its device state (no wake key) and
// it is rested; a later check of the stretch takes no claim.
#[test]
fn a2_h1_an_android_handset_that_may_rest_rests_once() {
    let phone = android("return_home", &json!({}));
    phone.sample();
    let before = head(&phone.host);
    phone.check(NOW_UNIX_MS, Some(DAY_MS));
    assert_eq!(
        phone.host.await_idle_action_ends_for_test(1, GATE_WAIT),
        Some(1),
        "the rest ended"
    );
    assert_eq!(claims_after(&phone.host, phone.id, before).len(), 1);
    assert_eq!(
        idle_outcomes(&phone.host, phone.id, before),
        [rest_record()]
    );
    assert!(
        admitted(&phone.host, before, RETURN_HOME),
        "the rest ran the return-home package the game declares"
    );
    assert!(phone.inputs() > 0, "the package pressed");
    assert!(phone.handset.actions().is_empty(), "no wake key");
    assert!(phone.rested());

    let after_rest = head(&phone.host);
    let later = NOW_UNIX_MS + MINUTE_MS;
    phone.clock.set_unix_ms(later);
    phone.check(later, Some(DAY_MS));
    assert!(
        claims_after(&phone.host, phone.id, after_rest).is_empty(),
        "one rest per stretch"
    );
    phone.close();
}

// h2: the same handset under `close_app` (the default) and under `auto`, with its startup package
// and a day, then no task, ahead: no claim, no record, nothing sent and nothing stopped.
#[test]
fn a2_h2_close_app_and_auto_leave_a_handset_as_it_was() {
    for action in ["close_app", "auto"] {
        let phone = android(action, &json!({}));
        phone.sample();
        let before = head(&phone.host);
        for (minutes, gap) in [(0, Some(DAY_MS)), (1, None)] {
            let at = NOW_UNIX_MS + minutes * MINUTE_MS;
            phone.clock.set_unix_ms(at);
            phone.check(at, gap);
        }
        phone.assert_nothing_taken(before);
        assert!(!phone.rested(), "{action}");
        phone.close();
    }
}

/// A sample read the screen dark (fresh): the check takes nothing, sends no wake key, and gives the
/// stretch up, under the `device_state` section `section`.
fn dark_screen_is_not_rested(section: &Value) {
    let phone = android("return_home", section);
    phone.handset.script(|state| state.screen = "Asleep");
    phone.sample();
    phone.assert_given_up_at(NOW_UNIX_MS);
    phone.close();
}

// h3: a fresh dark reading under `device_state.screen_asleep` `wait` (the default).
#[test]
fn a2_h3_a_dark_screen_under_wait_is_not_rested_and_gets_no_wake_key() {
    dark_screen_is_not_rested(&json!({}));
}

// h4: a fresh dark reading under `device_state.screen_asleep` `wake`.
#[test]
fn a2_h4_a_dark_screen_under_wake_is_not_rested_and_gets_no_wake_key() {
    dark_screen_is_not_rested(&json!({"screen_asleep": "wake"}));
}

// h5: an awake reading that has aged past `device_state.fact_ttl_ms` on the sampler's own clock (the
// screen no longer readable, so no later sample replaces it): no rest.
#[test]
fn a2_h5_an_awake_reading_older_than_the_fact_ttl_is_not_rested_on() {
    let phone = android("return_home", &json!({}));
    phone.sample();
    phone.handset.script(|state| state.screen = "Unreadable");
    phone.clock.advance(QUIET_MS + MINUTE_MS);
    phone.assert_given_up_at(NOW_UNIX_MS + QUIET_MS + MINUTE_MS);
    phone.close();
}

// h6: with its screen read awake, a handset whose link the watch lists `unauthorized`, one a
// thermal hold holds, and one whose stored self-check of its input failed: no rest, each.
#[test]
fn a2_h6_a_wrong_link_a_device_state_hold_or_a_failed_self_check_is_not_rested() {
    let watches = Arc::new(FakeLinkWatches::default());
    let linked = start_phone(
        PHONE,
        bound(PHONE, SERIAL),
        "return_home",
        &json!({}),
        Some(&watches),
    );
    linked.sample();
    linked
        .host
        .device_link_event_for_test(DeviceLinkWatchEvent::Links(BTreeMap::from([(
            PHONE.to_owned(),
            DeviceLinkState::Unauthorized,
        )])))
        .expect("the host applies the list");
    linked.assert_given_up_at(NOW_UNIX_MS);
    linked.close();

    let hot = android("return_home", &json!({}));
    hot.handset.script(|state| state.thermal_status = 3);
    hot.sample();
    hot.assert_given_up_at(NOW_UNIX_MS);
    hot.close();

    let unchecked = android("return_home", &json!({}));
    unchecked.sample();
    let at = NOW_UNIX_MS + MINUTE_MS;
    unchecked.clock.set_unix_ms(at);
    unchecked
        .host
        .record_runtime_fact_for_test(RuntimeFactRecord {
            scope: RuntimeFactScope::Instance {
                instance_id: unchecked.id,
            },
            key: "backend.selfcheck.input.status".to_owned(),
            value: actingcommand_contract::FactValue::String("failed".to_owned()),
            observed_at_unix_ms: at,
            source: OriginModule::DeviceProxy,
            ttl_ms: None,
        })
        .expect("a failed self-check of the input");
    unchecked.assert_given_up_at(at);
    unchecked.close();
}

// h7: the check finds the handset able to rest and takes the claim; on the rest's key its screen is
// read dark: the claim ends with no package run, no input, no wake key and no record, and the
// stretch is given up: read awake again, a later check of it takes no claim.
#[test]
fn a2_h7_dark_on_the_rests_key_gives_the_stretch_up_and_presses_nothing() {
    let phone = android("return_home", &json!({}));
    phone.sample();
    let dark = phone
        .host
        .device_state_screen_seen_for_test(phone.id, false)
        .expect("the device-state machine");
    phone
        .host
        .run_on_idle_rest_key_for_test(dark)
        .expect("the hook on the rest's key");
    let inputs = phone.inputs();
    let before = head(&phone.host);
    phone.check(NOW_UNIX_MS, Some(DAY_MS));
    assert_eq!(
        phone.host.await_idle_action_ends_for_test(1, GATE_WAIT),
        Some(1),
        "the rest's claim ended"
    );
    assert_eq!(claims_after(&phone.host, phone.id, before).len(), 1);
    assert!(idle_outcomes(&phone.host, phone.id, before).is_empty());
    assert!(
        !admitted(&phone.host, before, RETURN_HOME),
        "no package ran"
    );
    assert_eq!(phone.inputs(), inputs, "nothing pressed");
    assert!(phone.handset.actions().is_empty(), "no wake key");
    assert!(phone.rested(), "the stretch is given up");

    phone.sample();
    let after = head(&phone.host);
    let later = NOW_UNIX_MS + MINUTE_MS;
    phone.clock.set_unix_ms(later);
    phone.check(later, Some(DAY_MS));
    assert!(
        claims_after(&phone.host, phone.id, after).is_empty(),
        "no rest later in the stretch"
    );
    phone.close();
}

// h8: an iOS handset, bound by its key, prepared and self-checked, under `return_home`, a day to its
// next task: it has neither a link nor a screen reading, and rests: one claim, the return-home
// package admitted on it, rested.
#[test]
fn a2_h8_an_ios_handset_that_may_rest_rests() {
    let phone = start_phone(IPHONE, bound_ios(), "return_home", &json!({}), None);
    let before = head(&phone.host);
    phone.check(NOW_UNIX_MS, Some(DAY_MS));
    assert_eq!(
        phone.host.await_idle_action_ends_for_test(1, GATE_WAIT),
        Some(1),
        "the rest ended"
    );
    assert_eq!(claims_after(&phone.host, phone.id, before).len(), 1);
    assert!(
        admitted(&phone.host, before, RETURN_HOME),
        "the rest ran the return-home package the game declares"
    );
    assert!(phone.rested());
    phone.close();
}

// h9: a dark reading gives the stretch up; read awake a minute later, the same stretch takes no
// claim. Work holds the handset (its admission guard, as a keyless observe does), which ends the
// stretch; a plan made after it rests the handset once.
#[test]
fn a2_h9_a_stretch_given_up_is_not_rested_later_and_the_next_one_is() {
    let phone = android("return_home", &json!({}));
    phone.handset.script(|state| state.screen = "Asleep");
    phone.sample();
    let before = head(&phone.host);
    phone.check(NOW_UNIX_MS, Some(DAY_MS));
    assert!(phone.rested(), "given up");

    phone.handset.script(|state| state.screen = "Awake");
    phone.sample();
    let later = NOW_UNIX_MS + MINUTE_MS;
    phone.clock.set_unix_ms(later);
    phone.check(later, Some(DAY_MS));
    assert!(
        claims_after(&phone.host, phone.id, before).is_empty(),
        "no rest later in the stretch given up"
    );

    let admission = phone
        .host
        .instance_admission_for_test(PHONE)
        .expect("the handset's admission guard");
    let worked = later + MINUTE_MS;
    phone.clock.set_unix_ms(worked);
    {
        let _work = admission.lock().expect("hold the admission guard");
        phone.check(worked, Some(DAY_MS));
    }
    assert!(!phone.rested(), "work ended the stretch");
    let settled = worked + MINUTE_MS;
    phone.clock.set_unix_ms(settled);
    phone.check(settled, Some(DAY_MS));
    assert_eq!(
        phone.host.await_idle_action_ends_for_test(1, GATE_WAIT),
        Some(1),
        "the next stretch's rest ended"
    );
    assert_eq!(claims_after(&phone.host, phone.id, before).len(), 1);
    assert_eq!(
        idle_outcomes(&phone.host, phone.id, before),
        [rest_record()]
    );
    phone.close();
}

/// h10's handset under the `device_state` section `section`: a sample read its screen awake, then
/// the screen went dark with no sample since; the check rests it on the reading it has.
fn dark_since_its_reading_ends_the_rest(section: &Value) {
    let phone = android("return_home", section);
    phone.sample();
    phone.handset.script(|state| state.screen = "Asleep");
    let inputs = phone.inputs();
    let before = head(&phone.host);
    phone.check(NOW_UNIX_MS, Some(DAY_MS));
    phone.assert_rest_failed(before, inputs, DeviceStateCode::DeviceAsleep.as_str());
    phone.close();
}

// h10: the screen went dark after the reading the rest was decided on, under
// `device_state.screen_asleep` `wait` (the default) and under `wake`: the rest's run meets the dark
// screen at its start gate and ends `device_asleep` before any press; no wake key reaches the
// handset, no `asleep` hold enters, and the stretch is rested.
#[test]
fn a2_h10_a_screen_dark_since_its_reading_ends_the_rest_with_nothing_sent_or_held() {
    for section in [json!({}), json!({"screen_asleep": "wake"})] {
        dark_since_its_reading_ends_the_rest(&section);
    }
}

// h11: the screen awake on a keyguard without a credential, under `device_state.keyguard_insecure`
// `dismiss`: the rest's run ends `device_locked` at its start gate before any press; no keyguard is
// dismissed, no `locked` hold enters, and the stretch is rested.
#[test]
fn a2_h11_a_keyguard_on_an_awake_screen_ends_the_rest_with_nothing_dismissed_or_held() {
    let phone = android("return_home", &json!({"keyguard_insecure": "dismiss"}));
    phone.handset.script(|state| state.keyguard_showing = true);
    phone.sample();
    let inputs = phone.inputs();
    let before = head(&phone.host);
    phone.check(NOW_UNIX_MS, Some(DAY_MS));
    phone.assert_rest_failed(before, inputs, DeviceStateCode::DeviceLocked.as_str());
    phone.close();
}

// h12: another application in front of the handset's own: the rest's run reaches its first press,
// which the foreground gate refuses (`application_not_foreground`); nothing is pressed or sent to
// the device state, no hold enters, the run's failure is recorded and the stretch is rested. The
// refusal is the gate's own record: one `command.rejected` (outcome `runtime_diagnostic`) and one
// `runtime.failed` of the refusal, both errors under the handset; the host run's failure record
// adds none, the refusal's being recorded already, and no `task.failed` is written. Fix round 2:
// asserted as the list of the handset's error records, so a failure shows what was recorded.
#[test]
fn a2_h12_another_application_in_front_refuses_the_rests_first_press() {
    let phone = android("return_home", &json!({}));
    *phone
        .state
        .foreground_script
        .lock()
        .expect("foreground script") = Some(Arc::new(|_: usize, _: usize| {
        Some("neutral.other_application".to_owned())
    }));
    phone.sample();
    let inputs = phone.inputs();
    let before = head(&phone.host);
    phone.check(NOW_UNIX_MS, Some(DAY_MS));
    phone.assert_rest_ended(before);
    assert_eq!(
        phone.error_records(before),
        [
            (
                EventType::CommandRejected,
                Some(
                    actingcommand_contract::DiagnosticCode::RuntimeDiagnostic
                        .as_str()
                        .to_owned()
                ),
            ),
            (
                EventType::RuntimeFailed,
                Some("application_not_foreground".to_owned()),
            ),
        ],
        "the gate's refusal of the rest's first press"
    );
    phone.assert_rest_took_nothing(before, inputs);
    phone.close();
}
