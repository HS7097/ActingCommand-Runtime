// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #526 standby (`actingd-config` revision 68, `package` revision 59;
//! `contracts/runtime-config.md`, "The standby package"): an idle instance rests by the package its
//! configuration names (`instance.<id>.idle.standby_package`) and is left on that package's last
//! screen. The planner on a manual clock, and the host with the fixtures of the idle gates: the
//! scripted emulator X of `gate_526_a1`, the handset of `gate_526_a2` and the device group of
//! `gate_526_a3a`, each over a neutral standard-pack root (game `neutral`, server `test`) that
//! registers its return-home package and standby packages.
//!
//! The gate of a standby package on a screen it does not know is `gate_526_standby_screen`'s, over
//! the fixture of the unknown screen's gates; the judgement's own rules are the kernel's gate.
//!
//! Every wait returns as soon as what it waits for has happened; `GATE_WAIT` only bounds a broken
//! run.

use super::gate_369_s6c::{GATE_WAIT, claims_after, head, instance_scope, pause, send};
use super::gate_373_nav3a::{
    AWAY, DONE, LEAD_STEPS, MENU, OPEN, Pack, RETURN_HOME, StandardRoot, route,
};
use super::gate_526_a1::start_x;
use super::gate_526_a2::{PHONE, android};
use super::gate_526_a3a as group;
use super::gate_idle1p::{NOW_UNIX_MS, X_ALIAS, kept_rows, stops, x_state};
use super::gate_idle2_auto_host::{admitted, idle_outcomes, rest_record, x_identity};
use super::gate_live_view_s2::{connection, observe};
use super::instance_workers::{all_events, phases};
use super::*;
use crate::codes::{IdleCode, IdleLocation};
use crate::idle_action::{IdleEnd, IdlePlan, IdlePlanner, IdleStep, IdleView, StandbySetAside};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    ConfigSettingChange, InstanceStandby, RuntimeControlPlaneStatus, RuntimeInstanceStatus,
    RuntimeLifecyclePhase, StandardPackRegistry, StandbyPackageSetAside, StandbyPlace, StandbyPlan,
    StandbyRest, StandbyUnread,
};
use actingcommand_execution_kernel::StandbyRoot;
use actingcommand_runtime_config::{IdleAction, IdleConfig, instance_key};
use serde_json::{Value, json};

const MINUTE_MS: u64 = 60_000;
/// A day, the longest gap the scheduler plans.
const DAY_MS: u64 = 24 * 60 * MINUTE_MS;
/// `idle.return_home_min_gap_ms`'s default.
const HOME_MS: u64 = 10 * MINUTE_MS;
/// The first hold of a standby package set aside.
const HOLD_MS: u64 = 10 * MINUTE_MS;
/// The planner's manual clock's first reading.
const T0: u64 = 1_800_000_000_000;
const NODE: &str = "node-a";
/// The standby packages of the roots here. Workflow #526 rest here: the first, the root, the
/// instruction and the records are shared with `gate_526_standby_here` (`pub(super)`).
pub(super) const STANDBY: &str = "neutral.test.standby";
const SECOND: &str = "neutral.test.standby_second";
/// A package that only walks and that its root registers as nothing.
const WALKING: &str = "neutral.test.walking";

// ---- The planner.

/// `return_home` with the default threshold.
const fn return_home() -> IdleConfig {
    IdleConfig {
        action: IdleAction::ReturnHome(HOME_MS),
        min_gap_ms: 30 * MINUTE_MS,
        close_app_wake_lead_ms: 5 * MINUTE_MS,
        stop_emulator_wake_lead_ms: 5 * MINUTE_MS,
    }
}

/// An emulator's instance in no one's use; `looked_at`, a look holds its admission guard.
fn view(looked_at: bool) -> IdleView {
    IdleView {
        emulator_on: true,
        manual: looked_at,
        ..IdleView::default()
    }
}

/// One planner and what its instance's device shows it.
#[derive(Default)]
struct Planned {
    planner: IdlePlanner,
    acts: u64,
}

impl Planned {
    /// One check at `now`, on a plan made then with nothing planned, resting on `named`: what a rest
    /// it decides runs (`Some(None)`: the return-home package), none when it decides nothing.
    fn check(&mut self, named: Option<&str>, now: u64, looked_at: bool) -> Option<Option<String>> {
        self.planner.designate(NODE, named, self.acts, now);
        let plan = IdlePlan {
            evaluated_at_unix_ms: now,
            due_now: false,
            next_wake_unix_ms: None,
            reading_due_unix_ms: None,
        };
        let step = self
            .planner
            .check(NODE, &return_home(), view(looked_at), Some(plan), now);
        match step {
            None => None,
            Some(IdleStep::Rest { .. }) => Some(self.planner.resting_on(NODE)),
            other => panic!("only a rest: {other:?}"),
        }
    }

    /// The rest on the standby package ran to its end: its run is one act.
    fn left(&mut self) {
        self.acts += 1;
        self.planner.standby_left(NODE, self.acts);
    }

    /// The rest on the standby package did not complete at `now`, its run one act.
    fn failed(&mut self, now: u64) -> Option<StandbySetAside> {
        self.acts += 1;
        self.planner.standby_failed(NODE, now)
    }

    /// A person's pause stopped the run of the rest on the standby package, its run one act.
    fn paused(&mut self) {
        self.acts += 1;
        self.planner.standby_paused(NODE);
    }
}

fn on(package_id: &str) -> Option<Option<String>> {
    Some(Some(package_id.to_owned()))
}

const HOME: Option<Option<String>> = Some(None);

// Both directions of "still on the standby screen". A look (any hold that is no act) ends the
// stretch and nothing runs again, however often; an act runs the package once more, seen by a check
// or missed between two; an act and a look alike count once each.
#[test]
fn sb_p1_a_look_never_runs_it_again_and_an_act_does_once() {
    let mut planned = Planned::default();
    assert_eq!(planned.check(Some(STANDBY), T0, false), on(STANDBY));
    planned.left();
    assert!(planned.planner.rested(NODE));
    let mut now = T0;
    for look in 1..=3 {
        now += MINUTE_MS;
        assert_eq!(planned.check(Some(STANDBY), now, true), None);
        assert!(
            !planned.planner.rested(NODE),
            "look {look} ends the stretch"
        );
        now += MINUTE_MS;
        assert_eq!(
            planned.check(Some(STANDBY), now, false),
            None,
            "look {look}: still on the package's screen"
        );
        assert!(planned.planner.rested(NODE), "look {look}: rested as it is");
    }
    // An act a check saw.
    planned.acts += 1;
    now += MINUTE_MS;
    assert_eq!(planned.check(Some(STANDBY), now, true), None);
    now += MINUTE_MS;
    assert_eq!(planned.check(Some(STANDBY), now, false), on(STANDBY));
    planned.left();
    now += MINUTE_MS;
    assert_eq!(planned.check(Some(STANDBY), now, false), None);
    // An act between two checks.
    planned.acts += 1;
    now += MINUTE_MS;
    assert_eq!(planned.check(Some(STANDBY), now, false), on(STANDBY));
    planned.left();
    assert_eq!(planned.check(Some(STANDBY), now + MINUTE_MS, false), None);
    assert!(planned.planner.closed().is_empty(), "nothing kept");
    assert!(planned.planner.owing_wakes().is_empty(), "no wake owed");
}

