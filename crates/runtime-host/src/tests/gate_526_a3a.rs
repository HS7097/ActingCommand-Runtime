// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #526 A3a (`actingd-config` revision 58; `contracts/device-group.md`, "Device-level
//! actions", row 3; `contracts/runtime-config.md`, "The `idle` section"): the idle check of a device
//! group of several. The planner on a manual clock with the scheduler's plans as fixed inputs, and
//! the host with two members A and B of one group, each an Android handset bound to one device (one
//! neutral fake serial, one fake handset answering the device state of both, as AG-1's), each with
//! its own application, startup package and idle action and its stuck recovery off in its entry
//! (no ladder takes a fence of it), on the neutral standard-pack root of
//! `gate_373_nav3a` (game `neutral`, server `test`). The member in front is noted as a switch notes
//! it; a fresh start knows none. The sampler's interval and the facts' lifetime are an hour, so it
//! stays quiet; a test samples the device itself.
//!
//! - The planner: the device's plan reads every member's as one (the earliest next wake, a task or
//!   a reading due on any, uncounted on any, none while any member has none) (p1); a withheld
//!   member takes no step and keeps its stretch, ready or not, the member in front rests on the
//!   device's plan, and work on the device ends the stretch (p2).
//! - Through the host: both under `return_home`, A in front: A alone rests, once, its rest's next
//!   due time the device's earliest (h1); B's task closer than the threshold, or due, keeps the
//!   device from resting, and a far one lets A rest (h2); with none known in front nothing rests,
//!   nothing is sent or recorded, and once A is noted in front it rests (h3); A in front under
//!   `none` rests nothing and B does not rest in its place (h4); while A's rest holds the device,
//!   B's admission waits `device_group_waiting` `held` behind A's emulator-control claim, and after
//!   it nothing keeps B from its device (h5); B paused with a day to its next task, A rests; A
//!   paused, nothing (h6); B held by a player, nothing, and once the hold ends A rests; B fenced, A
//!   takes nothing and the device's rest is not its own, and once B's fence is off it is (h7).
//! - Fix round 1: the plan of another member a scheduling pause holds is left out of the device's
//!   (`HostShared::plan_aliases`, which the check and the rest's key both read): B paused with a
//!   task due, A rests on its own next due time; B paused with no plan yet, A rests; B not paused,
//!   the same plans, nothing (h8). On the rest's key the scheduler's latest plans (a schedule
//!   explanation the test records in place of the policy's own) counting a task of B due give A's
//!   rest up there, nothing run or recorded (h9).
//! - Fix round 2: h7's fence half reads the device's rest judgment itself
//!   (`HostShared::member_rest`), not a rest after the fence. While a fence holds, its hand-off
//!   holds the device too (a recovery ladder's claim in the device's queue, or a person's wait whose
//!   rechecks queue self-checks there), and a fence is lifted only by a preparation on such a claim,
//!   which then releases the device; a test that takes the fence off by itself leaves that claim.
//!
//! Every wait returns as soon as what it waits for has happened; `GATE_WAIT` only bounds a broken
//! run. Nothing names a device.

use super::gate_369_s6c::{GATE_WAIT, claims_after, head};
use super::gate_373_nav3a::{AWAY, MENU, RETURN_HOME, screens};
use super::gate_398_rd1b::{bound, resolved_handset};
use super::gate_idle2_auto_host::{admitted, idle_outcomes, packs, rest_record};
use super::instance_workers::{all_events, phases};
use super::*;
use crate::codes::IdleCode;
use crate::idle_action::{
    HandsetRest, IdleEnd, IdlePlan, IdlePlanner, IdleStep, IdleView, MemberRest, device_plan,
};
use crate::policy_host::DeviceGroupHold;
use crate::schedule_explanation::ScheduleExplanationTable;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{InstanceStuckRecovery, RuntimeConfigManifest, RuntimeLifecyclePhase};
use actingcommand_policy::{
    DecisionReason, DeviceGroupWait, EligibilityState, PolicyCode, PolicyEvaluation,
    SchedulingDecisionState, TaskDecision,
};
use actingcommand_runtime_config::{
    DefaultsFile, IdleAction, IdleConfig, annotate_settable, mechanism_rows, render_parameters,
};
use actingcommand_scheduler::ClaimKind;
use serde_json::{Value, json};

