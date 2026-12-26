// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #526 rest quiet (0.12.189; the coordinator's ruling of 12-26;
//! `contracts/runtime-config.md`, "The `idle` section"; `contracts/device-group.md`, "The member in
//! front"): two records of a withheld rest that said nothing worth reading are no longer made, and
//! nothing of whether anything rests changes. A device of several whose front the Runtime left down
//! (a switch that failed after its stops, the ladder's application restart that failed, the stop at
//! a maintenance page, a stop) has nothing to rest; one whose front is not known, as after a start
//! of the Runtime, still says `front_unknown`. A task or a reading due while work of the device is
//! selected, whose dispatch takes the device next, says `task_due` or `reading_due` only once the
//! device has stayed free so for `idle.return_home_min_gap_ms`.
//!
//! - The planner: a task due beside a selection is not said, does not count as the word said last,
//!   and is said once it has lasted for the threshold or once nothing is selected (p1); a front left
//!   down takes no step and says nothing on any plan, and the member in front rests again (p2); a
//!   selection its admission refuses each time is said after the threshold too, and nothing after it
//!   for as long as that lasts (p3); once nothing was selected meanwhile, the same is said again, a
//!   task's and a reading's (p4).
//! - Through a host of two members A and B of one device, A bound to a running emulator under
//!   `return_home` and B under `none`, by real switches, starts, stops, a ladder's drill and runs: a
//!   switch whose startup package fails (h1), the ladder's application restart whose startup package
//!   fails (h2), or whose own start command fails (h14), a run that meets a maintenance page (h3):
//!   nothing rests, nothing is recorded; once a member is in front again it rests (h1, h2). A
//!   restart after such a switch: `front_unknown` (h4). Which failures leave the front down and
//!   which leave it not known (h5); a front down is not known again after a pause (h12) and after a
//!   switch refused once it had read what is in front (h13).
//! - Through the device group of `gate_526_a3a`: a front down by the time a rest holds its key gives
//!   the rest up (h6). On the scheduler's latest plans as `gate_526_rest_undispatchable` puts them:
//!   the task that comes due as the device is taken adds no record, also beside another member's
//!   (h7), and neither does a reading (h10); a task due that nothing was selected beside is recorded
//!   at once with its code (h8); a selection never dispatched is recorded after the threshold, a
//!   task's (h9) and a reading's (h11).
//!
//! The lease sweep's own idle check is spent before a test checks. Every wait returns as soon as
//! what it waits for has happened; `GATE_WAIT` only bounds a broken run. Nothing reads a clock but
//! the manual one; neutral names only.

use super::gate_369_s6c::{GATE_WAIT, claims_after, head, instance_scope, pause, resume, send};
use super::gate_373_nav3a::{AWAY, MENU, RETURN_HOME, screens};
use super::gate_373_nav6::{Overlay, RED, away_to_home, clock_now, frame, script};
use super::gate_526_a3a as group;
use super::gate_526_rest::startup_package;
use super::gate_526_rest_undispatchable as plans;
use super::gate_idle2_auto_host::{admitted, idle_outcomes, packs, rest_record};
use super::gate_maint_hold::maintenance_root;
use super::instance_workers::{all_events, ladder_finished, rung_outcomes, wait_until};
use super::*;
use crate::codes::{HostCode, IdleHold};
use crate::idle_action::{IdlePlan, IdlePlanner, IdleStep, IdleView, MemberRest};
use actingcommand_contract::{
    ConfigParameter, ConfigParameterSource, FactScalar, InstanceStuckRecovery, RecoveryDrillMode,
    RecoveryRung, RecoveryRungOutcome, RuntimeConfigManifest, SchedulingPauseMode,
    SchedulingPauseReason, SchedulingPauseScope,
};
use actingcommand_policy::{
    EligibilityState, FACT_REFRESH_TASK_ID, PolicyCode, SchedulingDecisionState, TaskDecision,
};
use actingcommand_runtime_config::{
    DefaultsFile, IdleAction, IdleConfig, annotate_settable, instance_key, mechanism_rows,
    render_parameters,
};
use serde_json::json;

const NODE: &str = "node-a";
/// The two members' aliases and applications, and the group's name.
const A: &str = "quiet.member.a";
const B: &str = "quiet.member.b";
const APP_A: &str = "neutral.member.a";
const APP_B: &str = "neutral.member.b";
const GROUP: &str = "device.quiet";
/// The manual clock's first Unix reading.
const T0: u64 = 1_800_000_000_000;
const MINUTE_MS: u64 = 60_000;
/// A day, the longest gap the scheduler plans.
const DAY_MS: u64 = 24 * 60 * MINUTE_MS;
/// `idle.return_home_min_gap_ms`'s default.
const HOME_MS: u64 = 10 * MINUTE_MS;
/// A next task closer than the rest's threshold.
const NEAR_MS: u64 = 5 * MINUTE_MS;
/// The response deadline of every direct run, and of the startup package.
const RUN_DEADLINE_MS: u64 = 600_000;
const STARTUP_DEADLINE_MS: u64 = 60_000;
/// A first pixel that shows no page of the startup package.
const NO_PAGE: [u8; 3] = [1, 2, 3];
const MAINTENANCE: &str = "contained_task_maintenance";

/// The decisions of an evaluation at a time.
type DecisionsAt = fn(u64) -> Vec<TaskDecision>;
/// The plan of an evaluation at a time.
type PlanAt = fn(u64) -> IdlePlan;

/// A plan evaluated at `at`: no task due, the next one at `next`.
const fn idle_plan(at: u64, next: u64) -> IdlePlan {
    IdlePlan {
        evaluated_at_unix_ms: at,
        due_now: false,
        next_wake_unix_ms: Some(next),
        reading_due_unix_ms: None,
    }
}

/// A plan evaluated at `at` with a task due.
const fn due_plan(at: u64) -> IdlePlan {
    IdlePlan {
        evaluated_at_unix_ms: at,
        due_now: true,
        next_wake_unix_ms: None,
        reading_due_unix_ms: None,
    }
}

/// A plan evaluated at `at` with a reading due and no task.
const fn due_reading_plan(at: u64) -> IdlePlan {
    IdlePlan {
        evaluated_at_unix_ms: at,
        due_now: false,
        next_wake_unix_ms: None,
        reading_due_unix_ms: Some(at),
    }
}

// ---- The planner.