// A standby package that does not complete is set aside for 10 minutes and the next check, in the
// same stretch, rests at home, once; the hold passed, it is tried again, and each failure in a row
// doubles the hold up to two hours. Completed, the row is over: the next failure holds 10 minutes.
#[test]
fn sb_p2_a_failure_rests_at_home_and_holds_it_back_by_doubling() {
    let mut planned = Planned::default();
    let mut now = T0;
    for (failures, hold_minutes) in [
        (1_u32, 10_u64),
        (2, 20),
        (3, 40),
        (4, 80),
        (5, 120),
        (6, 120),
    ] {
        assert_eq!(planned.check(Some(STANDBY), now, false), on(STANDBY));
        let until = now + hold_minutes * MINUTE_MS;
        assert_eq!(
            planned.failed(now),
            Some(StandbySetAside {
                package_id: STANDBY.to_owned(),
                failures,
                next_eligible_unix_ms: until,
            })
        );
        assert_eq!(
            planned.check(Some(STANDBY), now + 1_000, false),
            HOME,
            "failure {failures}: the next check rests at home"
        );
        planned.acts += 1;
        planned.planner.finished(NODE, IdleEnd::Done);
        for later in [now + 2_000, until] {
            assert_eq!(
                planned.check(Some(STANDBY), later, false),
                None,
                "failure {failures}: rested at home up to the hold's end"
            );
        }
        now = until + 1;
    }
    assert_eq!(planned.check(Some(STANDBY), now, false), on(STANDBY));
    planned.left();
    planned.acts += 1;
    now += MINUTE_MS;
    assert_eq!(planned.check(Some(STANDBY), now, false), on(STANDBY));
    assert_eq!(
        planned
            .failed(now)
            .map(|aside| (aside.failures, aside.next_eligible_unix_ms)),
        Some((1, now + HOLD_MS)),
        "its completion ended the row"
    );
}

// h4, the planner's half: rested in a stretch, another package named is rested on at the next check,
// none named rests at home; and naming another ends the hold of one set aside. Without a standby
// package an act a check missed changes nothing, as before.
#[test]
fn sb_p3_another_package_named_is_rested_on_at_the_next_check() {
    let mut planned = Planned::default();
    assert_eq!(planned.check(None, T0, false), HOME);
    planned.acts += 1;
    planned.planner.finished(NODE, IdleEnd::Done);
    planned.acts += 3;
    assert_eq!(
        planned.check(None, T0 + MINUTE_MS, false),
        None,
        "at home one rest per stretch, whatever acted"
    );
    assert_eq!(
        planned.check(Some(STANDBY), T0 + 2 * MINUTE_MS, false),
        on(STANDBY)
    );
    planned.left();
    assert_eq!(
        planned.check(Some(SECOND), T0 + 3 * MINUTE_MS, false),
        on(SECOND)
    );
    assert!(planned.failed(T0 + 3 * MINUTE_MS).is_some());
    assert_eq!(
        planned.check(Some(STANDBY), T0 + 4 * MINUTE_MS, false),
        on(STANDBY),
        "the hold was the other's"
    );
    planned.left();
    assert_eq!(planned.check(None, T0 + 5 * MINUTE_MS, false), HOME);
    planned.acts += 1;
    planned.planner.finished(NODE, IdleEnd::Done);
    assert_eq!(planned.check(None, T0 + 6 * MINUTE_MS, false), None);
}

// A run a person's pause stopped is no failure: the next check rests by the package again, and a row
// of failures before it goes on from where it was. What ends the row by hand is the key: the same
// package named while the key still holds it stays held back, cleared and named again it is tried at
// once.
#[test]
fn sb_p4_a_pause_leaves_a_row_of_failures_as_it_was_and_a_cleared_key_ends_it() {
    let mut planned = Planned::default();
    assert_eq!(planned.check(Some(STANDBY), T0, false), on(STANDBY));
    planned.paused();
    assert!(!planned.planner.rested(NODE), "left nowhere known");
    let mut now = T0 + MINUTE_MS;
    assert_eq!(
        planned.check(Some(STANDBY), now, false),
        on(STANDBY),
        "nothing set aside"
    );
    assert_eq!(planned.failed(now).map(|aside| aside.failures), Some(1));
    now += HOLD_MS + 1;
    assert_eq!(planned.check(Some(STANDBY), now, false), on(STANDBY));
    planned.paused();
    now += MINUTE_MS;
    assert_eq!(planned.check(Some(STANDBY), now, false), on(STANDBY));
    assert_eq!(
        planned
            .failed(now)
            .map(|aside| (aside.failures, aside.next_eligible_unix_ms)),
        Some((2, now + 2 * HOLD_MS)),
        "the row's second failure"
    );

    assert_eq!(
        planned.check(Some(STANDBY), now + 1_000, false),
        HOME,
        "still named, held back"
    );
    planned.acts += 1;
    planned.planner.finished(NODE, IdleEnd::Done);
    assert_eq!(planned.check(None, now + 2_000, false), None);
    assert_eq!(
        planned.check(Some(STANDBY), now + 3_000, false),
        on(STANDBY),
        "cleared and named again"
    );
}

/// The last screen of the standby package `package_id`, as a status names it.
fn screen_of(package_id: &str) -> StandbyPlace {
    StandbyPlace::Standby {
        package_id: package_id.to_owned(),
    }
}