/// The two members' aliases and applications, the group's name and its neutral fake serial,
/// distinct from the other modules'.
pub(super) const A: &str = "a3a.member.a";
pub(super) const B: &str = "a3a.member.b";
const APP_A: &str = "neutral.member.a";
const APP_B: &str = "neutral.member.b";
const GROUP: &str = "device.a3a";
const SERIAL: &str = "TESTSERIAL5260";
/// The manual clock's first Unix reading; its monotonic reading starts at 0.
pub(super) const NOW_UNIX_MS: u64 = 1_800_000_000_000;
const MINUTE_MS: u64 = 60_000;
const HOUR_MS: u64 = 60 * MINUTE_MS;
/// A day, the longest gap the scheduler plans.
const DAY_MS: u64 = 24 * HOUR_MS;
/// `device_state.sample_interval_ms` and `device_state.fact_ttl_ms` here: an hour.
const QUIET_MS: u64 = HOUR_MS;
/// `idle.return_home_min_gap_ms`'s default.
const HOME_MS: u64 = 10 * MINUTE_MS;
/// `idle.min_gap_ms`'s default.
const CLOSE_MS: u64 = 30 * MINUTE_MS;
/// The two wake leads' defaults.
const WAKE_LEAD_MS: u64 = 5 * MINUTE_MS;

// ---- The planner.

/// `return_home` with the default threshold and the defaults otherwise.
const fn return_home() -> IdleConfig {
    IdleConfig {
        action: IdleAction::ReturnHome(HOME_MS),
        min_gap_ms: CLOSE_MS,
        close_app_wake_lead_ms: WAKE_LEAD_MS,
        stop_emulator_wake_lead_ms: WAKE_LEAD_MS,
    }
}

/// A plan evaluated at `at` with no due task and the member's next wake `next_wake`.
const fn idle_plan(at: u64, next_wake: Option<u64>) -> IdlePlan {
    IdlePlan {
        evaluated_at_unix_ms: at,
        due_now: false,
        next_wake_unix_ms: next_wake,
        reading_due_unix_ms: None,
    }
}

/// A free handset member that may rest, `rest` saying whether the device's rest is its own.
fn member(rest: MemberRest) -> IdleView {
    IdleView {
        app_wakeable: true,
        emulator_wakeable: true,
        handset: Some(HandsetRest::Ready),
        member: Some(rest),
        ..IdleView::default()
    }
}

// p1: one member's plan and flag come back as they are; two members' plans read as one: the
// earliest next wake, uncounted when either is, a task due when either's is, a reading due at its
// own later evaluation due at the earlier one; a member without a plan yet leaves the device none.
#[test]
fn a3a_p1_the_device_plan_reads_every_members_plan_as_one() {
    let t0 = NOW_UNIX_MS;
    let far = idle_plan(t0, Some(t0 + DAY_MS));
    let soon = idle_plan(t0, Some(t0 + 2 * HOUR_MS));
    assert_eq!(device_plan(&[(Some(far), false)]), (Some(far), false));
    assert_eq!(device_plan(&[(None, true)]), (None, true));
    assert_eq!(
        device_plan(&[(Some(far), false), (Some(soon), false)]),
        (Some(soon), false)
    );
    assert_eq!(
        device_plan(&[(Some(far), false), (Some(soon), true)]),
        (Some(soon), true),
        "uncounted when one member's plan does not count its last run"
    );
    assert_eq!(
        device_plan(&[(Some(far), false), (None, false)]),
        (None, false),
        "a member without a plan yet"
    );
    let due = IdlePlan {
        due_now: true,
        ..soon
    };
    assert_eq!(
        device_plan(&[(Some(far), false), (Some(due), false)]),
        (Some(due), false),
        "a task due on one member"
    );
    let reading = IdlePlan {
        evaluated_at_unix_ms: t0 + MINUTE_MS,
        due_now: false,
        next_wake_unix_ms: None,
        reading_due_unix_ms: Some(t0 + MINUTE_MS),
    };
    assert_eq!(
        device_plan(&[(Some(far), false), (Some(reading), false)]),
        (
            Some(IdlePlan {
                evaluated_at_unix_ms: t0,
                due_now: false,
                next_wake_unix_ms: Some(t0 + DAY_MS),
                reading_due_unix_ms: Some(t0),
            }),
            false
        ),
        "a reading due at its own evaluation stays due"
    );
}

