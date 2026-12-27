// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #526 rest here (`actingd-config` revision 69; `contracts/device-group.md`, "The member the
//! device rests on"): an idle device of several is moved to the member it is told to rest on
//! (`instance.<id>.idle.rest_device_here`). The planner on a manual clock, and the host with three
//! members A, B and C of one group, each a handset bound to one device (one neutral fake serial or one
//! iOS device key, one fake handset answering the device state of all), each with its own application
//! and the neutral startup package of `gate_526_rest`, whose one step restarts the application; the
//! device is told to rest on B. A is noted in front as a switch notes it. What the device answers in
//! front is the test's until B's application was commanded, B's from then on. The sampler's interval
//! and the facts' lifetime are an hour, so it stays quiet; a test samples the device itself.
//!
//! - The planner: neither gap alone moves the device, both do, a rest of its own and a look do not
//!   begin the quiet time anew and work does (p1); a failed move holds the next back by doubling, a
//!   front left down is moved from only after one, and the member in front ends the row (p2).
//! - Through the host: d1 to d7 and d9 of the slice, the key's own check again (k1), an iOS handset's
//!   front (i1), and a device told nothing (n1). d8 is the configuration's gate
//!   (`runtime-config`, `gate_526_standby_here`).
//!
//! Every wait returns as soon as what it waits for has happened; `GATE_WAIT` only bounds a broken
//! run. Nothing names a device.

use super::gate_369_s6c::{GATE_WAIT, claims_after, head, send};
use super::gate_373_nav3a::{AWAY, MENU, RETURN_HOME, screens};
use super::gate_373_nav6::clock_now;
use super::gate_398_rd1b::{bound, resolved_handset};
use super::gate_479_f3a::bound_ios;
use super::gate_526_a3a::{A, B};
use super::gate_526_rest::startup_package;
use super::gate_526_rest_undispatchable as plans;
use super::gate_526_standby as standby;
use super::gate_idle2_auto_host::{admitted, idle_outcomes, packs, rest_record};
use super::instance_workers::all_events;
use super::*;
use crate::codes::{HostCode, IdleCode, IdleHold, IdleLocation};
use crate::idle_action::{
    HandsetRest, HereFront, HereSetAside, IdlePlan, IdlePlanner, IdleStep, IdleView, MemberRest,
    RestHere,
};
use crate::policy_host::DeviceGroupHold;
use actingcommand_contract::{InstanceStuckRecovery, RuntimeConfigManifest};
use actingcommand_device::DeviceStateAction;
use actingcommand_device::codes::DeviceStateCode;
use actingcommand_policy::{
    DeviceGroupWait, EligibilityState, PolicyCode, SchedulingDecisionState,
};
use actingcommand_runtime_config::{
    DefaultsFile, annotate_settable, mechanism_rows, render_parameters,
};
use actingcommand_scheduler::ClaimKind;
use serde_json::{Value, json};

/// The third member; A and B are `gate_526_a3a`'s names.
const C: &str = "here.member.c";
const APP_A: &str = "neutral.member.a";
const APP_B: &str = "neutral.member.b";
const APP_C: &str = "neutral.member.c";
const MEMBERS: [(&str, &str); 3] = [(A, APP_A), (B, APP_B), (C, APP_C)];
const GROUP: &str = "device.here";
const SERIAL: &str = "TESTSERIAL5269";
/// An application of no member, and the fake handset's home screen.
const OUTSIDE: &str = "com.example.other";
const LAUNCHER: &str = "com.example.launcher";
/// A first pixel that shows no page of the startup package.
const NO_PAGE: [u8; 3] = [1, 2, 3];
/// The manual clock's first Unix reading; its monotonic reading starts at 0.
const T0: u64 = 1_800_000_000_000;
const MINUTE_MS: u64 = 60_000;
/// A day, the longest gap the scheduler plans.
const DAY_MS: u64 = 24 * 60 * MINUTE_MS;
/// `idle.return_home_min_gap_ms`'s default, and the first hold of a move set aside.
const HOME_MS: u64 = 10 * MINUTE_MS;
/// `idle.min_gap_ms`'s default.
const CLOSE_MS: u64 = 30 * MINUTE_MS;
/// `device_state.sample_interval_ms` and `device_state.fact_ttl_ms` here: an hour.
const QUIET_MS: u64 = 60 * MINUTE_MS;

// ---- The planner.

/// A plan evaluated at `at`: no task due, the next one `gap` later (none: none planned).
fn plan_at(at: u64, gap: Option<u64>) -> IdlePlan {
    IdlePlan {
        evaluated_at_unix_ms: at,
        due_now: false,
        next_wake_unix_ms: gap.map(|gap| at + gap),
        reading_due_unix_ms: None,
    }
}

/// A free handset member that may rest, whose device's rest is another's.
fn free() -> IdleView {
    IdleView {
        handset: Some(HandsetRest::Ready),
        member: Some(MemberRest::Withheld),
        ..IdleView::default()
    }
}

/// The device told to rest on the member, `front` in front of it, its gaps the defaults.
fn told_here(front: HereFront, worked: u64) -> RestHere {
    RestHere {
        return_home_min_gap_ms: HOME_MS,
        min_gap_ms: CLOSE_MS,
        front,
        worked,
        resting: false,
    }
}

/// One check of the member at `at` on a plan made then: whether the device is moved to it.
fn moves(planner: &mut IdlePlanner, here: RestHere, view: IdleView, gap: u64, at: u64) -> bool {
    let step = planner.rest_here(B, Some(here), view, Some(plan_at(at, Some(gap))), at);
    match step {
        None => false,
        Some(IdleStep::RestHere {
            from,
            next_due_unix_ms,
            min_gap_ms,
            since_unix_ms,
        }) => {
            assert_eq!(from, here.front);
            assert_eq!(next_due_unix_ms, Some(at + gap));
            assert_eq!(min_gap_ms, CLOSE_MS);
            assert!(at - since_unix_ms >= HOME_MS);
            true
        }
        other => panic!("only a move: {other:?}"),
    }
}