/// How a rest of [`NODE`] at home ends without getting there, by its name.
type Miss = (&'static str, fn(&mut IdlePlanner));

// r1 (Workflow #526 standby read), the planner's half: what a status is told of every state. Resting and
// rested name the package, the return-home one while the named one is set aside, which is said with its
// failures up to and with its hold's end. A look moves nothing, so the instance still rests; an act ends
// it, at home too, where the planner goes on holding it for rested in the stretch, as before. A rest at
// home that did not get there, and a stretch a handset gave up, are missed, not rested, while the planner
// holds both for the stretch's rest as before. The plan is the one noted last, a reading counted as work,
// work due already at its evaluation.
#[test]
fn sb_r1_a_status_is_told_each_state_of_a_rest_and_its_set_aside_package() {
    let mut planned = Planned::default();
    let shown = |planned: &Planned, now: u64| -> InstanceStandby {
        planned.planner.standby_shown(NODE, None, now)
    };
    let resting = |place: StandbyPlace| StandbyRest::Resting { place };
    let rested = |place: StandbyPlace| StandbyRest::Rested { place };
    assert_eq!(
        shown(&planned, T0),
        InstanceStandby {
            rest: StandbyRest::NotResting,
            set_aside: None,
            plan: None,
            device: None,
        },
        "no check yet"
    );

    assert_eq!(planned.check(Some(STANDBY), T0, false), on(STANDBY));
    assert_eq!(shown(&planned, T0).rest, resting(screen_of(STANDBY)));
    planned.left();
    assert_eq!(shown(&planned, T0).rest, rested(screen_of(STANDBY)));
    let mut now = T0 + MINUTE_MS;
    assert_eq!(planned.check(Some(STANDBY), now, true), None);
    assert!(!planned.planner.rested(NODE), "the look ends the stretch");
    assert_eq!(
        shown(&planned, now).rest,
        rested(screen_of(STANDBY)),
        "and moves nothing"
    );
    planned.acts += 1;
    now += MINUTE_MS;
    assert_eq!(planned.check(Some(STANDBY), now, true), None);
    assert_eq!(shown(&planned, now).rest, StandbyRest::NotResting, "an act");

    now += MINUTE_MS;
    assert_eq!(planned.check(Some(STANDBY), now, false), on(STANDBY));
    assert!(planned.failed(now).is_some());
    let until = now + HOLD_MS;
    let held = Some(StandbyPackageSetAside {
        package_id: STANDBY.to_owned(),
        failures: 1,
        until_unix_ms: until,
    });
    let aside = shown(&planned, now);
    assert_eq!(
        (aside.rest, aside.set_aside),
        (StandbyRest::NotResting, held.clone())
    );
    now += 1_000;
    assert_eq!(planned.check(Some(STANDBY), now, false), HOME);
    assert_eq!(
        shown(&planned, now).rest,
        resting(StandbyPlace::ReturnHome),
        "at home meanwhile"
    );
    planned.acts += 1;
    planned.planner.home_reached(NODE, planned.acts);
    let at_home = shown(&planned, until);
    assert_eq!(
        (at_home.rest, at_home.set_aside),
        (rested(StandbyPlace::ReturnHome), held)
    );
    assert_eq!(shown(&planned, until + 1).set_aside, None, "tried again");
    // The first check finds nothing new, the next one an act.
    for (acts, rest) in [
        (0, rested(StandbyPlace::ReturnHome)),
        (1, StandbyRest::NotResting),
    ] {
        planned.acts += acts;
        now += 1_000;
        assert_eq!(planned.check(Some(STANDBY), now, false), None, "{acts}");
        assert!(planned.planner.rested(NODE), "{acts}: the stretch's rest");
        assert_eq!(shown(&planned, now).rest, rest, "acts since: {acts}");
    }

    // Two rests that did not get there.
    let misses: [Miss; 2] = [
        ("its run failed", |planner: &mut IdlePlanner| {
            planner.finished(NODE, IdleEnd::NotPerformed);
        }),
        ("the handset could not rest", |planner: &mut IdlePlanner| {
            planner.rest_forgone(NODE);
        }),
    ];
    for (why, miss) in misses {
        now += MINUTE_MS;
        assert_eq!(planned.check(None, now, true), None);
        assert_eq!(
            shown(&planned, now).rest,
            StandbyRest::NotResting,
            "{why}: work began a stretch"
        );
        now += MINUTE_MS;
        assert_eq!(planned.check(None, now, false), HOME, "{why}");
        miss(&mut planned.planner);
        now += MINUTE_MS;
        assert_eq!(planned.check(None, now, false), None, "{why}: none later");
        assert!(planned.planner.rested(NODE), "{why}: the stretch's rest");
        assert_eq!(shown(&planned, now).rest, StandbyRest::Missed, "{why}");
    }

    let plan = |due_now: bool, next_wake: Option<u64>, reading_due: Option<u64>| IdlePlan {
        evaluated_at_unix_ms: T0,
        due_now,
        next_wake_unix_ms: next_wake,
        reading_due_unix_ms: reading_due,
    };
    let (sooner, later) = (T0 + MINUTE_MS, T0 + DAY_MS);
    for (noted, next_work_unix_ms) in [
        (plan(false, Some(later), None), Some(later)),
        (plan(false, Some(later), Some(sooner)), Some(sooner)),
        (plan(true, Some(later), None), Some(T0)),
        (plan(false, None, None), None),
    ] {
        planned.planner.note_device_plan(NODE, Some(noted));
        assert_eq!(
            shown(&planned, now).plan,
            Some(StandbyPlan {
                evaluated_at_unix_ms: T0,
                next_work_unix_ms,
            })
        );
    }
    planned.planner.note_device_plan(NODE, None);
    assert_eq!(shown(&planned, now).plan, None, "no evaluation yet");
}

// ---- The host.

/// A package that brings an instance home from `away` and from `done`.
fn way_home() -> Pack<'static> {
    Pack {
        package_id: RETURN_HOME,
        mode: "navigable_route",
        prerequisite: None,
        entry: json!(["away", "done"]),
        target: "menu",
        operations: &[("go", "away", "menu"), ("leave", "done", "menu")],
    }
}

/// Writes the game root below `<base>/packages`: the return-home package, the two standby packages,
/// each from `menu` to `done` (`from_away`: from `away` to `menu`), and one that walks as they do;
/// `registered` of them registered as standby packages.
pub(super) fn write_root(base: &Path, from_away: bool, registered: &[&str]) -> PathBuf {
    let mut root = StandardRoot::new(base);
    way_home().write(&root.list(RETURN_HOME));
    root.return_home(RETURN_HOME);
    for package_id in [STANDBY, SECOND, WALKING] {
        let package = if from_away {
            route(package_id, "away", "menu", LEAD_STEPS, None)
        } else {
            route(package_id, "menu", "done", OPEN, None)
        };
        package.write(&root.list(package_id));
    }
    for package_id in registered {
        root.standby(package_id);
    }
    root.write_bundle();
    root.root
}

/// Puts at the standby package's place one of the same id that does something: its step is its
/// designated operation.
fn make_it_spend(base: &Path) {
    let task = base
        .join("packages/neutral")
        .join(STANDBY)
        .join("resources/operations/task/task.json");
    let mut written: Value =
        serde_json::from_slice(&fs::read(&task).expect("the task")).expect("task JSON");
    written["scheduling_outcome"] = json!({
        "designated_operation": "open",
        "mappings": [
            {"outcome_key": "opened", "effect": "designated_effect_completed",
             "terminal_pages": ["done"]},
            {"outcome_key": "already_open", "effect": "no_designated_effect",
             "terminal_pages": ["done"]}
        ]
    });
    fs::write(&task, serde_json::to_vec(&written).expect("task JSON")).expect("write the task");
}

/// Makes the return-home package one that knows the `done` screen as an activity still in progress, as
/// the recovery ladder's gates have theirs (`gate_411_b37_entry`): from the screen as it is it ends at
/// home, on `menu`, or on `done`, mapped `busy`.
fn make_home_meet_an_activity(base: &Path) {
    let task = base
        .join("packages/neutral")
        .join(RETURN_HOME)
        .join("resources/operations/task/task.json");
    let mut written: Value =
        serde_json::from_slice(&fs::read(&task).expect("the task")).expect("task JSON");
    written["entry_page"] = json!("any");
    written["target_page"] = json!(["menu", "done"]);
    written["scheduling_outcome"] = json!({
        "mappings": [
            {"outcome_key": "returned", "effect": "no_designated_effect",
             "terminal_pages": ["menu"]},
            {"outcome_key": "still_running", "effect": "no_designated_effect",
             "terminal_pages": ["done"], "busy": true}
        ]
    });
    written["operations"]
        .as_array_mut()
        .expect("its operations")
        .retain(|operation| operation["from"] == "away");
    fs::write(&task, serde_json::to_vec(&written).expect("task JSON")).expect("write the task");
}

fn instance_text(instance: InstanceId) -> String {
    match serde_json::to_value(instance).expect("instance id encodes") {
        Value::String(text) => text,
        other => panic!("an instance id is a string: {other}"),
    }
}

/// A `ConfigureSettings` that names `package_id` (none: names none) as the standby package of
/// `instance`.
pub(super) fn name_standby(
    host: &RuntimeHost,
    instance: InstanceId,
    package_id: Option<&str>,
) -> RuntimeReceipt {
    send(
        host,
        RuntimeOperation::ConfigureSettings {
            changes: vec![ConfigSettingChange {
                key: instance_key(
                    &instance_text(instance),
                    actingcommand_runtime_config::idle::STANDBY_PACKAGE,
                ),
                value: package_id.map(|package_id| json!(package_id)),
            }],
            expected_version: None,
        },
        5_260,
    )
}