/// `return_home` with the default threshold and the defaults otherwise.
const fn return_home() -> IdleConfig {
    IdleConfig {
        action: IdleAction::ReturnHome(HOME_MS),
        min_gap_ms: 30 * MINUTE_MS,
        close_app_wake_lead_ms: NEAR_MS,
        stop_emulator_wake_lead_ms: NEAR_MS,
    }
}

/// An emulator's instance in no one's use, its emulator running, that every action can bring back.
fn free() -> IdleView {
    IdleView {
        emulator_on: true,
        app_wakeable: true,
        emulator_wakeable: true,
        ..IdleView::default()
    }
}

/// [`free`] as work of it is selected.
fn selected() -> IdleView {
    IdleView {
        work_selected: true,
        ..free()
    }
}

/// [`selected`] once the selection's admission refused it: its dispatch, opened since, is not
/// counted by the plan until the next evaluation.
fn refused() -> IdleView {
    IdleView {
        run_uncounted: true,
        ..selected()
    }
}

// p1: free for the threshold with the next task near, said once; a task due beside a selection is
// not said, and the near task after it is the word said last, so not said again; a selection that
// lasts for the threshold is said, once; and a task due with nothing selected at once.
#[test]
fn quiet_p1_a_task_due_beside_a_selection_is_said_only_once_it_has_lasted() {
    let config = return_home();
    let mut planner = IdlePlanner::default();
    let mut said = |at: u64, plan: IdlePlan, work_selected: bool| {
        let view = IdleView {
            work_selected,
            ..free()
        };
        assert_eq!(
            planner.check(NODE, &config, view, Some(plan), at),
            None,
            "nothing rests at {at}"
        );
        planner.take_rest_withheld(NODE).map(|told| told.hold)
    };
    let near = |at: u64| idle_plan(at, at + NEAR_MS);

    assert_eq!(said(T0, near(T0), false), None);
    let at = T0 + HOME_MS;
    assert_eq!(said(at, near(at), false), Some(IdleHold::NextWorkClose));
    let at = at + MINUTE_MS;
    assert_eq!(said(at, due_plan(at), true), None, "about to be dispatched");
    let at = at + MINUTE_MS;
    assert_eq!(said(at, near(at), false), None, "still the word said last");

    let selected = at + MINUTE_MS;
    for at in [selected, selected + MINUTE_MS, selected + HOME_MS - 1] {
        assert_eq!(said(at, due_plan(at), true), None, "selected, at {at}");
    }
    let at = selected + HOME_MS;
    assert_eq!(
        said(at, due_plan(at), true),
        Some(IdleHold::TaskDue),
        "selected for the threshold and never dispatched"
    );
    let at = at + MINUTE_MS;
    assert_eq!(said(at, due_plan(at), true), None, "the same word");

    let at = at + MINUTE_MS;
    assert_eq!(said(at, near(at), false), Some(IdleHold::NextWorkClose));
    let at = at + MINUTE_MS;
    assert_eq!(
        said(at, due_plan(at), false),
        Some(IdleHold::TaskDue),
        "nothing selected: at once"
    );
}

// p2: on a front left down no plan takes a step or says a word, however long; the member in front
// again rests.
#[test]
fn quiet_p2_a_front_left_down_takes_no_step_and_says_nothing() {
    let config = return_home();
    let down = IdleView {
        member: Some(MemberRest::Down),
        ..free()
    };
    let far = idle_plan(T0, T0 + 30 * DAY_MS);
    for plan in [
        None,
        Some(far),
        Some(idle_plan(T0, T0 + NEAR_MS)),
        Some(due_plan(T0)),
    ] {
        let mut planner = IdlePlanner::default();
        for at in [T0, T0 + HOME_MS, T0 + 3 * HOME_MS] {
            assert_eq!(
                planner.check(NODE, &config, down, plan, at),
                None,
                "{plan:?} at {at}"
            );
            assert_eq!(planner.take_rest_withheld(NODE), None, "{plan:?} at {at}");
        }
        assert!(!planner.rested(NODE), "{plan:?}: the stretch kept");
    }
    let mut planner = IdlePlanner::default();
    assert_eq!(planner.check(NODE, &config, down, Some(far), T0), None);
    let at = T0 + MINUTE_MS;
    let in_front = IdleView {
        member: Some(MemberRest::InFront),
        ..free()
    };
    assert_eq!(
        planner.check(NODE, &config, in_front, Some(far), at),
        Some(IdleStep::Rest {
            next_due_unix_ms: Some(T0 + 30 * DAY_MS),
            within_ms: HOME_MS,
        })
    );
}

// p3: every evaluation selects the task and its admission refuses it, which leaves the plan not
// counting that dispatch until the next evaluation: the check a second later reads it so, and one
// after it a plan older than the work before the stretch. Neither says that nothing is selected, so
// the time since the first selection runs on, and once it reaches the threshold the task is said.
// The refusals and the selections that go on for the threshold after it add nothing: `task_due` is
// the only word of the whole stretch.
#[test]
fn quiet_p3_a_selection_its_admission_refuses_each_time_is_said_after_the_threshold() {
    let config = return_home();
    let mut planner = IdlePlanner::default();
    let in_use = IdleView {
        leased: true,
        ..free()
    };
    let work_ended = T0 - 1;
    assert_eq!(
        planner.check(NODE, &config, in_use, None, work_ended),
        None,
        "work on the instance"
    );
    let mut said = |at: u64, plan: IdlePlan, view: IdleView| {
        assert_eq!(
            planner.check(NODE, &config, view, Some(plan), at),
            None,
            "nothing rests at {at}"
        );
        planner.take_rest_withheld(NODE).map(|told| told.hold)
    };

    let threshold = HOME_MS / MINUTE_MS;
    for minute in 0..=2 * threshold {
        let at = T0 + minute * MINUTE_MS;
        assert_eq!(
            said(at, due_plan(at), selected()),
            (minute == threshold).then_some(IdleHold::TaskDue),
            "selected at {at}: said once it has been for the threshold"
        );
        assert_eq!(
            said(at + 1_000, due_plan(at), refused()),
            None,
            "refused at {at}"
        );
        assert_eq!(
            said(at + 2_000, due_plan(work_ended - 1), free()),
            None,
            "a plan older than the last work, at {at}"
        );
    }
}