// p1: free for a millisecond less than the one gap with work far away, or for longer with work a
// millisecond closer than the other: no move; both met: a move, at exactly each gap. A lease of a
// rest's own and a look in between leave the quiet time running, and nothing is decided while either
// lasts; a claim, one queued and an act a check missed each begin it anew. Held as it is, itself in
// front, paused, not able to rest or on a plan older than its last work, the member is not moved to.
#[test]
fn here_p1_both_gaps_move_the_device_and_only_work_begins_the_quiet_time_anew() {
    let other = told_here(HereFront::Other, 0);
    let mut planner = IdlePlanner::default();
    assert!(!moves(&mut planner, other, free(), DAY_MS, T0));
    assert!(!moves(
        &mut planner,
        other,
        free(),
        DAY_MS,
        T0 + HOME_MS - 1
    ));
    assert!(!moves(
        &mut planner,
        other,
        free(),
        CLOSE_MS - 1,
        T0 + HOME_MS
    ));
    assert!(moves(&mut planner, other, free(), CLOSE_MS, T0 + HOME_MS));

    let leased = IdleView {
        leased: true,
        ..free()
    };
    let resting = RestHere {
        resting: true,
        ..other
    };
    let looked_at = IdleView {
        manual: true,
        ..free()
    };
    let quiet: [(&str, RestHere, IdleView); 2] = [
        ("a rest's own lease", resting, leased),
        ("a look", other, looked_at),
    ];
    for (what, here, view) in quiet {
        let mut planner = IdlePlanner::default();
        assert!(!moves(&mut planner, other, free(), DAY_MS, T0), "{what}");
        assert!(
            !moves(&mut planner, here, view, DAY_MS, T0 + HOME_MS),
            "{what}: nothing while it lasts"
        );
        assert!(
            moves(&mut planner, other, free(), DAY_MS, T0 + HOME_MS + 1),
            "{what}: the quiet time ran on"
        );
    }

    let queued = IdleView {
        queued: true,
        ..free()
    };
    let acted = told_here(HereFront::Other, 1);
    let work: [(&str, RestHere, IdleView); 3] = [
        ("a claim", other, leased),
        ("a claim queued", other, queued),
        ("an act between two checks", acted, free()),
    ];
    for (what, here, view) in work {
        let mut planner = IdlePlanner::default();
        assert!(!moves(&mut planner, other, free(), DAY_MS, T0), "{what}");
        let at = T0 + HOME_MS;
        assert!(!moves(&mut planner, here, view, DAY_MS, at), "{what}");
        let after = RestHere {
            worked: here.worked,
            ..other
        };
        assert!(
            !moves(&mut planner, after, free(), DAY_MS, at + 1),
            "{what}"
        );
        assert!(
            !moves(&mut planner, after, free(), DAY_MS, at + HOME_MS - 1),
            "{what}: the quiet time began anew"
        );
        assert!(
            moves(&mut planner, after, free(), DAY_MS, at + 1 + HOME_MS),
            "{what}"
        );
    }

    let paused = IdleView {
        paused: true,
        ..free()
    };
    let unready = IdleView {
        handset: Some(HandsetRest::Unready),
        ..free()
    };
    let uncounted = IdleView {
        run_uncounted: true,
        ..free()
    };
    let kept: [(&str, RestHere, IdleView); 6] = [
        ("held", told_here(HereFront::Held, 0), free()),
        ("in front itself", told_here(HereFront::Own, 0), free()),
        ("a front left down", told_here(HereFront::Down, 0), free()),
        ("paused", other, paused),
        ("a dark handset", other, unready),
        ("a plan that misses a run", other, uncounted),
    ];
    for (what, here, view) in kept {
        let mut planner = IdlePlanner::default();
        for at in [T0, T0 + HOME_MS, T0 + 5 * HOME_MS] {
            assert!(!moves(&mut planner, here, view, DAY_MS, at), "{what}");
        }
    }
    let mut planner = IdlePlanner::default();
    let at = T0 + HOME_MS;
    assert!(!moves(&mut planner, other, free(), DAY_MS, T0));
    assert_eq!(
        planner.rest_here(B, Some(other), free(), None, at),
        None,
        "no plan yet"
    );
    let due = IdlePlan {
        due_now: true,
        ..plan_at(at, None)
    };
    assert_eq!(
        planner.rest_here(B, Some(other), free(), Some(due), at),
        None,
        "a task due"
    );
}

// p2: each move in a row that fails holds the next back 10, 20, 40, 80, 120 and 120 minutes from its
// failure, up to and with the hold's end; after it a front its failure left down is moved from, one
// left down otherwise is not. One given up on its key is no failure, and starts the quiet time anew.
// The member in front, the device moved to it and the key cleared each end the row.
#[test]
fn here_p2_a_failed_move_holds_the_next_back_by_doubling() {
    let down = told_here(HereFront::Down, 0);
    let other = told_here(HereFront::Other, 0);
    let mut planner = IdlePlanner::default();
    let mut at = T0;
    assert!(!moves(&mut planner, other, free(), DAY_MS, at));
    at += HOME_MS;
    assert!(moves(&mut planner, other, free(), DAY_MS, at));
    planner.here_left(B);
    assert!(!moves(&mut planner, other, free(), DAY_MS, at + 1));
    at += 1 + HOME_MS;
    assert!(moves(&mut planner, other, free(), DAY_MS, at));
    for (failures, hold_minutes) in [
        (1_u32, 10_u64),
        (2, 20),
        (3, 40),
        (4, 80),
        (5, 120),
        (6, 120),
    ] {
        let until = at + hold_minutes * MINUTE_MS;
        assert_eq!(
            planner.here_failed(B, at),
            Some(HereSetAside {
                failures,
                next_eligible_unix_ms: until,
            })
        );
        assert_eq!(planner.here_failed(B, at), None, "told once");
        for held in [at, until] {
            assert!(
                !moves(&mut planner, down, free(), DAY_MS, held),
                "failure {failures}: held back"
            );
        }
        at = until + 1;
        assert!(
            moves(&mut planner, down, free(), DAY_MS, at),
            "failure {failures}: tried again"
        );
    }
    assert!(planner.closed().is_empty(), "nothing kept");
    assert!(planner.owing_wakes().is_empty(), "no wake owed");

    planner.here_in_front(B);
    let ended_by: [(&str, Option<RestHere>); 3] = [
        ("the device moved to it", Some(other)),
        ("in front", Some(told_here(HereFront::Own, 0))),
        ("the key cleared", None),
    ];
    for (what, here) in ended_by {
        planner.rest_here(B, here, free(), Some(plan_at(at, None)), at);
        assert!(
            !moves(&mut planner, other, free(), DAY_MS, at),
            "{what}: quiet anew"
        );
        at += HOME_MS;
        assert!(moves(&mut planner, other, free(), DAY_MS, at), "{what}");
        assert_eq!(
            planner.here_failed(B, at).map(|aside| aside.failures),
            Some(1),
            "{what} ended the row"
        );
    }
}