/// `instance_idle_action` of a rest on a standby package, as `idle_outcomes` writes it.
pub(super) fn standby_record() -> String {
    format!(
        "{} {} standby",
        IdleCode::Taken.as_str(),
        IdleLocation::Action.as_str()
    )
}

/// The outcomes with the code `code` recorded under `instance` after `after`, in order.
pub(super) fn told(
    host: &RuntimeHost,
    instance: InstanceId,
    after: u64,
    code: IdleCode,
) -> Vec<Outcome> {
    let events = all_events(host);
    phases(&events)
        .into_iter()
        .filter(|(event, _)| {
            event.sequence() > after && event.links().instance_id() == Some(&instance)
        })
        .filter_map(|(_, phase)| match phase {
            RuntimeLifecyclePhase::DeviceStateObserved { outcome } if outcome.is(code) => {
                Some(outcome.clone())
            }
            _ => None,
        })
        .collect()
}

pub(super) fn text<'a>(outcome: &'a Outcome, key: &str) -> Option<&'a str> {
    outcome.value(key).and_then(Value::as_str)
}

/// The status `operation` reads.
fn status_read(host: &RuntimeHost, operation: RuntimeOperation) -> RuntimeControlPlaneStatus {
    let receipt = send(host, operation, 5_271);
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    let Some(RuntimeResult::Status { status }) = receipt.result() else {
        panic!("a status: {receipt:?}");
    };
    status.clone()
}

/// How many statuses are asked for until one has the standbys: each waits a little for an idle check
/// that holds them, the sweep's own among them, which on a slow disk may take longer.
const STANDBY_READS: usize = 100;

/// The instances of a status that asks for their standbys and has them; with `others`, one that asks
/// for the pending move and the pauses' deadlines too.
fn instances_asked(host: &RuntimeHost, others: bool) -> Vec<RuntimeInstanceStatus> {
    (0..STANDBY_READS)
        .map(|_| status_read(host, RuntimeOperation::status_with_standby(others, others)))
        .find(|status| status.standby_unread().is_none())
        .expect("a status with the standbys")
        .instances()
        .to_vec()
}

/// Workflow #526 standby read: how the standby of every instance stands, by alias, as a status that
/// asks for it answers.
pub(super) fn standby_read(host: &RuntimeHost) -> BTreeMap<String, InstanceStandby> {
    instances_asked(host, false)
        .iter()
        .map(|instance| {
            (
                instance.instance_alias().to_owned(),
                instance.standby().expect("it was asked for").clone(),
            )
        })
        .collect()
}

/// A record of a standby package set aside: the package, why, the failures in a row and when it is
/// tried again.
type SetAsideRecord = (String, String, u64, u64);

/// Every `instance_idle_standby_set_aside` of `instance` after `after`.
fn set_aside(host: &RuntimeHost, instance: InstanceId, after: u64) -> Vec<SetAsideRecord> {
    told(host, instance, after, IdleCode::StandbySetAside)
        .iter()
        .map(|outcome| {
            let number = |key: &str| outcome.value(key).and_then(Value::as_u64).expect(key);
            (
                text(outcome, "package_id").expect("its package").to_owned(),
                text(outcome, "standby_problem").expect("why").to_owned(),
                number("attempts"),
                number("next_eligible_unix_ms"),
            )
        })
        .collect()
}

/// The host of X alone under `return_home`, over [`write_root`].
struct Bench {
    root: TempDir,
    clock: Arc<ManualRuntimeClock>,
    host: RuntimeHost,
    state: Arc<FakeState>,
    x: InstanceId,
    /// The idle checks made so far, a minute apart.
    checks: AtomicU64,
}

impl Bench {
    /// `named`: the standby package an instruction names before anything else.
    fn new(named: Option<&str>) -> Self {
        let root = TempDir::new().expect("tempdir");
        let packs = write_root(root.path(), false, &[STANDBY, SECOND]);
        let clock = Arc::new(ManualRuntimeClock::new(NOW_UNIX_MS, 0));
        let x = instance_id();
        let state = x_state();
        let host = start_x(&root, &clock, x, &state, "return_home", Some(packs));
        host.give_standby_identities_for_test(x_identity())
            .expect("X's game and server");
        let bench = Self {
            root,
            clock,
            host,
            state,
            x,
            checks: AtomicU64::new(0),
        };
        if named.is_some() {
            bench.name(named);
        }
        bench
    }

    fn name(&self, package_id: Option<&str>) {
        let receipt = name_standby(&self.host, self.x, package_id);
        assert_eq!(
            receipt.state(),
            RuntimeReceiptState::Completed,
            "{receipt:?}"
        );
    }

    /// The screen is `before` until the next input, then `after`.
    fn show(&self, before: [u8; 3], after: [u8; 3]) {
        let sent = self.state.input_count.load(Ordering::Acquire);
        *self.state.pixel_script.lock().expect("pixel script") =
            Some(Arc::new(move |_: usize, inputs: usize| {
                vec![(0, if inputs <= sent { before } else { after })]
            }));
    }

    /// The clock's Unix time at the next check.
    fn now(&self) -> u64 {
        NOW_UNIX_MS + self.checks.load(Ordering::Acquire) * MINUTE_MS
    }

    /// One idle check a minute after the last, on a plan made then, X's next task a day away.
    fn check(&self) {
        self.check_at(self.now());
        self.checks.fetch_add(1, Ordering::AcqRel);
    }

    fn check_at(&self, at: u64) {
        self.clock.set_unix_ms(at);
        self.host
            .check_idle_instances_with_identities_for_test(
                &BTreeMap::from([(
                    X_ALIAS.to_owned(),
                    IdlePlan {
                        evaluated_at_unix_ms: at,
                        due_now: false,
                        next_wake_unix_ms: Some(at + DAY_MS),
                        reading_due_unix_ms: None,
                    },
                )]),
                &x_identity(),
            )
            .expect("the idle check");
    }

    /// The `ends`-th rest since the start ended.
    fn await_rest(&self, ends: u64) {
        assert_eq!(
            self.host.await_idle_action_ends_for_test(ends, GATE_WAIT),
            Some(ends),
            "rest {ends} ended"
        );
    }

    fn inputs(&self) -> usize {
        self.state.input_count.load(Ordering::Acquire)
    }

    fn rested(&self) -> bool {
        self.host
            .idle_rested_for_test(X_ALIAS)
            .expect("the idle planner")
    }

    fn acts(&self) -> u64 {
        self.host.standby_for_test(X_ALIAS).expect("X's acts").1
    }

    /// How X's standby stands, as a status says it.
    fn shown(&self) -> InstanceStandby {
        standby_read(&self.host)
            .remove(X_ALIAS)
            .expect("X in the status")
    }

    fn outcomes(&self, after: u64) -> Vec<String> {
        idle_outcomes(&self.host, self.x, after)
    }

    /// How many `runtime.failed` were recorded after `after`.
    fn failures(&self, after: u64) -> usize {
        all_events(&self.host)
            .iter()
            .filter(|event| {
                event.sequence() > after && event.event_type() == EventType::RuntimeFailed
            })
            .count()
    }

    fn close(self) {
        assert!(
            self.host.fatal_error().expect("runtime health").is_none(),
            "the Runtime goes on"
        );
        self.host.close().expect("close the host");
    }
}