// p2: a withheld member takes no step and keeps its stretch, also one that may not rest (which a
// handset alone would give its stretch up for); the member in front rests on the device's plan, its
// next due time the device's earliest; the device's work ends the stretch of the member in front.
#[test]
fn a3a_p2_only_the_member_in_front_rests_and_a_withheld_one_keeps_its_stretch() {
    let t0 = NOW_UNIX_MS;
    let (device, uncounted) = device_plan(&[
        (Some(idle_plan(t0, Some(t0 + DAY_MS))), false),
        (Some(idle_plan(t0, Some(t0 + 2 * HOUR_MS))), false),
    ]);
    assert!(!uncounted);
    let mut planner = IdlePlanner::default();
    for view in [
        member(MemberRest::Withheld),
        IdleView {
            handset: Some(HandsetRest::Unready),
            ..member(MemberRest::Withheld)
        },
    ] {
        assert_eq!(
            planner.check(B, &return_home(), view, device, t0),
            None,
            "{view:?}"
        );
        assert!(!planner.rested(B), "{view:?}: its stretch kept");
    }
    assert_eq!(
        planner.check(A, &return_home(), member(MemberRest::InFront), device, t0),
        Some(IdleStep::Rest {
            next_due_unix_ms: Some(t0 + 2 * HOUR_MS),
            within_ms: HOME_MS,
        })
    );
    planner.finished(A, IdleEnd::Done);
    assert!(planner.rested(A));
    let later = t0 + MINUTE_MS;
    let busy = IdleView {
        leased: true,
        ..member(MemberRest::InFront)
    };
    assert_eq!(planner.check(A, &return_home(), busy, device, later), None);
    assert!(!planner.rested(A), "the device's work ended the stretch");
}

// ---- The host.

fn instance_text(instance: InstanceId) -> String {
    match serde_json::to_value(instance).expect("instance id encodes") {
        Value::String(text) => text,
        other => panic!("an instance id is a string: {other}"),
    }
}

/// The configuration actingd assembles over the defaults file: the `device_state` section's
/// sampler and facts at the quiet hour, and each member's entry with its idle action and its stuck
/// recovery off (fix round 2: the entry's own key; left out, it takes the section's `enabled`, on
/// by default, over the host's own setting, and the lease sweep hands a fence to a ladder whose
/// claim then holds the device).
fn manifest(members: &[(InstanceId, &str)]) -> RuntimeConfigManifest {
    let ids = members
        .iter()
        .map(|(id, _)| instance_text(*id))
        .collect::<Vec<_>>();
    let entries = members
        .iter()
        .zip(&ids)
        .map(|((_, action), id)| {
            json!({"instance_id": id, "stuck_recovery": false, "idle": {"action": action}})
        })
        .collect::<Vec<_>>();
    let file = json!({
        "device_state": {"sample_interval_ms": QUIET_MS, "fact_ttl_ms": QUIET_MS},
        "instances": entries,
    });
    let (_, defaults) = DefaultsFile::shipped().expect("the defaults file parses");
    let mut parameters = render_parameters(&mechanism_rows(), &ids, &defaults, &file, &|_| None)
        .expect("the sections resolve");
    annotate_settable(&mut parameters).expect("every key is in the key table");
    RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters,
    }
}

/// The started host of the group A and B on one handset. Workflow #526 rest withheld: shared with
/// `gate_526_rest_withheld`.
pub(super) struct Device {
    /// Workflow #526 standby: shared with `gate_526_standby`.
    pub(super) root: TempDir,
    pub(super) host: RuntimeHost,
    pub(super) clock: Arc<ManualRuntimeClock>,
    handset: Arc<FakeHandset>,
    pub(super) ids: BTreeMap<&'static str, InstanceId>,
}