// ---- The host.

/// What a host of the fixture is started with.
struct Setup {
    /// The idle actions of A, B and C.
    actions: [&'static str; 3],
    /// Whether the device is told to rest on B.
    here: bool,
    /// The `device_state` section over the quiet hour.
    device_state: Value,
    /// The members the start holds paused.
    paused: Vec<&'static str>,
    ios: bool,
}

impl Default for Setup {
    /// The device told to rest on B, all under `return_home` but A, in front, under `none`: what
    /// moves is the move alone.
    fn default() -> Self {
        Self {
            actions: ["none", "return_home", "return_home"],
            here: true,
            device_state: json!({}),
            paused: Vec::new(),
            ios: false,
        }
    }
}

fn instance_text(instance: InstanceId) -> String {
    match serde_json::to_value(instance).expect("instance id encodes") {
        Value::String(text) => text,
        other => panic!("an instance id is a string: {other}"),
    }
}

/// The configuration actingd assembles over the defaults file for `setup`.
fn manifest(ids: &BTreeMap<&'static str, InstanceId>, setup: &Setup) -> RuntimeConfigManifest {
    let mut device_state = json!({"sample_interval_ms": QUIET_MS, "fact_ttl_ms": QUIET_MS});
    for (key, value) in setup.device_state.as_object().expect("a section object") {
        device_state[key] = value.clone();
    }
    let texts = MEMBERS.map(|(alias, _)| instance_text(ids[alias]));
    let entries = MEMBERS
        .iter()
        .zip(&texts)
        .zip(setup.actions)
        .map(|(((alias, _), id), action)| {
            let mut entry =
                json!({"instance_id": id, "stuck_recovery": false, "idle": {"action": action}});
            if setup.here && *alias == B {
                entry["idle"]["rest_device_here"] = json!(true);
            }
            entry
        })
        .collect::<Vec<_>>();
    let (_, defaults) = DefaultsFile::shipped().expect("the defaults file parses");
    let mut parameters = render_parameters(
        &mechanism_rows(),
        &texts,
        &defaults,
        &json!({"device_state": device_state, "instances": entries}),
        &|_| None,
    )
    .expect("the sections resolve");
    annotate_settable(&mut parameters).expect("every key is in the key table");
    RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters,
    }
}

/// The members' policy identities: the neutral game and server.
fn identities() -> BTreeMap<String, (String, String)> {
    MEMBERS
        .iter()
        .map(|(alias, _)| {
            (
                (*alias).to_owned(),
                ("neutral".to_owned(), "test".to_owned()),
            )
        })
        .collect()
}

/// The started host of the group, A noted in front.
struct Bench {
    root: TempDir,
    host: RuntimeHost,
    clock: Arc<ManualRuntimeClock>,
    handset: Arc<FakeHandset>,
    ids: BTreeMap<&'static str, InstanceId>,
    states: BTreeMap<&'static str, Arc<FakeState>>,
    startup: PathBuf,
    ios: bool,
}

impl Bench {
    fn start(setup: &Setup) -> Self {
        let root = TempDir::new().expect("tempdir");
        let clock = Arc::new(ManualRuntimeClock::new(T0, 0));
        let handset = Arc::new(FakeHandset::default());
        let ids = MEMBERS
            .iter()
            .map(|(alias, _)| (*alias, instance_id()))
            .collect::<BTreeMap<_, _>>();
        let states = MEMBERS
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
        let mut provider = FakeProvider::from_entries(
            MEMBERS
                .iter()
                .map(|(alias, _)| ((*alias).to_owned(), ids[alias], Arc::clone(&states[alias]))),
        )
        .with_device_endpoints();
        for (alias, _) in MEMBERS {
            let endpoint = if setup.ios {
                bound_ios()
            } else {
                bound(alias, SERIAL)
            };
            provider = provider
                .with_resolved_for(alias, resolved_handset(alias, ids[alias], endpoint))
                .with_handset(alias, Arc::clone(&handset));
        }
        let startup = startup_package(&root);
        let request = ContainedTaskRequest::new(startup.to_string_lossy().into_owned())
            .and_then(|request| request.with_response_deadline_ms(MINUTE_MS))
            .expect("startup package request");
        let off = InstanceStuckRecovery {
            enabled: false,
            cooldown_secs: 600,
        };
        let device = ids.values().copied().min().expect("three members");
        let host = RuntimeHost::start(
            config(&root)
                .with_runtime_clock(clock.clone())
                .with_stuck_recovery(
                    MEMBERS
                        .iter()
                        .map(|(alias, _)| ((*alias).to_owned(), off))
                        .collect(),
                )
                .with_startup_packages(
                    MEMBERS
                        .iter()
                        .map(|(alias, _)| ((*alias).to_owned(), request.clone()))
                        .collect(),
                )
                .with_standard_packs_root(Some(packs(root.path(), true)))
                .with_config_manifest(manifest(&ids, setup))
                .with_device_keys(ids.values().map(|id| (*id, device)).collect())
                .with_device_group_names(
                    MEMBERS
                        .iter()
                        .map(|(alias, _)| ((*alias).to_owned(), GROUP.to_owned()))
                        .collect(),
                )
                .with_start_paused(setup.paused.iter().map(|alias| ids[alias]).collect()),
            Arc::new(provider),
        )
        .expect("the group's host");
        let bench = Self {
            root,
            host,
            clock,
            handset,
            ids,
            states,
            startup,
            ios: setup.ios,
        };
        bench
            .host
            .spend_idle_sweep_for_test()
            .expect("the sweep's idle check spent");
        bench.host.device_state_sample_for_test().expect("a sample");
        bench
            .host
            .note_device_front_for_test(A)
            .expect("A in front");
        bench.shows(Some(APP_A));
        bench
    }