// h1: the named package runs once in the return-home package's place, on one claim, and leaves X on
// its last screen: one input, one `instance_idle_action` that names it with X's next due time,
// nothing stopped, kept or failed; a later check takes nothing.
#[test]
fn sb_h1_an_idle_instance_runs_its_standby_package_once_and_stays_there() {
    let bench = Bench::new(Some(STANDBY));
    bench.show(MENU, DONE);
    let before = head(&bench.host);
    bench.check();
    bench.await_rest(1);
    assert_eq!(bench.outcomes(before), [standby_record()]);
    let taken = told(&bench.host, bench.x, before, IdleCode::Taken);
    assert_eq!(text(&taken[0], "package_id"), Some(STANDBY));
    assert_eq!(
        taken[0]
            .value("next_occurrence_unix_ms")
            .and_then(Value::as_u64),
        Some(NOW_UNIX_MS + DAY_MS)
    );
    assert!(admitted(&bench.host, before, STANDBY));
    assert!(
        !admitted(&bench.host, before, RETURN_HOME),
        "not the return-home package"
    );
    assert_eq!(bench.inputs(), 1, "the package's one step, and no more");
    assert_eq!(stops(&bench.state), 0);
    assert_eq!(kept_rows(&bench.host), Some(Vec::new()));
    assert_eq!(bench.failures(before), 0);
    bench.check();
    assert_eq!(claims_after(&bench.host, bench.x, before).len(), 1);
    assert!(bench.rested());
    bench.close();
}

// h2: without the key X rests by the return-home package as before: the record holds the values it
// held, no standby package runs and none is set aside; an input a person sends in the stretch starts
// no second rest.
#[test]
fn sb_h2_without_the_key_a_rest_is_what_it_was() {
    let bench = Bench::new(None);
    bench.show(AWAY, MENU);
    let before = head(&bench.host);
    bench.check();
    bench.await_rest(1);
    assert_eq!(bench.outcomes(before), [rest_record()]);
    let taken = told(&bench.host, bench.x, before, IdleCode::Taken);
    assert_eq!(
        text(&taken[0], "package_id"),
        None,
        "the record names no package"
    );
    assert!(admitted(&bench.host, before, RETURN_HOME));
    tap(&bench.host);
    bench.check();
    assert_eq!(
        claims_after(&bench.host, bench.x, before).len(),
        2,
        "X's rest and the tap"
    );
    assert!(bench.rested());
    assert!(!admitted(&bench.host, before, STANDBY));
    assert!(set_aside(&bench.host, bench.x, before).is_empty());
    bench.close();
}

/// A person's tap on X through the Runtime.
fn tap(host: &RuntimeHost) {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let granted = send(
        host,
        RuntimeOperation::acquire_lease(X_ALIAS, ids.mint_holder_id().expect("holder")),
        5_261,
    );
    let Some(RuntimeResult::LeaseGranted { token }) = granted.result() else {
        panic!("the person's lease: {granted:?}");
    };
    for operation in [
        RuntimeOperation::Input {
            frame: None,
            token: token.clone(),
            action: InputAction::Tap { x: 1, y: 0 },
        },
        RuntimeOperation::ReleaseLease {
            token: token.clone(),
        },
    ] {
        let receipt = send(host, operation, 5_261);
        assert_eq!(
            receipt.state(),
            RuntimeReceiptState::Completed,
            "{receipt:?}"
        );
    }
}

/// Something that acts on X, by its name.
type Act<'a> = (&'a str, &'a dyn Fn());

// h3, both directions through the host. What only looks, a client's observation and a look that
// holds the admission guard as a check reads it, is no act, and nothing runs again. A person's tap,
// a restart of the application and a client's own run each are one or more, and each runs the
// package once more; so does whoever takes the instance over (counted). The three readers that look
// at an idle device name no act in their source.
#[test]
fn sb_h3_a_look_runs_nothing_again_and_what_acts_runs_it_once_more() {
    let bench = Bench::new(Some(STANDBY));
    bench.show(MENU, DONE);
    let before = head(&bench.host);
    bench.check();
    bench.await_rest(1);

    let acts = bench.acts();
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    observe(&bench.host, &ids, connection(5_262), X_ALIAS);
    assert_eq!(bench.acts(), acts, "an observation is no act");
    let looked = head(&bench.host);
    let admission = bench
        .host
        .instance_admission_for_test(X_ALIAS)
        .expect("X's admission guard");
    {
        let _looking = admission.lock().expect("hold the admission guard");
        bench.check();
    }
    assert!(!bench.rested(), "a look ends the stretch");
    bench.check();
    assert!(bench.rested());
    assert!(
        claims_after(&bench.host, bench.x, looked).is_empty(),
        "still on the package's screen: nothing runs again"
    );
    assert_eq!(bench.outcomes(before), [standby_record()]);

    let restart = || {
        let receipt = send(
            &bench.host,
            RuntimeOperation::ApplicationLifecycle {
                instance_alias: X_ALIAS.to_owned(),
                holder_id: *ids.mint_holder_id().expect("holder").transport(),
                action: ApplicationLifecycleAction::Restart,
            },
            5_263,
        );
        assert_eq!(
            receipt.state(),
            RuntimeReceiptState::Completed,
            "{receipt:?}"
        );
    };
    let own_run = || {
        bench.show(MENU, DONE);
        let path = bench.root.path().join("packages/neutral").join(WALKING);
        let request = ContainedTaskRequest::new(path.display().to_string()).expect("task request");
        let receipt = send(
            &bench.host,
            RuntimeOperation::run_contained_task(
                X_ALIAS,
                ids.mint_holder_id().expect("holder"),
                request,
            ),
            5_264,
        );
        assert_eq!(
            receipt.state(),
            RuntimeReceiptState::Completed,
            "{receipt:?}"
        );
    };
    let acted: [Act<'_>; 3] = [
        ("a tap", &|| tap(&bench.host)),
        ("a restart of the application", &restart),
        ("a run", &own_run),
    ];
    for (rest, (what, act)) in (2_u64..).zip(acted) {
        let acts = bench.acts();
        act();
        assert!(bench.acts() > acts, "{what} is an act");
        bench.show(MENU, DONE);
        let before = head(&bench.host);
        bench.check();
        bench.await_rest(rest);
        assert_eq!(bench.outcomes(before), [standby_record()], "{what}");
        bench.check();
        assert_eq!(
            claims_after(&bench.host, bench.x, before).len(),
            1,
            "{what}: once"
        );
    }

    let acts = bench.acts();
    let paused = pause(&bench.host, instance_scope(X_ALIAS), 5_265);
    assert_eq!(paused.state(), RuntimeReceiptState::Completed, "{paused:?}");
    assert!(bench.acts() > acts, "whoever takes X over may move it");
    for (reader, source) in [
        ("observation.rs", include_str!("../host/observation.rs")),
        (
            "monitor_control.rs",
            include_str!("../host/monitor_control.rs"),
        ),
        (
            "emulator_watch.rs",
            include_str!("../host/emulator_watch.rs"),
        ),
    ] {
        for act in ["note_device_acted(", "begin_instance_activity("] {
            assert!(!source.contains(act), "{reader} only looks: {act}");
        }
    }
    bench.close();
}