// p4: a selection refused each time as in p3, said once it has lasted for the threshold; then an
// evaluation counts every run and selects nothing, its next task near, which starts the time anew;
// then the same again. The instance has long been free by then, so the second time the first refusal
// is said too, and after the threshold the due word once more: neither is kept quiet for good. So
// for a task and for a reading.
#[test]
fn quiet_p4_a_selection_refused_for_the_threshold_anew_is_said_again() {
    let shapes: [(IdleHold, PlanAt); 2] = [
        (IdleHold::TaskDue, due_plan),
        (IdleHold::ReadingDue, due_reading_plan),
    ];
    let config = return_home();
    // The selections of a round last for the threshold and two minutes more.
    let cleared = HOME_MS + 3 * MINUTE_MS;
    let again = T0 + cleared + MINUTE_MS;
    for (word, due) in shapes {
        let mut planner = IdlePlanner::default();
        let mut told = Vec::new();
        let mut check = |at: u64, plan: IdlePlan, view: IdleView| {
            assert_eq!(
                planner.check(NODE, &config, view, Some(plan), at),
                None,
                "{word:?}: nothing rests at {at}"
            );
            if let Some(withheld) = planner.take_rest_withheld(NODE) {
                told.push((at, withheld.hold));
            }
        };
        for began in [T0, again] {
            for minute in 0..cleared / MINUTE_MS {
                let at = began + minute * MINUTE_MS;
                check(at, due(at), selected());
                check(at + 1_000, due(at), refused());
            }
            let at = began + cleared;
            check(at, idle_plan(at, at + NEAR_MS), free());
        }
        assert_eq!(
            told,
            [
                (T0 + HOME_MS, word),
                (T0 + cleared, IdleHold::NextWorkClose),
                (again + 1_000, IdleHold::RunUncounted),
                (again + HOME_MS, word),
                (again + cleared, IdleHold::NextWorkClose),
            ],
            "{word:?}: once each time"
        );
    }
}

// ---- The host.

/// The standard-pack root a host of the fixture is started with.
#[derive(Clone, Copy)]
enum Packs {
    None,
    /// The neutral game declares its server's return-home package.
    ReturnHome,
    /// The neutral game's `notice` is a maintenance page.
    Maintenance,
}

/// The configuration in effect: the `idle` section's keys as the assembly renders them from the
/// shipped defaults file, and each member's own `idle.action`.
fn manifest(actions: [(InstanceId, &str); 2]) -> RuntimeConfigManifest {
    let (_, defaults) = DefaultsFile::shipped().expect("the shipped defaults file parses");
    let section = actingcommand_runtime_config::idle::SECTION;
    let mut parameters =
        render_parameters(&mechanism_rows(), &[], &defaults, &json!({}), &|_| None)
            .expect("every key resolves")
            .into_iter()
            .filter(|row| row.key.split('.').next() == Some(section))
            .collect::<Vec<_>>();
    for (member, action) in actions {
        parameters.push(ConfigParameter {
            key: instance_key(
                &crate::failure_identity::identifier_text(&member),
                actingcommand_runtime_config::idle::ACTION,
            ),
            value: FactScalar::String(action.to_owned()),
            source: ConfigParameterSource::Explicit,
            settable: false,
        });
    }
    annotate_settable(&mut parameters).expect("every key is in the key table");
    RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters,
    }
}

/// Everything a host of the fixture is started from, kept so a restart starts the same one.
struct Parts {
    clock: Arc<ManualRuntimeClock>,
    ids: BTreeMap<&'static str, InstanceId>,
    states: BTreeMap<&'static str, Arc<FakeState>>,
    startup: PathBuf,
    packs: Option<PathBuf>,
    /// Whether the members' stuck recovery is on, as by default (h2's drill).
    ladders: bool,
    root: TempDir,
}

impl Parts {
    /// A host of A and B, one device group of several, each with its own application and the
    /// neutral startup package, A under `return_home` and B under `none`.
    fn start_host(&self) -> RuntimeHost {
        // A, bound to its emulator, is prepared by the start: its first frame takes the clock's
        // millisecond, as a real open takes time (`gate_ord1c`'s fix round 3).
        let clock = Arc::clone(&self.clock);
        *self.states[A].capture_hook.lock().expect("capture hook") =
            Some(Box::new(move || clock.advance(1)));
        let startup = ContainedTaskRequest::new(self.startup.to_string_lossy().into_owned())
            .and_then(|request| request.with_response_deadline_ms(STARTUP_DEADLINE_MS))
            .expect("startup package request");
        let (a, b) = (self.ids[A], self.ids[B]);
        let device = a.min(b);
        let mut host_config = config(&self.root)
            .with_runtime_clock(self.clock.clone())
            .with_startup_packages(BTreeMap::from([
                (A.to_owned(), startup.clone()),
                (B.to_owned(), startup),
            ]))
            .with_standard_packs_root(self.packs.clone())
            .with_config_manifest(manifest([(a, "return_home"), (b, "none")]))
            .with_device_keys(BTreeMap::from([(a, device), (b, device)]))
            .with_device_group_names(BTreeMap::from([
                (A.to_owned(), GROUP.to_owned()),
                (B.to_owned(), GROUP.to_owned()),
            ]));
        if !self.ladders {
            let off = InstanceStuckRecovery {
                enabled: false,
                cooldown_secs: 600,
            };
            host_config = host_config
                .with_stuck_recovery(BTreeMap::from([(A.to_owned(), off), (B.to_owned(), off)]));
        }
        RuntimeHost::start(
            host_config,
            Arc::new(FakeProvider::from_entries([A, B].map(|alias| {
                (
                    alias.to_owned(),
                    self.ids[alias],
                    Arc::clone(&self.states[alias]),
                )
            }))),
        )
        .expect("start the group's host")
    }
}

/// A started host of the fixture, and its parts.
struct Bench {
    host: RuntimeHost,
    parts: Parts,
}

impl Bench {
    /// The fixture with the root `packs` and, with `ladders`, the members' stuck recovery on.
    fn start(root_packs: Packs, ladders: bool) -> Self {
        let root = TempDir::new().expect("tempdir");
        let states = [(A, APP_A), (B, APP_B)]
            .into_iter()
            .map(|(alias, application)| {
                let state = Arc::new(FakeState::default());
                state.observed_open.store(true, Ordering::Release);
                state.physical_task_geometry.store(true, Ordering::Release);
                // A alone is emulator-controlled, from the start, so it registers with its emulator
                // running and the idle check acts on it; B's ladder has no emulator to restart.
                state.emulator_control.store(alias == A, Ordering::Release);
                *state.application_id.lock().expect("fake application id") =
                    Some(application.to_owned());
                screens(&state, vec![AWAY, MENU]);
                (alias, state)
            })
            .collect::<BTreeMap<_, _>>();
        let parts = Parts {
            clock: Arc::new(ManualRuntimeClock::new(T0, 0)),
            ids: BTreeMap::from([(A, instance_id()), (B, instance_id())]),
            states,
            startup: startup_package(&root),
            packs: match root_packs {
                Packs::None => None,
                Packs::ReturnHome => Some(packs(root.path(), true)),
                Packs::Maintenance => Some(maintenance_root(root.path()).root),
            },
            ladders,
            root,
        };
        Self {
            host: parts.start_host(),
            parts,
        }
    }