    fn state(&self, alias: &str) -> &Arc<FakeState> {
        &self.states[alias]
    }

    /// The device answers `front` in front from now on, until a member's application is commanded:
    /// one started then is in front, and the home screen once the member in front was stopped. An iOS
    /// handset names each member's own application alone.
    fn shows(&self, front: Option<&'static str>) {
        let commanded = MEMBERS.map(|(alias, application)| {
            let state = self.state(alias);
            let before = state.application_count.load(Ordering::Acquire);
            (application, Arc::downgrade(state), before)
        });
        let ios = self.ios;
        for (alias, own) in MEMBERS {
            let commanded = commanded.clone();
            *self
                .state(alias)
                .foreground_script
                .lock()
                .expect("foreground script") = Some(Arc::new(move |_: usize, _: usize| {
                let mut shown = front;
                for (application, state, before) in &commanded {
                    let Some(state) = state.upgrade() else {
                        continue;
                    };
                    if state.application_count.load(Ordering::Acquire) == *before {
                        continue;
                    }
                    let last = state
                        .application_actions
                        .lock()
                        .expect("fake application actions")
                        .last()
                        .copied();
                    if last != Some(STOP) {
                        shown = Some(*application);
                        break;
                    }
                    if shown == Some(*application) {
                        shown = Some(LAUNCHER);
                    }
                }
                shown
                    .filter(|shown| !ios || *shown == own)
                    .map(str::to_owned)
            }));
        }
    }

    /// One idle check at `at` on plans made then, each member's next task `gaps` away, the lease
    /// sweep's own check spent first.
    fn check(&self, at: u64, gaps: [u64; 3]) {
        self.host
            .spend_idle_sweep_for_test()
            .expect("the sweep's idle check spent");
        self.clock.set_unix_ms(at);
        let plans = MEMBERS
            .iter()
            .zip(gaps)
            .map(|((alias, _), gap)| ((*alias).to_owned(), plan_at(at, Some(gap))))
            .collect::<BTreeMap<_, _>>();
        self.host
            .check_idle_instances_with_identities_for_test(&plans, &identities())
            .expect("the idle check");
    }

    /// [`Self::check`] with a day to each member's next task.
    fn check_far(&self, at: u64) {
        self.check(at, [DAY_MS; 3]);
    }

    /// The `ends`-th idle claim since the start ended.
    fn await_end(&self, ends: u64) {
        assert_eq!(
            self.host.await_idle_action_ends_for_test(ends, GATE_WAIT),
            Some(ends),
            "idle claim {ends} ended"
        );
    }

    /// The application commands that reached each member.
    fn commands(&self) -> [Vec<ApplicationLifecycleAction>; 3] {
        MEMBERS.map(|(alias, _)| {
            self.state(alias)
                .application_actions
                .lock()
                .expect("fake application actions")
                .clone()
        })
    }

    fn inputs(&self) -> usize {
        MEMBERS
            .iter()
            .map(|(alias, _)| self.state(alias).input_count.load(Ordering::Acquire))
            .sum()
    }

    /// Nothing reached the device but reads.
    fn assert_untouched(&self, case: &str) {
        assert_eq!(
            self.commands(),
            NO_COMMAND,
            "{case}: no application stopped or started"
        );
        assert_eq!(self.inputs(), 0, "{case}: nothing pressed");
        assert!(self.handset.actions().is_empty(), "{case}: nothing sent");
    }

    fn outcomes(&self, alias: &str, after: u64) -> Vec<String> {
        idle_outcomes(&self.host, self.ids[alias], after)
    }

    fn claims(&self, alias: &str, after: u64) -> usize {
        claims_after(&self.host, self.ids[alias], after).len()
    }

    fn front(&self) -> Option<String> {
        self.host
            .device_front_for_test(A)
            .expect("the member in front")
    }

    /// No switch of B is held back or counted.
    fn assert_no_switch_kept(&self) {
        assert_eq!(
            self.host
                .switch_cooldown_entries_for_test()
                .expect("the switch cooldowns"),
            0
        );
        assert_eq!(
            self.host
                .switch_failing_for_test(B)
                .expect("the failed switches"),
            None
        );
    }

    /// The words of B's moves that left the device as it was after `after`, with the member each
    /// names.
    fn left(&self, after: u64) -> Vec<(String, Option<String>)> {
        standby::told(&self.host, self.ids[B], after, IdleCode::RestWithheld)
            .iter()
            .filter(|outcome| {
                standby::text(outcome, "operation") == Some(IdleLocation::Action.as_str())
            })
            .map(|outcome| {
                (
                    standby::text(outcome, "idle_hold")
                        .expect("its word")
                        .to_owned(),
                    standby::text(outcome, "idle_hold_alias").map(str::to_owned),
                )
            })
            .collect()
    }

    /// The failures of B's moves set aside after `after`: how many in a row, and when the next is
    /// tried.
    fn set_aside(&self, after: u64) -> Vec<(u64, u64)> {
        standby::told(&self.host, self.ids[B], after, IdleCode::RestHereSetAside)
            .iter()
            .map(|outcome| {
                let number = |key: &str| outcome.value(key).and_then(Value::as_u64).expect(key);
                (number("attempts"), number("next_eligible_unix_ms"))
            })
            .collect()
    }