// h4: rested on one standby package, another named by an instruction is run at the next check, in
// the same stretch; the key cleared, the return-home package.
#[test]
fn sb_h4_another_package_named_is_run_at_the_next_check_and_none_goes_home() {
    let bench = Bench::new(Some(STANDBY));
    bench.show(MENU, DONE);
    bench.check();
    bench.await_rest(1);
    bench.name(Some(SECOND));
    bench.show(MENU, DONE);
    let before = head(&bench.host);
    bench.check();
    bench.await_rest(2);
    let taken = told(&bench.host, bench.x, before, IdleCode::Taken);
    assert_eq!(text(&taken[0], "package_id"), Some(SECOND));

    bench.name(None);
    bench.show(DONE, MENU);
    let before = head(&bench.host);
    bench.check();
    bench.await_rest(3);
    assert_eq!(bench.outcomes(before), [rest_record()]);
    bench.check();
    assert_eq!(claims_after(&bench.host, bench.x, before).len(), 1);
    bench.close();
}

// h5: a standby package whose run fails (its files broken by a placement) is recorded as every host
// run's failure and set aside, told once; the next check rests X at home, checks up to the hold's
// end take nothing, and after it the package, whole again, is tried and X rests on it.
#[test]
fn sb_h5_a_failed_standby_package_rests_at_home_until_it_is_tried_again() {
    let bench = Bench::new(Some(STANDBY));
    let control = bench
        .root
        .path()
        .join("packages/neutral")
        .join(STANDBY)
        .join("control.json");
    let whole = fs::read(&control).expect("the package's control");
    fs::write(&control, b"{}").expect("break the package");
    bench.show(AWAY, MENU);
    let before = head(&bench.host);
    let failed_at = bench.now();
    bench.check();
    bench.await_rest(1);
    let told = set_aside(&bench.host, bench.x, before);
    let until = told[0].3;
    assert_eq!(
        told,
        [(STANDBY.to_owned(), "run_failed".to_owned(), 1, until)]
    );
    // The hold counts from the run's end, which the run's own waits may have moved the clock to.
    assert!((failed_at + HOLD_MS..failed_at + HOLD_MS + MINUTE_MS).contains(&until));
    assert_eq!(bench.failures(before), 1, "the run's own failure");
    assert_eq!(bench.inputs(), 0);
    assert!(!bench.rested(), "the stretch goes on");

    bench.check();
    bench.await_rest(2);
    assert_eq!(bench.outcomes(before), [rest_record()], "at home");
    fs::write(&control, whole).expect("the package whole again");
    let at_home = head(&bench.host);
    bench.check();
    bench.check_at(until);
    assert!(
        claims_after(&bench.host, bench.x, at_home).is_empty(),
        "set aside up to the hold's end"
    );
    bench.show(MENU, DONE);
    bench.check_at(until + 1);
    bench.await_rest(3);
    assert_eq!(bench.outcomes(at_home), [standby_record()]);
    assert!(set_aside(&bench.host, bench.x, at_home).is_empty());
    bench.close();
}

// h11: the standby package's run, stopped at its first checkpoint as a person's pause stops a run
// that outlived its drain timeout, ends `contained_task_paused` before any input. That is no failure
// of the package: nothing is set aside, no rest is recorded, and the next check rests X by the same
// package, not at home.
#[test]
fn sb_h11_a_run_a_persons_pause_stopped_sets_nothing_aside() {
    let bench = Bench::new(Some(STANDBY));
    bench.show(MENU, DONE);
    bench
        .host
        .before_run_kernel_for_test(X_ALIAS, |run| {
            assert!(run.ask_to_pause(), "the pause stops this run");
        })
        .expect("the pause of X's next run");
    let before = head(&bench.host);
    bench.check();
    bench.await_rest(1);
    assert!(
        all_events(&bench.host).iter().any(|event| {
            event.sequence() > before
                && event.links().instance_id() == Some(&bench.x)
                && event
                    .payload()
                    .outcome()
                    .is_some_and(|outcome| outcome.is(RuntimeErrorCode::ContainedTaskPaused))
        }),
        "the run's own end is recorded"
    );
    assert_eq!(bench.inputs(), 0);
    assert!(set_aside(&bench.host, bench.x, before).is_empty());
    assert!(bench.outcomes(before).is_empty(), "no rest taken");
    assert!(!bench.rested());

    bench.check();
    bench.await_rest(2);
    assert_eq!(bench.outcomes(before), [standby_record()]);
    assert!(set_aside(&bench.host, bench.x, before).is_empty());
    bench.close();
}

