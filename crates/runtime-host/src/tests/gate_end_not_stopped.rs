// SPDX-License-Identifier: AGPL-3.0-only

// STOP-LINT (contracts/standard-pack-schedule.md, "A rule that runs again after nothing was done"),
// the host's half: where the scheduler workbench records the declaration problems of the game
// roots it composes, it records a rule bounded by nothing of its own that does not stop on an end
// of its package on which a run did nothing, `standard_pack_rule_end_not_stopped`, by the policy
// crate's one comparison over the ends its metadata reader read, once per rule and end while it
// does not; a warning: the generation is activated as without it.
// - `ens_h1_an_end_the_rule_does_not_stop_on_is_recorded_once_and_the_rules_are_activated`: the
//   first check composes and activates both rules and records SINK's end `done` once, naming the
//   rule's `feedback_stop`, the rule, its package and the end; the root read again with the rule
//   unchanged records nothing more;
// - `ens_h2_a_rule_that_stops_on_the_end_records_nothing`: the same root with SINK's stop on its
//   own `done` records none.
//
// A neutral fixture: `gate_503_spc1`'s game root (`gate_rl1b`'s rules, `gate_442_rem1`'s
// packages), SINK's package mapping its one end `done` (`no_designated_effect`, on its target
// page), SINK's rule due while a clock is not (bounded by nothing of its own) and without a
// run-count bound; every declaration file's modification time is set by the test (no sleep, no
// clock read). The host runs in composer mode over a manual Runtime clock and one fake instance.

use super::gate_442_rem1::write_package;
use super::gate_rl1b::{GAME_A, POOL_A, SERVER_A, bundle, resources, schedule_a, write_json};
use super::*;
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{RuntimeLifecyclePhase, RuntimePayload};
use serde_json::json;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The rule bounded by its clock and its run-count bound.
const KEEP: &str = "fixture.keep";
/// The rule bounded by nothing of its own.
const SINK: &str = "fixture.sink";
const INSTANCE: &str = POLICY_INSTANCE_ALIAS;
/// The default `standard_packs.check_interval_ms`.
const INTERVAL_MS: u64 = 60_000;
/// SINK's package's one end, on which a run did nothing.
const DONE: &str = "done";

/// A fixed modification time, `seconds` after a fixed instant: no clock is read.
fn at(seconds: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_700_000_000 + seconds)
}

fn set_time(path: &Path, when: SystemTime) {
    fs::File::options()
        .write(true)
        .open(path)
        .and_then(|file| file.set_modified(when))
        .expect("set the file's modification time");
}

/// The package's declaration files whose times the test sets.
fn declaration_files(game: &Path, package: &str) -> [PathBuf; 3] {
    let directory = game.join(package);
    let operations = directory.join("resources").join("operations");
    [
        directory.join("control.json"),
        operations.join("resources.json"),
        operations.join("task").join("task.json"),
    ]
}

/// The game root below `packs`: the bundle registering KEEP and SINK, game A's `schedule.json`
/// with KEEP (producing pool A) and SINK, SINK due while an hourly clock is not, without a
/// run-count bound, and stopping on its own `done` when `stopped` (on a far clock time
/// otherwise); both packages, SINK's mapping its end `done` on its target page `result`, every
/// declaration file's time `at(0)`.
fn place_root(packs: &Path, stopped: bool) -> PathBuf {
    let game = packs.join(GAME_A);
    write_json(
        &game.join("bundle.json"),
        &bundle(GAME_A, SERVER_A, &[KEEP, SINK]),
    );
    let mut schedule = schedule_a(&[(KEEP, KEEP, 100), (SINK, SINK, 90)]);
    schedule["rules"][1]["trigger"] = json!({
        "kind": "not",
        "predicate": {
            "kind": "clock",
            "schedule": {"kind": "interval", "clock_source": {"kind": "local"},
                         "every_ms": 3600000, "anchor_ms": 0}
        }
    });
    schedule["rules"][1]["loop_budget"] = json!({"max_runtime_ms": 300000});
    if stopped {
        schedule["rules"][1]["feedback_stop"] = json!({
            "kind": "outcome",
            "task_id": SINK,
            "outcome_key": DONE,
            "comparison": "eq",
            "value": {"type": "boolean", "value": true}
        });
    }
    write_json(&game.join("schedule.json"), &schedule);
    write_package(&game.join(KEEP), KEEP, None, None);
    write_package(&game.join(SINK), SINK, None, None);
    let [_, _, task_path] = declaration_files(&game, SINK);
    let mut task: serde_json::Value =
        serde_json::from_slice(&fs::read(&task_path).expect("SINK's task")).expect("task JSON");
    task["scheduling_outcome"] = json!({"mappings": [
        {"outcome_key": DONE, "effect": "no_designated_effect", "terminal_pages": ["result"]}
    ]});
    write_json(&task_path, &task);
    for package in [KEEP, SINK] {
        for file in declaration_files(&game, package) {
            set_time(&file, at(0));
        }
    }
    game
}

/// The fixture's facts: the one instance bound to game A on server A.
fn facts() -> EvaluationFacts {
    let mut facts = policy_facts();
    facts.outcomes.clear();
    facts.instances = vec![InstanceSnapshot {
        instance_id: INSTANCE.to_owned(),
        server_id: SERVER_A.to_owned(),
        game_id: GAME_A.to_owned(),
        host_id: "fixture-host-a".to_owned(),
        available: true,
        capability_operation_ids: vec![actingcommand_policy::STANDARD_PACK_OPERATION_ID.to_owned()],
        preferred_task_ids: Vec::new(),
    }];
    facts
}

/// A composer-mode host over `packs`.
struct Scene {
    host: RuntimeHost,
    clock: Arc<ManualRuntimeClock>,
    _state: TempDir,
}