    /// The `failure_code` of each `application_switch_failed` recorded under B after `after`.
    fn switch_failures(&self, after: u64) -> Vec<String> {
        all_events(&self.host)
            .iter()
            .filter(|event| {
                event.sequence() > after
                    && event.event_type() == EventType::RuntimeFailed
                    && event.links().instance_id() == Some(&self.ids[B])
            })
            .filter_map(|event| event.payload().outcome())
            .filter(|outcome| outcome.is(HostCode::ApplicationSwitchFailed))
            .filter_map(|outcome| standby::text(outcome, "failure_code").map(str::to_owned))
            .collect()
    }

    /// A direct run of the startup package on `alias`.
    fn direct_run(&self, alias: &str) -> RuntimeReceipt {
        let ids = IdentifierIssuer::new().expect("identifier issuer");
        send(
            &self.host,
            RuntimeOperation::run_contained_task(
                alias,
                ids.mint_holder_id().expect("holder"),
                ContainedTaskRequest::new(self.startup.to_string_lossy().into_owned())
                    .and_then(|request| request.with_response_deadline_ms(MINUTE_MS))
                    .expect("the run's request"),
            ),
            5_269,
        )
    }

    /// A person's launch of `alias`'s application.
    fn launch(&self, alias: &str) {
        let ids = IdentifierIssuer::new().expect("identifier issuer");
        let launched = send(
            &self.host,
            RuntimeOperation::application_lifecycle(
                alias,
                ids.mint_holder_id().expect("holder"),
                LAUNCH,
            ),
            5_270,
        );
        assert_eq!(
            launched.state(),
            RuntimeReceiptState::Completed,
            "{launched:?}"
        );
    }

    fn close(self) {
        assert!(
            self.host.fatal_error().expect("runtime health").is_none(),
            "the Runtime goes on"
        );
        self.host.close().expect("close the group's host");
    }
}

/// `instance_idle_action` of a device moved to the member it is told to rest on, as `idle_outcomes`
/// writes it.
fn here_record() -> String {
    format!(
        "{} {} rest_here",
        IdleCode::Taken.as_str(),
        IdleLocation::Action.as_str()
    )
}

const STOP: ApplicationLifecycleAction = ApplicationLifecycleAction::Stop;
const LAUNCH: ApplicationLifecycleAction = ApplicationLifecycleAction::Launch;
const RESTART: ApplicationLifecycleAction = ApplicationLifecycleAction::Restart;
/// No application command reached any member.
const NO_COMMAND: [Vec<ApplicationLifecycleAction>; 3] = [Vec::new(), Vec::new(), Vec::new()];

// d1: once the device has been quiet for the one gap and no work is closer than the other, A is
// stopped and B's startup package starts B, on one claim of B, C untouched: B is in front, one record
// says so, no switch cooldown runs and no failed switch is counted. The next check rests B by its own
// standby package, and nothing moves or rests again. A rests by its own action first, or, under
// `none`, never: B is moved to alike, the rest's own run not counted as use of the device.
#[test]
fn here_d1_a_quiet_device_is_moved_to_the_member_and_rests_by_its_package() {
    for front_action in ["return_home", "none"] {
        let bench = Bench::start(&Setup {
            actions: [front_action, "return_home", "return_home"],
            ..Setup::default()
        });
        standby::write_root(bench.root.path(), true, &[standby::STANDBY]);
        bench
            .host
            .give_standby_identities_for_test(identities())
            .expect("the members' game and server");
        let named = standby::name_standby(&bench.host, bench.ids[B], Some(standby::STANDBY));
        assert_eq!(named.state(), RuntimeReceiptState::Completed, "{named:?}");

        let before = head(&bench.host);
        bench.check_far(T0);
        let mut ends = 0;
        if front_action == "return_home" {
            ends += 1;
            bench.await_end(ends);
            assert_eq!(bench.outcomes(A, before), [rest_record()], "A rests first");
        }
        assert_eq!(bench.claims(B, before), 0, "no move yet");

        bench.check_far(T0 + HOME_MS);
        ends += 1;
        bench.await_end(ends);
        assert_eq!(
            bench.commands(),
            [vec![STOP], vec![RESTART], Vec::new()],
            "{front_action}: A stopped, B started"
        );
        assert_eq!(bench.claims(B, before), 1, "on one claim of B");
        assert_eq!(bench.outcomes(B, before), [here_record()]);
        assert_eq!(bench.front().as_deref(), Some(B));
        bench.assert_no_switch_kept();
        assert!(bench.switch_failures(before).is_empty());

        let after = T0 + HOME_MS + MINUTE_MS;
        bench.check_far(after);
        ends += 1;
        bench.await_end(ends);
        assert_eq!(
            bench.outcomes(B, before),
            [here_record(), standby::standby_record()],
            "B rests by its own package"
        );
        assert!(admitted(&bench.host, before, standby::STANDBY));

        let rested = head(&bench.host);
        for at in [after + HOME_MS, after + 3 * HOME_MS] {
            bench.check_far(at);
        }
        for (alias, _) in MEMBERS {
            assert_eq!(bench.claims(alias, rested), 0, "{alias}: nothing more");
        }
        assert!(
            bench.handset.actions().is_empty(),
            "no wake key and no unlock"
        );
        bench.close();
    }
}