/// The group's host: A under the idle action `a`, B under `b`, the members `paused` held by the
/// start's pause (`instance.added`, as an entry that declares `start_paused`); each member's frames
/// `away` then, after an input, `menu`; their stuck recovery off.
pub(super) fn start(a: &str, b: &str, paused: &[&'static str]) -> Device {
    let root = TempDir::new().expect("tempdir");
    let clock = Arc::new(ManualRuntimeClock::new(NOW_UNIX_MS, 0));
    let handset = Arc::new(FakeHandset::default());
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
            state.physical_task_geometry.store(true, Ordering::Release);
            state
                .transition_capture_after_input
                .store(true, Ordering::Release);
            *state.application_id.lock().expect("fake application id") =
                Some((*application).to_owned());
            screens(&state, vec![AWAY, MENU]);
            (*alias, state)
        })
        .collect::<BTreeMap<_, _>>();
    let package_path = root.path().join("a3a-startup-package.zip");
    fs::write(&package_path, neutral_contained_task_package(true)).expect("write startup package");
    let startup = ContainedTaskRequest::new(package_path.to_string_lossy().into_owned())
        .and_then(|request| request.with_response_deadline_ms(60_000))
        .expect("startup package request");
    let mut provider = FakeProvider::from_entries(
        members
            .iter()
            .map(|(alias, _)| ((*alias).to_owned(), ids[alias], Arc::clone(&states[alias]))),
    )
    .with_device_endpoints();
    for (alias, _) in members {
        provider = provider
            .with_resolved_for(
                alias,
                resolved_handset(alias, ids[alias], bound(alias, SERIAL)),
            )
            .with_handset(alias, Arc::clone(&handset));
    }
    let off = InstanceStuckRecovery {
        enabled: false,
        cooldown_secs: 600,
    };
    let device = ids[A].min(ids[B]);
    let host = RuntimeHost::start(
        config(&root)
            .with_runtime_clock(clock.clone())
            .with_stuck_recovery(BTreeMap::from([(A.to_owned(), off), (B.to_owned(), off)]))
            .with_startup_packages(BTreeMap::from([
                (A.to_owned(), startup.clone()),
                (B.to_owned(), startup),
            ]))
            .with_standard_packs_root(Some(packs(root.path(), true)))
            .with_config_manifest(manifest(&[(ids[A], a), (ids[B], b)]))
            .with_device_keys(BTreeMap::from([(ids[A], device), (ids[B], device)]))
            .with_device_group_names(BTreeMap::from([
                (A.to_owned(), GROUP.to_owned()),
                (B.to_owned(), GROUP.to_owned()),
            ]))
            .with_start_paused(paused.iter().map(|alias| ids[alias]).collect()),
        Arc::new(provider),
    )
    .expect("the group's host");
    Device {
        root,
        host,
        clock,
        handset,
        ids,
    }
}

/// The member's plan evaluated at `at`: no task due, its next one `gap` away (none: none planned).
fn plan_at(at: u64, gap: Option<u64>) -> IdlePlan {
    idle_plan(at, gap.map(|gap| at + gap))
}

impl Device {
    /// One sample of the device now, as the sampler takes it: both members read awake.
    pub(super) fn sample(&self) {
        self.host.device_state_sample_for_test().expect("a sample");
    }

    /// `alias` is noted in front of the device, as its switch notes it.
    pub(super) fn front(&self, alias: &str) {
        self.host
            .note_device_front_for_test(alias)
            .expect("the member in front");
    }

    /// One idle check at `at` with each member's plan of `plans`, both members' policy identity
    /// the neutral game and server.
    fn check_plans(&self, at: u64, plans: [IdlePlan; 2]) {
        let [a, b] = plans;
        self.check_given(at, &[(A, a), (B, b)]);
    }