    /// The same host closed and started again on the same root, devices and clock.
    fn restart(self) -> Self {
        let Self { host, parts } = self;
        host.close().expect("close the group's host");
        Self {
            host: parts.start_host(),
            parts,
        }
    }

    fn state(&self, alias: &str) -> &FakeState {
        &self.parts.states[alias]
    }

    /// An `ApplicationLifecycle` `action` of `alias`, on `connection`.
    fn lifecycle(
        &self,
        alias: &str,
        action: ApplicationLifecycleAction,
        connection: u64,
    ) -> RuntimeReceipt {
        let ids = IdentifierIssuer::new().expect("identifier issuer");
        send(
            &self.host,
            RuntimeOperation::ApplicationLifecycle {
                instance_alias: alias.to_owned(),
                holder_id: *ids.mint_holder_id().expect("holder").transport(),
                action,
            },
            connection,
        )
    }

    /// A launch of `alias`, which its switch leaves in front of the device.
    fn launch(&self, alias: &str, connection: u64) {
        let launched = self.lifecycle(alias, ApplicationLifecycleAction::Launch, connection);
        assert_eq!(
            launched.state(),
            RuntimeReceiptState::Completed,
            "{launched:?}"
        );
        assert_eq!(
            self.member_rest(alias),
            Some(MemberRest::InFront),
            "{alias} in front"
        );
    }

    /// A stop of `alias`, in front of the device, which leaves the front down.
    fn stop(&self, alias: &str, connection: u64) {
        let stopped = self.lifecycle(alias, ApplicationLifecycleAction::Stop, connection);
        assert_eq!(
            stopped.state(),
            RuntimeReceiptState::Completed,
            "{stopped:?}"
        );
        self.assert_front_down("a stop");
    }

    /// A direct run of the package at `path` on `alias`, on `connection`.
    fn direct_run(&self, alias: &str, path: &Path, connection: u64) -> RuntimeReceipt {
        let ids = IdentifierIssuer::new().expect("identifier issuer");
        send(
            &self.host,
            RuntimeOperation::run_contained_task(
                alias,
                ids.mint_holder_id().expect("holder"),
                ContainedTaskRequest::new(path.to_string_lossy().into_owned())
                    .and_then(|request| request.with_response_deadline_ms(RUN_DEADLINE_MS))
                    .expect("the run's request"),
            ),
            connection,
        )
    }

    /// The application commands that reached `alias`'s device.
    fn actions(&self, alias: &str) -> Vec<ApplicationLifecycleAction> {
        self.state(alias)
            .application_actions
            .lock()
            .expect("fake application actions")
            .clone()
    }

    /// `alias`'s next foreground read fails, as a transient ADB failure.
    fn fail_next_front_read(&self, alias: &str) {
        *self
            .state(alias)
            .foreground_error_once
            .lock()
            .expect("one-shot foreground error") =
            Some(DeviceError::transient("fixture foreground query failed"));
    }

    /// `alias`'s next application command fails, as a transient ADB failure.
    fn fail_next_command(&self, alias: &str) {
        *self
            .state(alias)
            .application_error
            .lock()
            .expect("one-shot application error") =
            Some(DeviceError::transient("fixture application command failed"));
    }

    /// `alias`'s next application command succeeds and the one after it fails, as a transient ADB
    /// failure.
    fn fail_command_after_next(&self, alias: &str) {
        let state = self.state(alias);
        let sent = state.application_count.load(Ordering::Acquire);
        state.fail_application_on.store(sent + 2, Ordering::Release);
    }

    /// `alias`'s device answers `application` in front from now on.
    fn show_in_front(&self, alias: &str, application: &'static str) {
        *self
            .state(alias)
            .foreground_script
            .lock()
            .expect("foreground script") = Some(Arc::new(move |_: usize, _: usize| {
            Some(application.to_owned())
        }));
    }

    /// A device drill of B's ladder, asked on `connection`, to its end and its key's release: the
    /// application restart fails, and B has no emulator to restart.
    fn drill_b(&self, connection: u64) {
        let receipt = send(
            &self.host,
            RuntimeOperation::DrillRecoveryLadder {
                instance_alias: B.to_owned(),
                mode: RecoveryDrillMode::Device,
            },
            connection,
        );
        assert_eq!(
            receipt.state(),
            RuntimeReceiptState::Completed,
            "{receipt:?}"
        );
        wait_until("the drill's end and its release", || {
            ladder_finished(&all_events(&self.host)).is_some()
                && self
                    .host
                    .instance_claims_for_test(B)
                    .expect("B's claims")
                    .0
                    .is_none()
        });
        let rungs = rung_outcomes(&all_events(&self.host));
        for (rung, result) in [
            (
                RecoveryRung::ApplicationRestart,
                RecoveryRungOutcome::Failed,
            ),
            (RecoveryRung::EmulatorRestart, RecoveryRungOutcome::Skipped),
        ] {
            assert!(
                rungs
                    .iter()
                    .any(|(finished, outcome, _)| *finished == rung && *outcome == result),
                "{rung:?} {result:?}: {rungs:?}"
            );
        }
    }

    /// Whether the device's rest is `alias`'s own now, as the idle check reads it.
    fn member_rest(&self, alias: &str) -> Option<MemberRest> {
        self.host
            .idle_member_rest_for_test(alias)
            .expect("the device's rest")
    }

    /// The device's front is not known: the word withholds the rest from both members.
    fn assert_front_unknown(&self, case: &str) {
        for alias in [A, B] {
            assert_eq!(
                self.host
                    .idle_member_held_for_test(alias)
                    .expect("what withholds the device's rest"),
                Some((IdleHold::FrontUnknown, None)),
                "{case}: {alias}"
            );
        }
    }

    /// The device's front is down, and no member is in front of it for the order within the device.
    fn assert_front_down(&self, case: &str) {
        for alias in [A, B] {
            assert_eq!(
                self.member_rest(alias),
                Some(MemberRest::Down),
                "{case}: {alias}"
            );
            assert_eq!(
                self.host
                    .device_front_for_test(alias)
                    .expect("the member in front"),
                None,
                "{case}: {alias}"
            );
        }
    }