// d2: quiet a millisecond short of the gap, and quiet for longer with another member's next work a
// millisecond closer than the other gap: nothing moves, and A keeps resting where it is. A look, held
// over a check, does not begin the quiet time anew; an application command does, and the device is
// moved once it has been quiet for the gap after it.
#[test]
fn here_d2_neither_gap_alone_moves_it_and_work_begins_the_quiet_time_anew() {
    let bench = Bench::start(&Setup {
        actions: ["return_home"; 3],
        ..Setup::default()
    });
    let before = head(&bench.host);
    bench.check_far(T0);
    bench.await_end(1);
    bench.check_far(T0 + HOME_MS - 1);
    bench.check(T0 + 2 * HOME_MS, [DAY_MS, DAY_MS, CLOSE_MS - 1]);
    assert_eq!(bench.claims(B, before), 0, "neither gap alone");
    assert_eq!(bench.outcomes(A, before), [rest_record()], "A rested once");
    assert_eq!(bench.commands(), NO_COMMAND);
    bench.close();

    let bench = Bench::start(&Setup::default());
    let before = head(&bench.host);
    bench.check_far(T0);
    let admission = bench
        .host
        .instance_admission_for_test(A)
        .expect("the device's admission guard");
    {
        let _looking = admission.lock().expect("hold the device");
        bench.check_far(T0 + HOME_MS);
    }
    assert_eq!(bench.claims(B, before), 0, "nothing while it is looked at");
    let launched = T0 + HOME_MS + 1;
    bench.clock.set_unix_ms(launched);
    bench.launch(A);
    bench.check_far(launched + 1);
    bench.check_far(launched + HOME_MS - 1);
    assert_eq!(bench.claims(B, before), 0, "A was used meanwhile");
    bench.check_far(launched + 1 + HOME_MS);
    bench.await_end(1);
    assert_eq!(
        bench.commands(),
        [vec![LAUNCH, STOP], vec![RESTART], vec![]]
    );
    bench.close();

    let bench = Bench::start(&Setup::default());
    bench.check_far(T0);
    let admission = bench
        .host
        .instance_admission_for_test(A)
        .expect("the device's admission guard");
    {
        let _looking = admission.lock().expect("hold the device");
        bench.check_far(T0 + HOME_MS - 1);
    }
    bench.check_far(T0 + HOME_MS);
    bench.await_end(1);
    assert_eq!(
        bench.front().as_deref(),
        Some(B),
        "a look leaves the quiet time running"
    );
    bench.close();
}

// d3: B is in front although the host holds A there: nothing is stopped or started and nothing is
// recorded; B is noted in front and rests by its own action at the next check. Held in front from the
// start, B is never moved to.
#[test]
fn here_d3_the_member_already_in_front_is_neither_stopped_nor_started() {
    let bench = Bench::start(&Setup::default());
    bench.shows(Some(APP_B));
    let before = head(&bench.host);
    bench.check_far(T0);
    bench.check_far(T0 + HOME_MS);
    bench.await_end(1);
    bench.assert_untouched("B in front already");
    assert_eq!(bench.front().as_deref(), Some(B));
    assert!(bench.outcomes(B, before).is_empty(), "nothing to record");
    assert!(bench.left(before).is_empty());

    for at in [T0 + HOME_MS + MINUTE_MS, T0 + 4 * HOME_MS] {
        bench.check_far(at);
    }
    bench.await_end(2);
    assert_eq!(bench.outcomes(B, before), [rest_record()]);
    assert_eq!(
        bench.claims(B, before),
        2,
        "the look at the front and the rest"
    );
    assert_eq!(bench.commands(), NO_COMMAND);
    bench.close();
}

// d4: A paused: nothing moves and A does not rest. B paused: nothing moves, A rests where it is. C
// paused: the device is moved. On the scheduler's latest plans, B's instance unavailable: nothing
// moves, A rests; the same task merely not come: the device is moved.
#[test]
fn here_d4_what_holds_the_front_or_the_member_keeps_the_device_where_it_is() {
    for (paused, a_rests, moved) in [(A, false, false), (B, true, false), (C, true, true)] {
        let bench = Bench::start(&Setup {
            actions: ["return_home"; 3],
            paused: vec![paused],
            ..Setup::default()
        });
        let before = head(&bench.host);
        bench.check_far(T0);
        let mut ends = 0;
        if a_rests {
            ends += 1;
            bench.await_end(ends);
        }
        bench.check_far(T0 + HOME_MS);
        if moved {
            bench.await_end(ends + 1);
        }
        assert_eq!(
            bench.outcomes(A, before).len(),
            usize::from(a_rests),
            "{paused} paused: A's rest"
        );
        assert_eq!(
            bench.claims(B, before),
            usize::from(moved),
            "{paused} paused"
        );
        assert_eq!(
            bench.commands()[0].len(),
            usize::from(moved),
            "{paused} paused: A stopped"
        );
        bench.close();
    }

    // B's task names the same time in both, a day away, so its plan alone would let the device move.
    let latest = |at: u64, eligibility: EligibilityState, code: PolicyCode| {
        plans::latest(
            at,
            vec![
                plans::a_far(at),
                plans::decision(
                    B,
                    plans::TASK_B,
                    SchedulingDecisionState::Blocked,
                    eligibility,
                    code.code(),
                    Some(at + DAY_MS),
                ),
            ],
        )
    };
    for (eligibility, code, moved) in [
        (
            EligibilityState::True,
            PolicyCode::InstanceUnavailable,
            false,
        ),
        (EligibilityState::False, PolicyCode::TriggerFalse, true),
    ] {
        let bench = Bench::start(&Setup {
            actions: ["return_home"; 3],
            ..Setup::default()
        });
        let before = head(&bench.host);
        let check = |at: u64| {
            bench
                .host
                .replace_schedule_explanation_for_test(latest(at, eligibility, code))
                .expect("the scheduler's latest plans");
            bench.clock.set_unix_ms(at);
            bench
                .host
                .check_idle_instances_on_latest_plans_for_test(Some(&identities()))
                .expect("the idle check");
        };
        let code = code.as_str();
        check(T0);
        bench.await_end(1);
        check(T0 + HOME_MS);
        if moved {
            bench.await_end(2);
        }
        assert_eq!(
            bench.outcomes(A, before),
            [rest_record()],
            "{code}: A rests where it is"
        );
        assert_eq!(bench.claims(B, before), usize::from(moved), "{code}");
        assert_eq!(
            bench.commands()[0].len(),
            usize::from(moved),
            "{code}: A stopped"
        );
        bench.close();
    }
}