    /// One idle check at `at` with the plans `plans` gives by alias (a member it leaves out has
    /// none yet), both members' policy identity the neutral game and server.
    fn check_given(&self, at: u64, plans: &[(&str, IdlePlan)]) {
        self.clock.set_unix_ms(at);
        let identity = || ("neutral".to_owned(), "test".to_owned());
        self.host
            .check_idle_instances_with_identities_for_test(
                &plans
                    .iter()
                    .map(|(alias, plan)| ((*alias).to_owned(), *plan))
                    .collect::<BTreeMap<_, _>>(),
                &BTreeMap::from([(A.to_owned(), identity()), (B.to_owned(), identity())]),
            )
            .expect("the idle check");
    }

    /// One idle check at `at`, A's next task `a` away and B's `b` (none: none planned).
    pub(super) fn check(&self, at: u64, a: Option<u64>, b: Option<u64>) {
        self.check_plans(at, [plan_at(at, a), plan_at(at, b)]);
    }

    /// Whether `alias` rested in its current idle stretch.
    pub(super) fn rested(&self, alias: &str) -> bool {
        self.host
            .idle_rested_for_test(alias)
            .expect("the idle planner")
    }

    /// Fix round 2: whether the device's rest is `alias`'s own now, as the idle check reads it
    /// from memory (`HostShared::member_rest`); nothing is queued, run or recorded.
    fn member_rest(&self, alias: &str) -> Option<MemberRest> {
        self.host
            .idle_member_rest_for_test(alias)
            .expect("the device's rest")
    }

    /// Nothing was taken on `alias` after `before`: no claim, no idle record, its stretch kept.
    pub(super) fn assert_took_nothing(&self, alias: &str, before: u64) {
        assert!(
            claims_after(&self.host, self.ids[alias], before).is_empty(),
            "{alias}: no claim"
        );
        assert!(
            idle_outcomes(&self.host, self.ids[alias], before).is_empty(),
            "{alias}: nothing recorded"
        );
        assert!(!self.rested(alias), "{alias}: its stretch kept");
    }

    /// Nothing was taken on the device after `before`: on neither member, and nothing sent to the
    /// device (no wake key, no keyguard dismissed).
    pub(super) fn assert_nothing_taken(&self, before: u64) {
        for alias in [A, B] {
            self.assert_took_nothing(alias, before);
        }
        assert!(self.handset.actions().is_empty(), "nothing sent");
    }

    /// The first rest since the start ended: after `before` A's one claim, the return-home package
    /// its game declares run on it and one `instance_idle_action` (`run_idle_action`,
    /// `return_home`), A rested; nothing on B, nothing sent to the device.
    pub(super) fn assert_a_rested_once(&self, before: u64) {
        assert_eq!(
            self.host.await_idle_action_ends_for_test(1, GATE_WAIT),
            Some(1),
            "the rest ended"
        );
        assert_eq!(
            claims_after(&self.host, self.ids[A], before).len(),
            1,
            "A's rest's claim"
        );
        assert_eq!(
            idle_outcomes(&self.host, self.ids[A], before),
            [rest_record()]
        );
        assert!(
            admitted(&self.host, before, RETURN_HOME),
            "the rest ran the return-home package the game declares"
        );
        assert!(self.rested(A));
        self.assert_took_nothing(B, before);
        assert!(self.handset.actions().is_empty(), "no wake key");
    }

    /// The `next_occurrence_unix_ms` of each of `alias`'s `instance_idle_action` records after
    /// `after`, in order.
    pub(super) fn next_due(&self, alias: &str, after: u64) -> Vec<Option<u64>> {
        let events = all_events(&self.host);
        phases(&events)
            .into_iter()
            .filter(|(event, _)| {
                event.sequence() > after && event.links().instance_id() == Some(&self.ids[alias])
            })
            .filter_map(|(_, phase)| match phase {
                RuntimeLifecyclePhase::DeviceStateObserved { outcome }
                    if outcome.is(IdleCode::Taken) =>
                {
                    Some(
                        outcome
                            .value("next_occurrence_unix_ms")
                            .and_then(Value::as_u64),
                    )
                }
                _ => None,
            })
            .collect()
    }

    pub(super) fn close(self) {
        assert!(
            self.host.fatal_error().expect("runtime health").is_none(),
            "the Runtime goes on"
        );
        self.host.close().expect("close the group's host");
    }
}