impl Scene {
    fn start(packs: &Path) -> Self {
        let state = TempDir::new().expect("state root");
        let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
        let host = RuntimeHost::start(
            config(&state)
                .with_policy_inputs(PolicyInputSnapshot::new(facts(), policy_resources()))
                .with_runtime_clock(clock.clone())
                .with_standard_packs_root(Some(packs.to_owned()))
                .with_standard_pack_schedule(true),
            Arc::new(FakeProvider::from_entries([(
                INSTANCE.to_owned(),
                instance_id(),
                Arc::new(FakeState::default()),
            )])),
        )
        .expect("start the composer-mode host");
        Self {
            host,
            clock,
            _state: state,
        }
    }

    /// One cycle with the monotonic clock at `monotonic_ms`; its check runs first.
    fn cycle(&self, monotonic_ms: u64) {
        self.clock.set_unix_ms(POLICY_NOW_UNIX_MS);
        self.clock.set_monotonic_ms(monotonic_ms);
        let sample_capacity = self
            .host
            .capacity_sampler_for_test()
            .expect("capacity owner");
        sample_capacity().expect("capacity sample");
        self.host
            .evaluate_policy_cycle_with_test_inputs(
                &facts(),
                &resources(&[POOL_A]),
                EvaluationTime {
                    unix_ms: POLICY_NOW_UNIX_MS,
                    monotonic_ms: POLICY_NOW_UNIX_MS,
                },
                7,
                PolicyTrigger::Recovery,
            )
            .unwrap_or_else(|error| panic!("cycle at {monotonic_ms}: {error}"));
    }

    /// The active composed generation's tasks by id.
    fn tasks(&self) -> BTreeSet<String> {
        let (_, active) = self
            .host
            .policy_catalog_memory_for_test()
            .expect("catalog memory");
        let compiled = active
            .and_then(|handle| handle.upgrade())
            .expect("an active compiled catalog");
        compiled
            .catalog()
            .tasks
            .tasks
            .iter()
            .map(|task| task.id.clone())
            .collect()
    }

    fn activations(&self) -> usize {
        self.host
            .query_persisted_events_for_test(EventQuery {
                event_type: Some(EventType::CatalogActivated),
                ..EventQuery::default()
            })
            .expect("ledger events")
            .len()
    }

    fn schedule_reads(&self) -> u64 {
        self.host
            .standard_pack_schedule_reads_for_test(GAME_A)
            .expect("reads")
    }

    /// The `standard_pack_read` outcomes of the new code, in ledger order.
    fn told(&self) -> Vec<Outcome> {
        self.host
            .query_persisted_events_for_test(EventQuery {
                event_type: Some(EventType::RuntimeLifecycleObserved),
                ..EventQuery::default()
            })
            .expect("ledger events")
            .iter()
            .filter_map(|event| match event.payload() {
                EventPayload::Runtime(RuntimePayload::LifecycleObserved(value)) => {
                    match value.phase() {
                        RuntimeLifecyclePhase::StandardPackRead { outcome } => {
                            Some(outcome.clone())
                        }
                        _ => None,
                    }
                }
                _ => None,
            })
            .filter(|outcome| outcome.is(SharedCode::StandardPackRuleEndNotStopped))
            .collect()
    }

    fn close(self) {
        self.host.close().expect("close the composer-mode host");
    }
}

fn ids(tasks: &[&str]) -> BTreeSet<String> {
    tasks.iter().map(|task| (*task).to_owned()).collect()
}

#[test]
fn ens_h1_an_end_the_rule_does_not_stop_on_is_recorded_once_and_the_rules_are_activated() {
    let packs = TempDir::new().expect("standard-pack root");
    let game = place_root(packs.path(), false);
    let scene = Scene::start(packs.path());

    scene.cycle(0);
    assert_eq!(scene.activations(), 1, "composed and activated");
    assert_eq!(scene.tasks(), ids(&[KEEP, SINK]), "both rules");
    let recorded = scene.told();
    assert_eq!(recorded.len(), 1, "{recorded:#?}");
    let found = &recorded[0];
    assert_eq!(found.value("game"), Some(&json!(GAME_A)), "{found:#?}");
    assert_eq!(found.value("task_id"), Some(&json!(SINK)), "{found:#?}");
    assert_eq!(found.value("package_id"), Some(&json!(SINK)), "{found:#?}");
    assert_eq!(found.value("outcome_key"), Some(&json!(DONE)), "{found:#?}");
    assert_eq!(
        found.value("json_pointer"),
        Some(&json!("/rules/1/feedback_stop")),
        "{found:#?}"
    );

    // A declaration file's time moved: the root is read and composed again, the rule unchanged.
    let reads = scene.schedule_reads();
    let [keep_control, _, _] = declaration_files(&game, KEEP);
    set_time(&keep_control, at(10));
    scene.cycle(INTERVAL_MS);
    assert_eq!(scene.schedule_reads(), reads + 1, "the root is read again");
    assert_eq!(scene.tasks(), ids(&[KEEP, SINK]));
    assert_eq!(scene.activations(), 1, "the same rules, nothing activated");
    assert_eq!(
        scene.told().len(),
        1,
        "recorded once while the rule does not stop on the end"
    );
    scene.close();
}

#[test]
fn ens_h2_a_rule_that_stops_on_the_end_records_nothing() {
    let packs = TempDir::new().expect("standard-pack root");
    place_root(packs.path(), true);
    let scene = Scene::start(packs.path());

    scene.cycle(0);
    assert_eq!(scene.activations(), 1, "composed and activated");
    assert_eq!(scene.tasks(), ids(&[KEEP, SINK]));
    assert!(scene.told().is_empty());
    scene.close();
}