// d5: by the time the device would be moved an application of none of its members is in front, or its
// home screen, or another member than the one the host holds there, or nothing it can tell: no
// application is stopped or started and nothing is sent. One record says which; what is in front is
// not known any more, so no later check moves or rests anything.
#[test]
fn here_d5_a_device_somebody_uses_is_left_alone() {
    let cases: [(Option<&'static str>, IdleHold, Option<&str>); 4] = [
        (Some(OUTSIDE), IdleHold::OutsideInFront, None),
        (Some(LAUNCHER), IdleHold::OutsideInFront, None),
        (Some(APP_C), IdleHold::OtherInFront, Some(C)),
        (None, IdleHold::FrontUnknown, None),
    ];
    for (front, word, member) in cases {
        let case = format!("{front:?} in front");
        let bench = Bench::start(&Setup::default());
        bench.shows(front);
        let before = head(&bench.host);
        bench.check_far(T0);
        bench.check_far(T0 + HOME_MS);
        bench.await_end(1);
        for at in [T0 + 2 * HOME_MS, T0 + 4 * HOME_MS] {
            bench.check_far(at);
        }
        bench.assert_untouched(&case);
        assert_eq!(
            bench.left(before),
            [(word.as_str().to_owned(), member.map(str::to_owned))],
            "{case}"
        );
        assert_eq!(bench.claims(B, before), 1, "{case}: asked once");
        assert_eq!(bench.front(), None, "{case}: not known any more");
        assert!(bench.set_aside(before).is_empty(), "{case}: no failure");
        assert!(bench.switch_failures(before).is_empty(), "{case}");
        assert!(
            !all_events(&bench.host).iter().any(|event| {
                event.sequence() > before && format!("{:?}", event.payload()).contains(OUTSIDE)
            }),
            "{case}: the application read is not recorded"
        );
        bench.close();
    }
}

// d6: B's startup package reaches no home: A is stopped, B was started, the front is down. The failed
// switch is recorded with its cause, one record sets the move aside for 10 minutes, and neither a
// cooldown nor a failed switch is counted. Up to the hold's end nothing moves, though the home screen
// shows; after it B is started from there, A not stopped again. The device's next work meanwhile
// switches as always: a run of C before the hold's end completes with C in front.
#[test]
fn here_d6_a_failed_move_is_set_aside_and_the_next_work_switches_as_always() {
    for work_comes in [false, true] {
        let bench = Bench::start(&Setup::default());
        screens(bench.state(B), vec![NO_PAGE]);
        let before = head(&bench.host);
        bench.check_far(T0);
        bench.check_far(T0 + HOME_MS);
        bench.await_end(1);
        assert_eq!(bench.commands(), [vec![STOP], vec![RESTART], Vec::new()]);
        assert_eq!(bench.switch_failures(before).len(), 1);
        let told = bench.set_aside(before);
        assert_eq!(told.len(), 1, "{told:?}");
        let (failures, until) = told[0];
        assert_eq!(failures, 1);
        assert_eq!(until, T0 + 2 * HOME_MS, "ten minutes from the failure");
        assert!(bench.outcomes(B, before).is_empty(), "nothing taken");
        assert_eq!(
            bench
                .host
                .idle_member_rest_for_test(B)
                .expect("the device's rest"),
            Some(MemberRest::Down)
        );
        bench.assert_no_switch_kept();

        bench.shows(Some(LAUNCHER));
        let held = head(&bench.host);
        if work_comes {
            let ran = bench.direct_run(C);
            assert_eq!(ran.state(), RuntimeReceiptState::Completed, "{ran:?}");
            assert_eq!(bench.front().as_deref(), Some(C));
            assert_eq!(bench.commands()[2], [RESTART], "C's own startup package");
            bench.close();
            continue;
        }
        let quiet_again = clock_now(&bench.clock);
        bench.check_far(quiet_again);
        bench.check_far(until);
        assert_eq!(bench.claims(B, held), 0, "held back up to the hold's end");
        screens(bench.state(B), vec![AWAY]);
        bench.check_far(until.max(quiet_again + HOME_MS) + 1);
        bench.await_end(2);
        assert_eq!(
            bench.commands(),
            [vec![STOP], vec![RESTART, RESTART], Vec::new()],
            "started from the home screen"
        );
        assert_eq!(bench.outcomes(B, held), [here_record()]);
        assert_eq!(bench.front().as_deref(), Some(B));
        assert!(bench.set_aside(held).is_empty());
        bench.close();
    }
}

// d7: under `device_state.screen_asleep` `wake` and `keyguard_insecure` `dismiss`. The screen went
// dark, or its keyguard shows, after the reading the move was decided on: the move sends nothing, no
// application is stopped, and A stays in front. It goes dark only after the move looked: A is stopped,
// and B's startup package ends at its start gate `device_asleep` with no wake key, no unlock, no hold
// and no command. The same package on the same dark handset, run by a person, wakes it.
#[test]
fn here_d7_the_move_wakes_and_unlocks_no_handset() {
    let start = || {
        Bench::start(&Setup {
            device_state: json!({"screen_asleep": "wake", "keyguard_insecure": "dismiss"}),
            ..Setup::default()
        })
    };
    let changes: [(&str, fn(&mut FakeHandsetState)); 2] = [
        ("dark", |state| state.screen = "Asleep"),
        ("on its keyguard", |state| state.keyguard_showing = true),
    ];
    for (case, change) in changes {
        let bench = start();
        bench.handset.script(change);
        let before = head(&bench.host);
        bench.check_far(T0);
        bench.check_far(T0 + HOME_MS);
        bench.await_end(1);
        bench.assert_untouched(case);
        assert_eq!(
            bench.left(before),
            [(IdleHold::HandsetUnready.as_str().to_owned(), None)],
            "{case}"
        );
        assert_eq!(bench.front().as_deref(), Some(A), "{case}");
        bench.close();
    }

    let bench = start();
    bench.handset.script(|state| {
        state.screen = "Asleep";
        state.awake_power_reads = 1;
    });
    let before = head(&bench.host);
    bench.check_far(T0);
    bench.check_far(T0 + HOME_MS);
    bench.await_end(1);
    assert_eq!(
        bench.commands(),
        [vec![STOP], Vec::new(), Vec::new()],
        "B's startup package ended at its start gate"
    );
    assert_eq!(
        bench.switch_failures(before),
        [DeviceStateCode::DeviceAsleep.as_str()]
    );
    assert_eq!(bench.set_aside(before).len(), 1);
    assert!(bench.handset.actions().is_empty(), "no wake, no unlock");
    assert_eq!(bench.inputs(), 0);
    for (alias, _) in MEMBERS {
        assert_eq!(
            bench
                .host
                .device_state_hold_for_test(bench.ids[alias])
                .expect("the device-state machine"),
            None,
            "{alias}: no hold"
        );
    }

    let ran = bench.direct_run(B);
    assert_eq!(ran.state(), RuntimeReceiptState::Completed, "{ran:?}");
    assert_eq!(bench.handset.actions(), [DeviceStateAction::Wake]);
    bench.close();
}

// d9: while the move holds the device, A's work waits behind B's claim, as behind a rest; once it is
// over nothing keeps A from its device.
#[test]
fn here_d9_work_that_comes_during_the_move_waits_for_it() {
    let bench = Bench::start(&Setup::default());
    let on_key = bench
        .host
        .device_group_hold_on_idle_rest_key_for_test(A)
        .expect("the hook on the move's key");
    bench.check_far(T0);
    bench.check_far(T0 + HOME_MS);
    bench.await_end(1);
    assert_eq!(
        on_key
            .recv_timeout(GATE_WAIT)
            .expect("A's hold read on the move's key"),
        Some(DeviceGroupHold {
            wait: DeviceGroupWait::Held,
            alias: B.to_owned(),
            task_id: None,
            holder_kind: Some(ClaimKind::EmulatorControl),
        })
    );
    assert_eq!(bench.front().as_deref(), Some(B), "the move went on");
    assert_eq!(
        bench
            .host
            .device_group_hold_for_test(A)
            .expect("A's hold after the move"),
        None
    );
    bench.close();
}

// k1: A's application was stopped between the check and the key, so the front is not what the move was
// decided on: the move is given up there: nothing is stopped, started or recorded, and no later check
// moves from a front that no move of its own left down.
#[test]
fn here_k1_a_front_that_changed_on_the_key_gives_the_move_up() {
    let bench = Bench::start(&Setup::default());
    bench
        .host
        .front_down_on_idle_rest_key_for_test(A)
        .expect("the stop meanwhile");
    let before = head(&bench.host);
    bench.check_far(T0);
    bench.check_far(T0 + HOME_MS);
    bench.await_end(1);
    bench.shows(Some(LAUNCHER));
    for at in [T0 + 2 * HOME_MS, T0 + 4 * HOME_MS] {
        bench.check_far(at);
    }
    bench.assert_untouched("a front that changed");
    assert_eq!(bench.claims(B, before), 1);
    assert!(bench.outcomes(B, before).is_empty());
    assert!(bench.left(before).is_empty());
    assert!(bench.set_aside(before).is_empty());
    bench.close();
}

// i1: an iOS handset names no application but the one it is asked of. A answers in front: the device
// is moved. A does not, whatever is there: nothing is stopped or started, `front_unknown`.
#[test]
fn here_i1_an_ios_handset_is_moved_only_from_a_member_that_answers_in_front() {
    for (front, moved) in [(Some(APP_A), true), (Some(OUTSIDE), false), (None, false)] {
        let case = format!("{front:?} in front");
        let bench = Bench::start(&Setup {
            ios: true,
            ..Setup::default()
        });
        bench.shows(front);
        let before = head(&bench.host);
        bench.check_far(T0);
        bench.check_far(T0 + HOME_MS);
        bench.await_end(1);
        if moved {
            assert_eq!(
                bench.commands(),
                [vec![STOP], vec![RESTART], Vec::new()],
                "{case}"
            );
            assert_eq!(bench.outcomes(B, before), [here_record()], "{case}");
        } else {
            bench.assert_untouched(&case);
            assert_eq!(
                bench.left(before),
                [(IdleHold::FrontUnknown.as_str().to_owned(), None)],
                "{case}"
            );
        }
        bench.close();
    }
}

// n1: without the key A rests once where it is and nothing else happens however long the device is
// idle: no claim of another member, no read of what is in front for one, no record. With it, and every
// member under `none`, the plans of all three are read as a rest's.
#[test]
fn here_n1_a_device_told_nothing_rests_as_before() {
    let bench = Bench::start(&Setup {
        actions: ["return_home"; 3],
        here: false,
        ..Setup::default()
    });
    // A move reads what is in front through the member it is for.
    let reads = || [B, C].map(|alias| bench.state(alias).foreground_reads.load(Ordering::Acquire));
    let read_before = reads();
    let before = head(&bench.host);
    for at in [T0, T0 + HOME_MS, T0 + 3 * HOME_MS, T0 + 5 * HOME_MS] {
        bench.check_far(at);
        bench.await_end(1);
    }
    assert_eq!(bench.outcomes(A, before), [rest_record()]);
    assert!(admitted(&bench.host, before, RETURN_HOME));
    for alias in [B, C] {
        assert_eq!(bench.claims(alias, before), 0, "{alias}");
        assert!(bench.outcomes(alias, before).is_empty(), "{alias}");
    }
    assert_eq!(bench.claims(A, before), 1);
    assert!(plans::told(&bench.host, before).is_empty());
    assert_eq!(bench.commands(), NO_COMMAND);
    assert_eq!(reads(), read_before, "nobody asks what is in front");
    assert_eq!(bench.front().as_deref(), Some(A));
    bench.close();

    for here in [false, true] {
        let bench = Bench::start(&Setup {
            actions: ["none"; 3],
            here,
            ..Setup::default()
        });
        let resters = bench
            .host
            .idle_policy_inputs_for_test()
            .expect("what the idle side hands a cycle")
            .resters;
        assert_eq!(resters.len(), if here { 3 } else { 0 }, "{resters:?}");
        bench.close();
    }
}