/// The group with both members under `return_home`, the device sampled, A noted in front.
pub(super) fn both_resting_a_in_front(paused: &[&'static str]) -> Device {
    let device = start("return_home", "return_home", paused);
    device.sample();
    device.front(A);
    device
}

// h1: both members under `return_home`, A in front, A's next task a day away and B's two hours: one
// claim of A, the declared return-home package run on it, one `instance_idle_action` naming the
// device's earliest next due time (B's), nothing on B; a later check of the stretch takes nothing.
#[test]
fn a3a_h1_of_two_members_resting_home_only_the_one_in_front_rests_once() {
    let device = both_resting_a_in_front(&[]);
    let before = head(&device.host);
    device.check(NOW_UNIX_MS, Some(DAY_MS), Some(2 * HOUR_MS));
    device.assert_a_rested_once(before);
    assert_eq!(
        device.next_due(A, before),
        [Some(NOW_UNIX_MS + 2 * HOUR_MS)],
        "the device's earliest next due time"
    );

    let after_rest = head(&device.host);
    device.check(NOW_UNIX_MS + MINUTE_MS, Some(DAY_MS), Some(DAY_MS));
    for alias in [A, B] {
        assert!(
            claims_after(&device.host, device.ids[alias], after_rest).is_empty(),
            "{alias}: one rest per stretch of the device"
        );
    }
    device.close();
}

// h2: A in front with a day to its next task; B's next task five minutes away (below the rest's
// threshold), then B's task due: no claim, nothing recorded, no stretch given up. B's next task a
// day away: A rests once.
#[test]
fn a3a_h2_another_members_task_soon_keeps_the_device_from_resting() {
    let device = both_resting_a_in_front(&[]);
    let before = head(&device.host);
    device.check(NOW_UNIX_MS, Some(DAY_MS), Some(5 * MINUTE_MS));
    let due_at = NOW_UNIX_MS + MINUTE_MS;
    device.check_plans(
        due_at,
        [
            plan_at(due_at, Some(DAY_MS)),
            IdlePlan {
                due_now: true,
                ..plan_at(due_at, None)
            },
        ],
    );
    device.assert_nothing_taken(before);

    device.check(NOW_UNIX_MS + 2 * MINUTE_MS, Some(DAY_MS), Some(DAY_MS));
    device.assert_a_rested_once(before);
    device.close();
}

// h3: a fresh start knows no member in front: with both under `return_home` and a day to each next
// task, nothing is taken, recorded or sent. Once A is noted in front, A rests once.
#[test]
fn a3a_h3_with_no_member_known_in_front_none_rests() {
    let device = start("return_home", "return_home", &[]);
    device.sample();
    let before = head(&device.host);
    device.check(NOW_UNIX_MS, Some(DAY_MS), Some(DAY_MS));
    device.assert_nothing_taken(before);

    device.front(A);
    device.check(NOW_UNIX_MS + MINUTE_MS, Some(DAY_MS), Some(DAY_MS));
    device.assert_a_rested_once(before);
    device.close();
}

// h4: A in front under `none`, B under `return_home`, a day to each next task: nothing on either;
// B does not rest in A's place.
#[test]
fn a3a_h4_a_member_in_front_under_none_rests_nothing_and_hands_nothing_on() {
    let device = start("none", "return_home", &[]);
    device.sample();
    device.front(A);
    let before = head(&device.host);
    device.check(NOW_UNIX_MS, Some(DAY_MS), Some(DAY_MS));
    device.check(NOW_UNIX_MS + MINUTE_MS, Some(DAY_MS), None);
    device.assert_nothing_taken(before);
    device.close();
}

// h5: while A's rest holds the device's key, B's admission as the policy reads it waits
// `device_group_waiting` `held` behind A's emulator-control claim; once the rest is over, nothing
// keeps B from its device.
#[test]
fn a3a_h5_another_members_work_due_during_the_rest_waits_for_it_and_goes_after() {
    let device = both_resting_a_in_front(&[]);
    let on_key = device
        .host
        .device_group_hold_on_idle_rest_key_for_test(B)
        .expect("the hook on the rest's key");
    let before = head(&device.host);
    device.check(NOW_UNIX_MS, Some(DAY_MS), Some(DAY_MS));
    device.assert_a_rested_once(before);
    assert_eq!(
        on_key
            .recv_timeout(GATE_WAIT)
            .expect("B's hold read on the rest's key"),
        Some(DeviceGroupHold {
            wait: DeviceGroupWait::Held,
            alias: A.to_owned(),
            task_id: None,
            holder_kind: Some(ClaimKind::EmulatorControl),
        }),
        "B waits behind the rest"
    );
    assert_eq!(
        device
            .host
            .device_group_hold_for_test(B)
            .expect("B's hold after the rest"),
        None,
        "the rest over, nothing keeps B from its device"
    );
    device.close();
}

// h6: B held by a pause (the start's), a day to each member's next task: A in front rests once. A
// itself held by a pause: nothing. (What B's plan may hold while B is paused: h8.)
#[test]
fn a3a_h6_another_members_pause_does_not_keep_the_device_from_resting_its_own_does() {
    let device = both_resting_a_in_front(&[B]);
    let before = head(&device.host);
    device.check(NOW_UNIX_MS, Some(DAY_MS), Some(DAY_MS));
    device.assert_a_rested_once(before);
    device.close();

    let device = both_resting_a_in_front(&[A]);
    let before = head(&device.host);
    device.check(NOW_UNIX_MS, Some(DAY_MS), Some(DAY_MS));
    device.assert_nothing_taken(before);
    device.close();
}

// h7: B held by a player: A in front takes nothing and keeps its stretch; once the hold ends, A
// rests once. B fenced: the device's rest, A's own before, is withheld from A, and A takes nothing
// and keeps its stretch; once B's fence is off (as its lift takes it off, without the lift's
// records), the rest is A's own again. Fix round 2: the control reads that judgment and not a rest
// after the fence, since a fence's hand-off holds the device too while the fence holds (a ladder's
// claim in the device's queue, or a person's wait whose rechecks queue self-checks there) and only
// a preparation on such a claim lifts it; the fence alone is taken off here, and no ladder takes it
// (the members' stuck recovery is off).
#[test]
fn a3a_h7_another_member_fenced_or_held_by_a_player_keeps_the_device_from_resting() {
    let device = both_resting_a_in_front(&[]);
    device
        .host
        .hold_player_for_test(B, true)
        .expect("a player holds B");
    let before = head(&device.host);
    device.check(NOW_UNIX_MS, Some(DAY_MS), Some(DAY_MS));
    device.assert_nothing_taken(before);
    device
        .host
        .hold_player_for_test(B, false)
        .expect("the player's hold ends");
    device.check(NOW_UNIX_MS + MINUTE_MS, Some(DAY_MS), Some(DAY_MS));
    device.assert_a_rested_once(before);
    device.close();

    let device = both_resting_a_in_front(&[]);
    assert_eq!(
        device.member_rest(A),
        Some(MemberRest::InFront),
        "A's own before the fence"
    );
    device.host.fence_instance_for_test(B).expect("fence B");
    assert_eq!(
        device.member_rest(A),
        Some(MemberRest::Withheld),
        "withheld while B is fenced"
    );
    let before = head(&device.host);
    device.check(NOW_UNIX_MS, Some(DAY_MS), Some(DAY_MS));
    device.assert_took_nothing(A, before);
    device
        .host
        .forget_fence_for_test(B)
        .expect("B's fence taken off");
    assert_eq!(
        device.member_rest(A),
        Some(MemberRest::InFront),
        "A's own once B's fence is off"
    );
    device.close();
}

/// A plan of B's evaluated at `at` that counts a task of B due now.
fn due_now(at: u64) -> IdlePlan {
    IdlePlan {
        due_now: true,
        ..plan_at(at, None)
    }
}

// h8 (fix round 1): B held by a pause (the start's), its plan counting a task due now: A in front
// rests once, its record naming A's own next due time, a day away; B so held with no plan yet: A
// rests once. B not paused, the same plans: nothing is taken, recorded or sent.
#[test]
fn a3a_h8_a_paused_members_plan_is_left_out_of_the_devices() {
    let device = both_resting_a_in_front(&[B]);
    let before = head(&device.host);
    device.check_plans(
        NOW_UNIX_MS,
        [plan_at(NOW_UNIX_MS, Some(DAY_MS)), due_now(NOW_UNIX_MS)],
    );
    device.assert_a_rested_once(before);
    assert_eq!(
        device.next_due(A, before),
        [Some(NOW_UNIX_MS + DAY_MS)],
        "A's own next due time"
    );
    device.close();

    let device = both_resting_a_in_front(&[B]);
    let before = head(&device.host);
    device.check_given(NOW_UNIX_MS, &[(A, plan_at(NOW_UNIX_MS, Some(DAY_MS)))]);
    device.assert_a_rested_once(before);
    device.close();

    let device = both_resting_a_in_front(&[]);
    let before = head(&device.host);
    device.check_plans(
        NOW_UNIX_MS,
        [plan_at(NOW_UNIX_MS, Some(DAY_MS)), due_now(NOW_UNIX_MS)],
    );
    device.assert_nothing_taken(before);
    device.close();
}

/// The scheduler's latest plans after an evaluation at `at` whose one decision is a task of B
/// waiting for the device (`device_group_waiting`, eligible, no wake of its own): a task of B due,
/// nothing of A's.
fn b_waiting_for_the_device(at: u64) -> ScheduleExplanationTable {
    let mut table = ScheduleExplanationTable::default();
    table.record(
        &PolicyEvaluation {
            decisions: vec![TaskDecision {
                task_id: "a3a.task.b".to_owned(),
                instance_id: Some(B.to_owned()),
                eligibility: EligibilityState::True,
                state: SchedulingDecisionState::Deferred,
                rank: None,
                detection_suggestions: Vec::new(),
                reasons: vec![DecisionReason {
                    outcome: Outcome::new(PolicyCode::DeviceGroupWaiting),
                    detail: "device_group_waiting".to_owned(),
                }],
                next_wake_unix_ms: None,
                cooldown_until_unix_ms: None,
            }],
            next_wake_unix_ms: None,
            preload_hint: None,
            dispatch_intents: Vec::new(),
            reason_chains: Vec::new(),
        },
        "sha256:a3a-fix1",
        at,
        &|_: &str, _: &str| -> Option<(u64, String)> { None },
    );
    table
}

// h9 (fix round 1): the check is given plans that let A rest (a day to each member's next task)
// while the scheduler's latest plans, which the rest's key reads again, count a task of B due: A's
// rest's claim is queued and given up on its key, as for a pause that came meanwhile; nothing runs,
// nothing is recorded or sent, A's stretch goes on, nothing is taken on B.
#[test]
fn a3a_h9_another_members_work_due_on_the_rests_key_gives_the_rest_up() {
    let device = both_resting_a_in_front(&[]);
    let table = b_waiting_for_the_device(NOW_UNIX_MS);
    assert_eq!(
        table.idle_plan(B),
        Some(due_now(NOW_UNIX_MS)),
        "B's latest plan"
    );
    assert_eq!(
        table.idle_plan(A),
        Some(plan_at(NOW_UNIX_MS, None)),
        "A's latest plan"
    );
    device
        .host
        .replace_schedule_explanation_for_test(table)
        .expect("the scheduler's latest plans");
    let before = head(&device.host);
    device.check(NOW_UNIX_MS, Some(DAY_MS), Some(DAY_MS));
    assert_eq!(
        device.host.await_idle_action_ends_for_test(1, GATE_WAIT),
        Some(1),
        "the rest's claim ended on its key"
    );
    assert_eq!(
        claims_after(&device.host, device.ids[A], before).len(),
        1,
        "A's rest's claim"
    );
    assert!(
        idle_outcomes(&device.host, device.ids[A], before).is_empty(),
        "no rest recorded"
    );
    assert!(
        !admitted(&device.host, before, RETURN_HOME),
        "no return-home package run"
    );
    assert!(!device.rested(A), "A's stretch goes on");
    device.assert_took_nothing(B, before);
    assert!(device.handset.actions().is_empty(), "nothing sent");
    device.close();
}