    /// A's switch before a direct run of it fails at its startup package: A, in front as the host
    /// holds it, is not as its device answers, so B is stopped and A's startup package starts A's
    /// application, which then shows no page the package knows.
    fn fail_switch_of_a(&self, connection: u64) {
        screens(self.state(A), vec![NO_PAGE]);
        let before = self.state(A).application_count.load(Ordering::Acquire);
        *self
            .state(A)
            .foreground_script
            .lock()
            .expect("foreground script") = Some(Arc::new(move |_: usize, commands: usize| {
            let front = if commands == before { APP_B } else { APP_A };
            Some(front.to_owned())
        }));
        let failed = self.direct_run(A, &self.parts.startup, connection);
        assert_eq!(failed.state(), RuntimeReceiptState::Failed, "{failed:?}");
        assert_eq!(
            failed.outcome().code().as_str(),
            HostCode::ApplicationSwitchFailed.as_str(),
            "{failed:?}"
        );
        assert_eq!(
            self.actions(B).last(),
            Some(&ApplicationLifecycleAction::Stop),
            "the switch stopped B"
        );
        assert_eq!(
            self.actions(A).last(),
            Some(&ApplicationLifecycleAction::Restart),
            "the switch's startup package started A"
        );
    }

    /// A shows the startup package's home, then, after its next input, the return-home package's.
    fn mend_a(&self) {
        let before = self.state(A).input_count.load(Ordering::Acquire);
        script(self.state(A), move |_, inputs| {
            vec![(0, if inputs == before { AWAY } else { MENU })]
        });
    }

    /// One idle check at `at`, a day to each member's next task, both members' policy identity the
    /// neutral game and server; the lease sweep's own check spent first.
    fn check(&self, at: u64) {
        self.host
            .spend_idle_sweep_for_test()
            .expect("the sweep's idle check spent");
        self.parts.clock.set_unix_ms(at);
        self.host
            .check_idle_instances_with_identities_for_test(
                &far_plans([A, B], at),
                &identities([A, B]),
            )
            .expect("the idle check");
    }

    /// Three idle checks from a minute on, the later two once the device has been free for the
    /// threshold.
    fn check_past_the_threshold(&self) {
        let first = clock_now(&self.parts.clock) + MINUTE_MS;
        for at in [first, first + HOME_MS, first + 2 * HOME_MS] {
            self.check(at);
        }
    }

    /// After `before`: no rest taken or recorded on either member, and no rest withheld recorded.
    fn assert_quiet(&self, before: u64) {
        for alias in [A, B] {
            assert!(
                idle_outcomes(&self.host, self.parts.ids[alias], before).is_empty(),
                "{alias}: no idle record"
            );
            assert!(
                !self
                    .host
                    .idle_rested_for_test(alias)
                    .expect("the idle planner"),
                "{alias}: no rest"
            );
        }
        let told = plans::told(&self.host, before);
        assert!(told.is_empty(), "nothing said: {told:?}");
    }

    /// Idle checks past the threshold rest nothing on A and make one record: `front_unknown`, under
    /// A, the one member whose action rests it, naming no member.
    fn assert_front_unknown_told(&self) {
        let before = head(&self.host);
        self.check_past_the_threshold();
        assert_eq!(
            plans::told(&self.host, before),
            [plans::Told {
                instance: Some(self.parts.ids[A]),
                hold: Some(IdleHold::FrontUnknown.as_str().to_owned()),
                member: None,
                task_id: None,
                gate: None,
            }]
        );
        assert!(
            claims_after(&self.host, self.parts.ids[A], before).is_empty(),
            "no rest"
        );
    }