/// What a placement changed in a game root below its base, by the rule the package breaks then.
type Change = (&'static str, fn(&Path));

// h6: the package named was fit; since then a placement put one that does something at its place,
// or the root registers it as a standby package no longer. Its rest sends nothing and records no
// run's failure: one record says why, and the next check rests X at home.
#[test]
fn sb_h6_a_package_that_may_not_be_one_any_more_sends_nothing_and_x_goes_home() {
    let changes: [Change; 2] = [
        ("designated_operation", make_it_spend),
        ("not_registered", |base: &Path| {
            write_root(base, false, &[SECOND]);
        }),
    ];
    for (problem, change) in changes {
        let bench = Bench::new(Some(STANDBY));
        change(bench.root.path());
        bench.show(AWAY, MENU);
        let before = head(&bench.host);
        let at = bench.now();
        bench.check();
        bench.await_rest(1);
        assert_eq!(
            set_aside(&bench.host, bench.x, before),
            [(STANDBY.to_owned(), problem.to_owned(), 1, at + HOLD_MS)],
            "nothing ran, so the hold counts from the check"
        );
        assert_eq!(bench.inputs(), 0, "{problem}: nothing sent");
        assert_eq!(bench.failures(before), 0, "{problem}: told once");
        assert!(!admitted(&bench.host, before, STANDBY), "{problem}");
        bench.check();
        bench.await_rest(2);
        assert_eq!(bench.outcomes(before), [rest_record()], "{problem}");
        bench.close();
    }
}

// c2, the host's half: an instruction that names a package that is not installed, one that only walks
// and is not registered, or one that does something is refused at once with why, nothing changed;
// a registered one that only walks is taken, and a restart keeps it although it could not be named
// any more.
#[test]
fn sb_c2_an_instruction_names_only_a_package_that_may_be_one_and_a_restart_keeps_it() {
    let bench = Bench::new(None);
    let refused = |package_id: &str, problem: &str| {
        let receipt = name_standby(&bench.host, bench.x, Some(package_id));
        assert_eq!(receipt.state(), RuntimeReceiptState::Denied, "{receipt:?}");
        let outcome = receipt.outcome();
        assert_eq!(outcome.code().as_str(), "config_value_invalid");
        assert_eq!(
            text(outcome, "config_value_problem"),
            Some("standby_package_unfit")
        );
        assert!(
            text(outcome, "config_key").is_some_and(|key| key.ends_with("idle.standby_package")),
            "the refusal names its key: {outcome:?}"
        );
        assert_eq!(text(outcome, "standby_problem"), Some(problem));
        assert_eq!(
            bench.host.standby_for_test(X_ALIAS).expect("in effect").0,
            None,
            "nothing changed"
        );
    };
    refused("neutral.test.absent", "not_installed");
    refused(WALKING, "not_registered");
    let base = bench.root.path().to_owned();
    make_it_spend(&base);
    refused(STANDBY, "designated_operation");
    let packs = write_root(&base, false, &[STANDBY]);
    bench.name(Some(STANDBY));

    make_it_spend(&base);
    let Bench {
        root,
        clock,
        host,
        x,
        ..
    } = bench;
    host.close().expect("close the host");
    let host = start_x(&root, &clock, x, &x_state(), "return_home", Some(packs));
    assert_eq!(
        host.standby_for_test(X_ALIAS).expect("in effect").0,
        Some(STANDBY.to_owned()),
        "a start keeps the value"
    );
    host.close().expect("close the host");
}

/// What the Lab's list says of `package_id` of the game root below `base` (the row `standby`, since
/// 0.12.193): the word it is refused by, read from the disk without the host.
fn listed_offline(base: &Path, package_id: &str) -> Option<String> {
    let game = base.join("packages/neutral");
    let bundle = fs::read(game.join("bundle.json")).expect("the bundle");
    let registry = StandardPackRegistry::from_bundle_bytes(&bundle, "neutral").expect("it reads");
    let root = StandbyRoot {
        server: "test",
        registry: &registry,
        pages: None,
        navigation: None,
        schedule: None,
        catalog: None,
        return_home: None,
    };
    PreparedContainedTask::judge_standby_offline(
        "neutral.lab",
        &game,
        package_id,
        &root,
        admission_deadline(),
    )
    .refusal
    .map(|refusal| refusal.problem.as_str().to_owned())
}

// l5: the Lab's list and the refusal of an instruction are one judgement. Of one game root on the disk
// each package an instruction names is taken by the host exactly where the list has it as one a person
// may name, and refused with the word the list gives: two that qualify, one the root lists nowhere, one
// it does not register, one that came to do something and one that no longer reads.
#[test]
fn sb_l5_the_labs_list_and_the_refusal_of_an_instruction_are_one_judgement() {
    let bench = Bench::new(None);
    let base = bench.root.path().to_owned();
    let agree = |package_id: &str, expected: Option<&str>| {
        let receipt = name_standby(&bench.host, bench.x, Some(package_id));
        let state = if expected.is_none() {
            RuntimeReceiptState::Completed
        } else {
            RuntimeReceiptState::Denied
        };
        assert_eq!(receipt.state(), state, "{package_id}: {receipt:?}");
        assert_eq!(
            text(receipt.outcome(), "standby_problem"),
            expected,
            "the host: {package_id}"
        );
        assert_eq!(
            listed_offline(&base, package_id).as_deref(),
            expected,
            "the list: {package_id}"
        );
    };
    agree(STANDBY, None);
    agree(SECOND, None);
    agree("neutral.test.absent", Some("not_installed"));
    agree(WALKING, Some("not_registered"));
    make_it_spend(&base);
    agree(STANDBY, Some("designated_operation"));
    let control = base
        .join("packages/neutral")
        .join(SECOND)
        .join("control.json");
    fs::write(control, b"{").expect("a control that does not read");
    agree(SECOND, Some("package_unreadable"));
    bench.close();
}

// r2 (Workflow #526 standby read), through the host: a status that asks says X resting while its package
// holds the device, rested on it after, and X's next work by the plan the check read. One that does not
// ask has no such member, and its instances are, byte for byte, those of the one that asks without it.
#[test]
fn sb_r2_a_status_that_asks_says_where_an_instance_rests_and_no_other_does() {
    let bench = Bench::new(Some(STANDBY));
    assert_eq!(bench.shown().rest, StandbyRest::NotResting);
    bench.show(MENU, DONE);
    let (on_key, reached) = mpsc::channel();
    let (read, go_on) = mpsc::channel::<()>();
    bench
        .host
        .run_on_idle_rest_key_for_test(Box::new(move || {
            on_key.send(()).expect("the test waits for the rest");
            go_on.recv_timeout(GATE_WAIT).expect("the status was read");
        }))
        .expect("the hook on the rest's key");
    bench.check();
    reached.recv_timeout(GATE_WAIT).expect("the rest's key");
    assert_eq!(
        bench.shown().rest,
        StandbyRest::Resting {
            place: screen_of(STANDBY)
        }
    );
    read.send(()).expect("the rest waits for the test");
    bench.await_rest(1);
    let rested = StandbyRest::Rested {
        place: screen_of(STANDBY),
    };
    assert_eq!(bench.shown().rest, rested);

    let plain = status_read(&bench.host, RuntimeOperation::status());
    assert_eq!(plain.standby_unread(), None);
    let plain = plain.instances();
    assert!(plain.iter().all(|instance| instance.standby().is_none()));
    let asked = instances_asked(&bench.host, true)
        .into_iter()
        .map(|instance| {
            assert!(instance.standby().is_some(), "every instance has its own");
            instance.with_standby(None)
        })
        .collect::<Vec<_>>();
    assert_eq!(
        serde_json::to_string(plain).expect("the instances"),
        serde_json::to_string(&asked).expect("the instances")
    );

    // The lease sweep's own check, which here has no evaluation to read, may come between the two.
    let plan = (0..100)
        .find_map(|_| {
            bench.check();
            bench.shown().plan
        })
        .expect("the plan the check read");
    assert_eq!(
        plan.next_work_unix_ms,
        Some(plan.evaluated_at_unix_ms + DAY_MS)
    );
    assert_eq!(bench.shown().rest, rested, "still there");
    bench.close();
}

// r3 (Workflow #526 standby read), through the host: a standby package whose run fails is said set aside
// until the time its record names, and not after it. The rest at home that follows is said rested at home
// where its run got there, and missed where that run fails too, which the planner counts alike.
#[test]
fn sb_r3_a_status_says_a_package_set_aside_and_a_rest_at_home_that_did_not_get_there() {
    for home_fails in [false, true] {
        let bench = Bench::new(Some(STANDBY));
        let break_package = |package_id: &str| {
            let control = bench
                .root
                .path()
                .join("packages/neutral")
                .join(package_id)
                .join("control.json");
            assert!(control.is_file(), "{package_id}");
            fs::write(&control, b"{}").expect("break the package");
        };
        break_package(STANDBY);
        bench.show(AWAY, MENU);
        let before = head(&bench.host);
        bench.check();
        bench.await_rest(1);
        let until = set_aside(&bench.host, bench.x, before)[0].3;
        let held = Some(StandbyPackageSetAside {
            package_id: STANDBY.to_owned(),
            failures: 1,
            until_unix_ms: until,
        });
        let shown = bench.shown();
        assert_eq!(
            (shown.rest, shown.set_aside),
            (StandbyRest::NotResting, held.clone())
        );

        if home_fails {
            break_package(RETURN_HOME);
        }
        bench.check();
        bench.await_rest(2);
        assert!(bench.rested(), "the stretch's rest, whatever its end");
        bench.clock.set_unix_ms(until);
        let shown = bench.shown();
        let rest = if home_fails {
            StandbyRest::Missed
        } else {
            StandbyRest::Rested {
                place: StandbyPlace::ReturnHome,
            }
        };
        assert_eq!((shown.rest, shown.set_aside), (rest, held));
        bench.clock.set_unix_ms(until + 1);
        assert_eq!(bench.shown().set_aside, None);
        bench.close();
    }
}

// r4 (Workflow #526 standby read), through the host: the return-home package's run completes either way,
// at home or on a page it marks `busy`, an activity still in progress. The rest is taken and recorded
// alike and is the stretch's one; a status says X rested at home after the first and missed after the
// second, and says the same once a check has counted what acted on X: the run itself and nothing else.
#[test]
fn sb_r4_a_rest_that_ends_while_an_activity_goes_on_is_not_said_to_be_at_home() {
    let cases = [
        (
            AWAY,
            1,
            StandbyRest::Rested {
                place: StandbyPlace::ReturnHome,
            },
        ),
        (DONE, 0, StandbyRest::Missed),
    ];
    for (screen, inputs, rest) in cases {
        let bench = Bench::new(None);
        make_home_meet_an_activity(bench.root.path());
        bench.show(screen, MENU);
        let before = head(&bench.host);
        bench.check();
        bench.await_rest(1);
        assert_eq!(bench.inputs(), inputs, "{rest:?}");
        assert_eq!(bench.outcomes(before), [rest_record()], "{rest:?}");
        assert_eq!(bench.failures(before), 0, "{rest:?}: the run completed");
        assert_eq!(bench.shown().rest, rest);
        bench.check();
        assert!(bench.rested(), "{rest:?}: the stretch's rest");
        assert_eq!(bench.shown().rest, rest, "after another check");
        assert_eq!(claims_after(&bench.host, bench.x, before).len(), 1);
        bench.close();
    }
}

// r5 (Workflow #526 standby read), through the host: while an idle check holds what it keeps, as it does
// for as long as one of its records waits for the ledger, a status that asks is answered all the same:
// it says why no instance has its standby and is otherwise the one that does not ask. Once the check let
// go, a status has them again.
#[test]
fn sb_r5_a_status_is_answered_without_the_standbys_while_an_idle_check_holds_them() {
    let bench = Bench::new(None);
    let (on_hold, held) = mpsc::channel();
    let (read, go_on) = mpsc::channel::<()>();
    let (plain, asked) = thread::scope(|scope| {
        let host = &bench.host;
        let check = scope.spawn(move || {
            host.while_idle_planner_held_for_test(|| {
                on_hold.send(()).expect("the test waits for the hold");
                go_on.recv_timeout(GATE_WAIT).is_ok()
            })
            .expect("the idle planner")
        });
        held.recv_timeout(GATE_WAIT).expect("the planner is held");
        let plain = status_read(host, RuntimeOperation::status());
        let asked = status_read(host, RuntimeOperation::status_with_standby(false, false));
        // One that waited for the planner comes when the hold has given the test up.
        let _ = read.send(());
        assert!(
            check.join().expect("the check's thread"),
            "both were answered while the planner was held"
        );
        (plain, asked)
    });
    assert_eq!(plain.standby_unread(), None, "it did not ask");
    assert_eq!(asked.standby_unread(), Some(StandbyUnread::IdleCheckBusy));
    assert!(
        asked
            .instances()
            .iter()
            .all(|instance| instance.standby().is_none())
    );
    assert_eq!(
        serde_json::to_string(plain.instances()).expect("the instances"),
        serde_json::to_string(asked.instances()).expect("the instances")
    );
    assert_eq!(bench.shown().rest, StandbyRest::NotResting, "read again");
    bench.close();
}

// r6 (Workflow #526 standby read), through the host: X rested at home is no longer said to rest once a
// person took it over, though nothing else about its rest changed: the stretch's rest stays spent and
// nothing runs.
#[test]
fn sb_r6_an_instance_rested_at_home_and_taken_over_is_not_said_to_rest() {
    let bench = Bench::new(None);
    bench.show(AWAY, MENU);
    let before = head(&bench.host);
    bench.check();
    bench.await_rest(1);
    assert_eq!(
        bench.shown().rest,
        StandbyRest::Rested {
            place: StandbyPlace::ReturnHome
        }
    );
    let paused = pause(&bench.host, instance_scope(X_ALIAS), 5_272);
    assert_eq!(paused.state(), RuntimeReceiptState::Completed, "{paused:?}");
    bench.check();
    assert_eq!(bench.shown().rest, StandbyRest::NotResting);
    assert_eq!(bench.outcomes(before), [rest_record()]);
    bench.close();
}

// h7: a handset whose screen went dark after the reading its rest was decided on, under
// `device_state.screen_asleep` `wake`: the standby package's run ends at its start gate, no wake key
// and no unlock is sent, no hold enters and nothing is pressed, as for the return-home package's.
#[test]
fn sb_h7_a_standby_package_wakes_unlocks_and_holds_no_handset() {
    let phone = android("return_home", &json!({"screen_asleep": "wake"}));
    write_root(phone.root.path(), true, &[STANDBY]);
    phone
        .host
        .give_standby_identities_for_test(BTreeMap::from([(
            PHONE.to_owned(),
            ("neutral".to_owned(), "test".to_owned()),
        )]))
        .expect("the handset's game and server");
    let named = name_standby(&phone.host, phone.id, Some(STANDBY));
    assert_eq!(named.state(), RuntimeReceiptState::Completed, "{named:?}");
    phone.sample();
    phone.handset.script(|state| state.screen = "Asleep");
    let inputs = phone.inputs();
    let before = head(&phone.host);
    phone.check(T0, Some(DAY_MS));
    assert_eq!(
        phone.host.await_idle_action_ends_for_test(1, GATE_WAIT),
        Some(1),
        "the rest ended"
    );
    assert_eq!(phone.failed_runs(before), ["device_asleep"]);
    assert_eq!(phone.inputs(), inputs, "nothing pressed");
    assert!(phone.handset.actions().is_empty(), "nothing sent");
    assert!(!phone.held(), "no hold");
    let told = set_aside(&phone.host, phone.id, before);
    assert_eq!(told.len(), 1);
    assert_eq!(
        (told[0].0.as_str(), told[0].1.as_str(), told[0].2),
        (STANDBY, "run_failed", 1)
    );
    assert!(phone.host.fatal_error().expect("runtime health").is_none());
    phone.host.close().expect("close the host");
}

// h9 and h10: on a device group of several whose members each name a standby package, the member in
// front rests on its own and the other's never runs. While it runs, the other member's work waits
// for the device; the run goes to its end, and then nothing keeps that work back.
#[test]
fn sb_h9_h10_a_group_rests_on_the_front_members_package_and_other_work_waits_for_it() {
    let device = group::both_resting_a_in_front(&[]);
    write_root(device.root.path(), true, &[STANDBY, SECOND]);
    let identity = || ("neutral".to_owned(), "test".to_owned());
    device
        .host
        .give_standby_identities_for_test(BTreeMap::from([
            (group::A.to_owned(), identity()),
            (group::B.to_owned(), identity()),
        ]))
        .expect("the members' game and server");
    for (alias, package_id) in [(group::A, STANDBY), (group::B, SECOND)] {
        let named = name_standby(&device.host, device.ids[alias], Some(package_id));
        assert_eq!(named.state(), RuntimeReceiptState::Completed, "{named:?}");
    }
    let on_key = device
        .host
        .device_group_hold_on_idle_rest_key_for_test(group::B)
        .expect("the hook on the rest's key");
    let before = head(&device.host);
    device.check(group::NOW_UNIX_MS, Some(DAY_MS), Some(DAY_MS));
    assert_eq!(
        device.host.await_idle_action_ends_for_test(1, GATE_WAIT),
        Some(1),
        "the rest ended"
    );
    assert!(
        on_key
            .recv_timeout(GATE_WAIT)
            .expect("B's hold read on the rest's key")
            .is_some(),
        "B's work waits for the device"
    );
    assert_eq!(
        idle_outcomes(&device.host, device.ids[group::A], before),
        [standby_record()],
        "the run went to its end"
    );
    assert!(admitted(&device.host, before, STANDBY));
    assert!(!admitted(&device.host, before, SECOND));
    assert_eq!(
        device
            .host
            .device_group_hold_for_test(group::B)
            .expect("B's hold after the rest"),
        None,
        "then nothing keeps B's work back"
    );
    device.check(group::NOW_UNIX_MS + MINUTE_MS, Some(DAY_MS), Some(DAY_MS));
    device.assert_took_nothing(group::B, before);
    assert_eq!(
        claims_after(&device.host, device.ids[group::A], before).len(),
        1
    );
    device.close();
}