    /// The next check rests A once: one claim of A, ended.
    fn assert_a_rests(&self) {
        let before = head(&self.host);
        self.check(clock_now(&self.parts.clock) + MINUTE_MS);
        assert_eq!(
            self.host.await_idle_action_ends_for_test(1, GATE_WAIT),
            Some(1),
            "A's rest ended"
        );
        assert_eq!(
            claims_after(&self.host, self.parts.ids[A], before).len(),
            1,
            "A's rest's claim"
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

/// Each of `aliases`' plan evaluated at `at`, its next task a day away.
fn far_plans(aliases: [&str; 2], at: u64) -> BTreeMap<String, IdlePlan> {
    aliases
        .map(|alias| (alias.to_owned(), idle_plan(at, at + DAY_MS)))
        .into_iter()
        .collect()
}

/// Each of `aliases`' policy identity: the neutral game and server.
fn identities(aliases: [&str; 2]) -> BTreeMap<String, (String, String)> {
    aliases
        .map(|alias| (alias.to_owned(), ("neutral".to_owned(), "test".to_owned())))
        .into_iter()
        .collect()
}

// h1: A in front; the switch before A's next run finds another application in front, stops B and
// starts A, whose startup package reaches no home: the front is down, though the package's restart
// had put A in front. Past the threshold nothing rests and nothing is recorded. Once A's screens are
// back and A is launched, A rests, by the return-home package its game declares.
#[test]
fn quiet_h1_a_failed_switch_leaves_nothing_to_rest_and_says_nothing() {
    let bench = Bench::start(Packs::ReturnHome, false);
    let start = head(&bench.host);
    bench.launch(A, 901);
    bench.fail_switch_of_a(902);
    bench.assert_front_down("a failed switch");
    bench.check_past_the_threshold();
    bench.assert_quiet(start);

    bench.mend_a();
    bench.launch(A, 903);
    bench.assert_a_rests();
    assert_eq!(
        idle_outcomes(&bench.host, bench.parts.ids[A], start),
        [rest_record()]
    );
    assert!(
        admitted(&bench.host, start, RETURN_HOME),
        "the rest ran the return-home package"
    );
    bench.close();
}

// h2: B in front, whose screens show no page: a drill of B's ladder restarts B's application, whose
// startup package reaches no home; no emulator to restart. The front is down: past the threshold
// nothing rests and nothing is recorded. Once A is launched, A rests.
#[test]
fn quiet_h2_a_failed_application_restart_leaves_nothing_to_rest_and_says_nothing() {
    let bench = Bench::start(Packs::None, true);
    let start = head(&bench.host);
    bench.launch(B, 911);
    screens(bench.state(B), vec![NO_PAGE]);
    bench.drill_b(912);
    bench.assert_front_down("a failed application restart");
    bench.check_past_the_threshold();
    bench.assert_quiet(start);

    bench.launch(A, 913);
    bench.assert_a_rests();
    bench.close();
}

// h3: a run of A, its own application in front, meets its game's maintenance page: the run ends with
// the code and A's application is stopped. The front is down: past the threshold nothing rests and
// nothing is recorded.
#[test]
fn quiet_h3_an_application_stopped_at_a_maintenance_page_says_nothing() {
    let bench = Bench::start(Packs::Maintenance, false);
    let start = head(&bench.host);
    script(bench.state(A), |_, _| frame(RED, Some(Overlay::Notice)));
    let package = bench.parts.root.path().join("run.zip");
    fs::write(&package, away_to_home()).expect("write the run package");
    let ended = bench.direct_run(A, &package, 921);
    assert_eq!(ended.outcome().code().as_str(), MAINTENANCE, "{ended:?}");
    assert_eq!(
        bench.actions(A),
        [ApplicationLifecycleAction::Stop],
        "the run stopped A's application"
    );
    bench.assert_front_down("a maintenance page");
    bench.check_past_the_threshold();
    bench.assert_quiet(start);
    bench.close();
}

// h4: a switch failed as in h1, then the Runtime starts again on the same devices: it has read no
// front, so past the threshold nothing rests and one record says `front_unknown`, under A, the one
// member whose action rests it, naming no member.
#[test]
fn quiet_h4_after_a_restart_the_front_is_unknown_again_and_says_so() {
    let bench = Bench::start(Packs::None, false);
    bench.launch(A, 931);
    bench.fail_switch_of_a(932);
    bench.assert_front_down("a failed switch");

    let bench = bench.restart();
    bench.assert_front_unknown("a start");
    bench.assert_front_unknown_told();
    bench.close();
}

// h5: what each failure leaves in front, no idle check run. A switch that failed at its foreground
// read stopped nothing, so what is in front is not known; so after a command on the member in front
// that failed, which need not have reached its application: a stop, a launch or a restart, the
// request's own or a run's step's. A stop that succeeded leaves the front down, and a switch that
// then fails at its foreground read, which says nothing of what is in front, leaves it so.
#[test]
fn quiet_h5_only_an_application_the_runtime_stopped_leaves_the_front_down() {
    let bench = Bench::start(Packs::None, false);
    let switch_failed = HostCode::ApplicationSwitchFailed.as_str();
    bench.assert_front_unknown("a start");
    bench.launch(A, 941);

    bench.fail_next_front_read(A);
    let failed = bench.lifecycle(A, ApplicationLifecycleAction::Launch, 942);
    assert_eq!(
        failed.outcome().code().as_str(),
        switch_failed,
        "{failed:?}"
    );
    bench.assert_front_unknown("a switch that failed at its foreground read");

    for (action, connection) in [
        (ApplicationLifecycleAction::Stop, 943),
        (ApplicationLifecycleAction::Launch, 945),
        (ApplicationLifecycleAction::Restart, 947),
    ] {
        bench.launch(A, connection);
        bench.fail_next_command(A);
        let failed = bench.lifecycle(A, action, connection + 1);
        assert_ne!(failed.state(), RuntimeReceiptState::Completed, "{failed:?}");
        assert_ne!(
            failed.outcome().code().as_str(),
            switch_failed,
            "the {action:?}'s own command failed: {failed:?}"
        );
        bench.assert_front_unknown(&format!("a {action:?} that failed"));
    }

    bench.launch(A, 949);
    screens(bench.state(A), vec![NO_PAGE]);
    bench.fail_next_command(A);
    let failed = bench.direct_run(A, &bench.parts.startup, 950);
    assert_ne!(failed.state(), RuntimeReceiptState::Completed, "{failed:?}");
    assert_ne!(
        failed.outcome().code().as_str(),
        switch_failed,
        "the switch passed and the step's restart failed: {failed:?}"
    );
    assert_eq!(
        bench.actions(A).last(),
        Some(&ApplicationLifecycleAction::Restart),
        "the run's step restarted A's application"
    );
    bench.assert_front_unknown("a run's step whose restart failed");

    bench.launch(A, 951);
    bench.stop(A, 952);
    bench.fail_next_front_read(A);
    let failed = bench.lifecycle(A, ApplicationLifecycleAction::Launch, 953);
    assert_eq!(
        failed.outcome().code().as_str(),
        switch_failed,
        "{failed:?}"
    );
    bench.assert_front_down("a switch that read nothing, on a front that was down");
    bench.close();
}

// h6: A, in front, is asked to rest; by the time the rest holds its key A's application was stopped
// and the front is down: the rest is given up there, as for a pause that came meanwhile: nothing
// runs or is recorded, and A's stretch goes on.
#[test]
fn quiet_h6_a_front_down_on_the_rests_key_gives_the_rest_up() {
    let device = group::both_resting_a_in_front(&[]);
    device
        .host
        .spend_idle_sweep_for_test()
        .expect("the sweep's idle check spent");
    device
        .host
        .front_down_on_idle_rest_key_for_test(group::A)
        .expect("the stop meanwhile");
    let before = head(&device.host);
    device
        .host
        .check_idle_instances_with_identities_for_test(
            &far_plans([group::A, group::B], group::NOW_UNIX_MS),
            &identities([group::A, group::B]),
        )
        .expect("the idle check");
    assert_eq!(
        device.host.await_idle_action_ends_for_test(1, GATE_WAIT),
        Some(1),
        "the rest's claim ended on its key"
    );
    assert_eq!(
        claims_after(&device.host, device.ids[group::A], before).len(),
        1,
        "A's rest's claim"
    );
    assert_eq!(
        device
            .host
            .idle_member_rest_for_test(group::A)
            .expect("the device's rest"),
        Some(MemberRest::Down)
    );
    assert!(
        idle_outcomes(&device.host, device.ids[group::A], before).is_empty(),
        "no rest recorded"
    );
    assert!(
        !admitted(&device.host, before, RETURN_HOME),
        "no return-home package run"
    );
    assert!(!device.rested(group::A), "A's stretch goes on");
    device.assert_took_nothing(group::B, before);
    device.close();
}

// h12: A stopped, the front down. A pause of A, of B or of everything leaves it down while it lasts;
// its end by a resume, which is also how a person hands the device back, leaves what is in front
// not known, since the person may have put an application there: past the threshold one record says
// so. So does the end of a tool's hold at its deadline. A member in front stays there through a
// pause.
#[test]
fn quiet_h12_the_end_of_a_pause_leaves_a_front_that_was_down_not_known() {
    let bench = Bench::start(Packs::None, false);
    let completed = |receipt: RuntimeReceipt| {
        assert_eq!(
            receipt.state(),
            RuntimeReceiptState::Completed,
            "{receipt:?}"
        );
    };
    bench.launch(A, 961);
    completed(pause(&bench.host, instance_scope(A), 962));
    completed(resume(&bench.host, instance_scope(A), 963));
    assert_eq!(
        bench.member_rest(A),
        Some(MemberRest::InFront),
        "a pause of the member in front"
    );

    for (scope, connection) in [
        (instance_scope(A), 964),
        (instance_scope(B), 968),
        (SchedulingPauseScope::Global, 972),
    ] {
        bench.launch(A, connection);
        bench.stop(A, connection + 1);
        completed(pause(&bench.host, scope.clone(), connection + 2));
        bench.assert_front_down(&format!("{scope:?} paused"));
        completed(resume(&bench.host, scope.clone(), connection + 3));
        bench.assert_front_unknown(&format!("{scope:?} resumed"));
    }
    bench.assert_front_unknown_told();

    bench.launch(A, 976);
    bench.stop(A, 977);
    let deadline = clock_now(&bench.parts.clock) + NEAR_MS;
    completed(send(
        &bench.host,
        RuntimeOperation::PauseScheduling {
            scope: instance_scope(A),
            pause_reason: SchedulingPauseReason::new("quiet_hold").expect("pause reason"),
            drain_timeout_ms: 5_000,
            pause_mode: SchedulingPauseMode::QuietOrLift,
            expires_at_unix_ms: Some(deadline),
        },
        978,
    ));
    bench.assert_front_down("a tool's hold");
    bench.parts.clock.set_unix_ms(deadline);
    bench
        .host
        .pause_expiry_tick_for_test()
        .expect("one tick of the lift at a deadline");
    // The lift is made on the key of its reconnect, which is let go once the reconnect is done.
    wait_until("the hold's end at its deadline and its reconnect's", || {
        bench.member_rest(A) != Some(MemberRest::Down)
            && bench
                .host
                .instance_claims_for_test(A)
                .expect("A's claims")
                .0
                .is_none()
    });
    bench.assert_front_unknown("a tool's hold ended at its deadline");
    bench.close();
}

// h13: a front down is not known again once a switch read what is in front and was then refused,
// whatever it read: B's launch reads A in front and A's stop fails; A's switch before a run reads B
// in front on a key with too little time left for its startup run, refused before any stop.
#[test]
fn quiet_h13_a_switch_refused_after_its_foreground_read_leaves_the_front_not_known() {
    let bench = Bench::start(Packs::None, false);
    let switch_failed = HostCode::ApplicationSwitchFailed.as_str();
    bench.launch(A, 981);
    bench.stop(A, 982);
    bench.show_in_front(B, APP_A);
    bench.fail_next_command(A);
    let failed = bench.lifecycle(B, ApplicationLifecycleAction::Launch, 983);
    assert_eq!(
        failed.outcome().code().as_str(),
        switch_failed,
        "{failed:?}"
    );
    assert_eq!(
        bench.actions(A),
        [
            ApplicationLifecycleAction::Launch,
            ApplicationLifecycleAction::Stop,
            ApplicationLifecycleAction::Stop,
        ],
        "the switch's stop of A reached its device"
    );
    bench.assert_front_unknown("a switch whose stop of the member in front failed");

    bench.launch(A, 984);
    bench.stop(A, 985);
    bench.show_in_front(A, APP_B);
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let connection = ConnectionId::new(986).expect("connection");
    let acquire = runtime_request(
        &ids,
        RuntimeOperation::acquire_lease(A, ids.mint_holder_id().expect("holder")),
    );
    let granted = bench
        .host
        .process_request_for_test(&acquire, connection)
        .expect("A's lease");
    let Some(RuntimeResult::LeaseGranted { token }) = granted.result() else {
        panic!("A's lease: {granted:?}");
    };
    let token = token.clone();
    let remaining = bench
        .host
        .key_remaining_ms_for_test(&token, connection)
        .expect("the key")
        .expect("A's token validates");
    let refused = bench
        .host
        .switch_application(&acquire, &token, connection, remaining)
        .expect("no Runtime failure")
        .expect_err("the key's time is short");
    assert_eq!(refused.code(), switch_failed, "{refused:?}");
    assert!(bench.actions(B).is_empty(), "refused before any stop");
    bench.assert_front_unknown("a switch refused for its key's time");
    let released = send(&bench.host, RuntimeOperation::ReleaseLease { token }, 986);
    assert_eq!(
        released.state(),
        RuntimeReceiptState::Completed,
        "{released:?}"
    );
    bench.close();
}

// h14: the drill of h2, but the rung's stop of B succeeds and the restart command of B's startup
// package fails, which alone would leave what is in front not known (h5). The rung had stopped B's
// application, so the front is down: past the threshold nothing rests and nothing is recorded.
#[test]
fn quiet_h14_a_failed_application_restart_leaves_the_front_down_when_its_start_command_failed() {
    let bench = Bench::start(Packs::None, true);
    let start = head(&bench.host);
    bench.launch(B, 991);
    bench.fail_command_after_next(B);
    bench.drill_b(992);
    assert_eq!(
        bench.actions(B),
        [
            ApplicationLifecycleAction::Launch,
            ApplicationLifecycleAction::Stop,
            ApplicationLifecycleAction::Restart,
        ],
        "the rung stopped B, and the restart that failed is its startup package's"
    );
    bench.assert_front_down("an application restart whose start command failed");
    bench.check_past_the_threshold();
    bench.assert_quiet(start);
    bench.close();
}

// ---- The scheduler's latest plans.

/// An evaluation at `at` decided `decisions`: the scheduler's latest plans now.
fn evaluated(device: &group::Device, at: u64, decisions: Vec<TaskDecision>) {
    device
        .host
        .replace_schedule_explanation_for_test(plans::latest(at, decisions))
        .expect("the scheduler's latest plans");
}

/// A's next task a day after `at`, B's five minutes after it.
fn near_b(at: u64) -> Vec<TaskDecision> {
    vec![
        plans::a_far(at),
        plans::decision(
            group::B,
            plans::TASK_B,
            SchedulingDecisionState::Blocked,
            EligibilityState::False,
            PolicyCode::TriggerFalse.code(),
            Some(at + NEAR_MS),
        ),
    ]
}

/// Neither member's task before a day after `at`, and B's reading selected.
fn reading_of_b_selected(at: u64) -> Vec<TaskDecision> {
    vec![
        plans::a_far(at),
        plans::decision(
            group::B,
            plans::TASK_B,
            SchedulingDecisionState::Blocked,
            EligibilityState::False,
            PolicyCode::TriggerFalse.code(),
            Some(at + DAY_MS),
        ),
        plans::selected(group::B, FACT_REFRESH_TASK_ID),
    ]
}

/// The record under A of a rest withheld by B's next task being near.
fn near_told(device: &group::Device) -> plans::Told {
    plans::Told::under_a(device, IdleHold::NextWorkClose, group::B, None, None)
}

/// The group, A in front, free for the threshold with B's next task near, which one record said;
/// the ledger's head before it, and the time B's task comes due.
fn told_near() -> (group::Device, u64, u64) {
    let began = group::NOW_UNIX_MS;
    let device = plans::group_on(plans::latest(began, near_b(began)));
    let before = head(&device.host);
    plans::check(&device, began);
    let at = began + HOME_MS;
    evaluated(&device, at, near_b(at));
    plans::check(&device, at);
    assert_eq!(plans::told(&device.host, before), [near_told(&device)]);
    (device, before, at + NEAR_MS)
}

// h7: B's task comes due and the evaluation selects work of the device: A's task with B's waiting
// behind it, B's own task, or A's reading with B's task waiting. The cycle's check and the sweep's
// while the dispatch is admitted add no record, and the run then holds the device (its admission
// guard), which ends the stretch.
#[test]
fn quiet_h7_a_task_that_comes_due_as_the_device_is_taken_adds_no_record() {
    let shapes: [DecisionsAt; 3] = [
        |_| {
            vec![
                plans::selected(group::A, plans::TASK_A),
                plans::waiting(
                    group::B,
                    plans::TASK_B,
                    PolicyCode::DeviceGroupWaiting.code(),
                ),
            ]
        },
        |at| vec![plans::a_far(at), plans::selected(group::B, plans::TASK_B)],
        |at| {
            vec![
                plans::a_far(at),
                plans::selected(group::A, FACT_REFRESH_TASK_ID),
                plans::waiting(
                    group::B,
                    plans::TASK_B,
                    PolicyCode::DeviceGroupWaiting.code(),
                ),
            ]
        },
    ];
    for (shape, decided) in shapes.into_iter().enumerate() {
        let (device, before, due) = told_near();
        evaluated(&device, due, decided(due));
        for after in [0, 1_000, 3_000] {
            plans::check(&device, due + after);
        }
        let admission = device
            .host
            .instance_admission_for_test(group::A)
            .expect("the device's admission guard");
        {
            let _run = admission.lock().expect("hold the device");
            plans::check(&device, due + 4_000);
        }
        assert_eq!(
            plans::told(&device.host, before),
            [near_told(&device)],
            "shape {shape}: no more than the near task"
        );
        device.assert_nothing_taken(before);
        device.close();
    }
}

// h8: B's task comes due and waits for the host's concurrent runs, nothing of the device selected:
// the check says so at once, naming B, its task and the code it waits with.
#[test]
fn quiet_h8_a_task_due_that_cannot_be_dispatched_is_recorded_at_once_with_its_code() {
    let deferred = PolicyCode::PolicyConcurrentRunsDeferred.code();
    let (device, before, due) = told_near();
    evaluated(
        &device,
        due,
        vec![
            plans::a_far(due),
            plans::waiting(group::B, plans::TASK_B, deferred),
        ],
    );
    plans::check(&device, due);
    assert_eq!(
        plans::told(&device.host, before),
        [
            near_told(&device),
            plans::Told::under_a(
                &device,
                IdleHold::TaskDue,
                group::B,
                Some(plans::TASK_B),
                Some(deferred)
            ),
        ]
    );
    device.assert_nothing_taken(before);
    device.close();
}

// h9: every evaluation from B's time on selects B's task and none dispatches it: nothing is said
// until the device has stayed free so for the threshold, then one record names B and its task, with
// no code, since a selected task waits with none.
#[test]
fn quiet_h9_a_task_selected_and_never_dispatched_is_recorded_after_the_threshold() {
    let (device, before, due) = told_near();
    let check_selected = |at: u64| {
        evaluated(
            &device,
            at,
            vec![plans::a_far(at), plans::selected(group::B, plans::TASK_B)],
        );
        plans::check(&device, at);
    };
    for after in [0, MINUTE_MS, HOME_MS - 1] {
        check_selected(due + after);
    }
    assert_eq!(plans::told(&device.host, before), [near_told(&device)]);
    check_selected(due + HOME_MS);
    assert_eq!(
        plans::told(&device.host, before),
        [
            near_told(&device),
            plans::Told::under_a(
                &device,
                IdleHold::TaskDue,
                group::B,
                Some(plans::TASK_B),
                None
            ),
        ]
    );
    device.assert_nothing_taken(before);
    device.close();
}

// h10: as h7, with B's reading alone selected and no task of either member due: the cycle's check
// and the sweep's while the dispatch is admitted add no `reading_due`, and the run then holds the
// device.
#[test]
fn quiet_h10_a_reading_that_comes_due_as_the_device_is_taken_adds_no_record() {
    let (device, before, due) = told_near();
    evaluated(&device, due, reading_of_b_selected(due));
    for after in [0, 1_000, 3_000] {
        plans::check(&device, due + after);
    }
    let admission = device
        .host
        .instance_admission_for_test(group::A)
        .expect("the device's admission guard");
    {
        let _run = admission.lock().expect("hold the device");
        plans::check(&device, due + 4_000);
    }
    assert_eq!(
        plans::told(&device.host, before),
        [near_told(&device)],
        "no more than the near task"
    );
    device.assert_nothing_taken(before);
    device.close();
}

// h11: as h9, with B's reading: every evaluation selects it and none dispatches it: nothing is said
// until the device has stayed free so for the threshold, then one record names B, with no code,
// since a selected reading waits with none.
#[test]
fn quiet_h11_a_reading_selected_and_never_dispatched_is_recorded_after_the_threshold() {
    let (device, before, due) = told_near();
    let check_selected = |at: u64| {
        evaluated(&device, at, reading_of_b_selected(at));
        plans::check(&device, at);
    };
    for after in [0, MINUTE_MS, HOME_MS - 1] {
        check_selected(due + after);
    }
    assert_eq!(plans::told(&device.host, before), [near_told(&device)]);
    check_selected(due + HOME_MS);
    assert_eq!(
        plans::told(&device.host, before),
        [
            near_told(&device),
            plans::Told::under_a(&device, IdleHold::ReadingDue, group::B, None, None),
        ]
    );
    device.assert_nothing_taken(before);
    device.close();
}
