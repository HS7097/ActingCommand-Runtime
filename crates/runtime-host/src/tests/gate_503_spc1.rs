// SPDX-License-Identifier: AGPL-3.0-only

// #503 SPC-1 (0.12.106; register §1.567; contracts/standard-pack-schedule.md, "Outcome keys a rule
// names"), the host's half: where the scheduler workbench records the declaration problems of the
// game roots it composes, it records a rule whose outcome a member names by a key the rule's
// package does not declare, `standard_pack_rule_outcome_undeclared`, by the policy crate's one
// comparison, once per rule while it does; a warning: the generation is activated as without it.
// - `spc1_h1_a_rule_naming_an_undeclared_key_is_recorded_once_and_the_rules_are_activated`: the
//   first check composes and activates both rules and records SINK's stop once, naming the rule,
//   the member, the key and the package; the root read again with the rule unchanged records
//   nothing more;
// - `spc1_h2_rules_that_name_no_undeclared_key_record_nothing`: the same root with SINK's stop on
//   a clock records none.
// The dispatch of such a rule is still refused before any input
// (`mapped_validation::mapped_catalog_requires_the_exact_package_declaration_before_effect`), by
// the same comparison.
//
// A neutral fixture: `gate_455_gr2s`'s game root, two rules in catalog-a's task shape, each
// running the package of its own id (`gate_442_rem1`'s packages, which declare no outcome without
// a remedy); every declaration file's modification time is set by the test (no sleep, no clock
// read). The host runs in composer mode over a manual Runtime clock and one fake instance.

use super::gate_442_rem1::write_package;
use super::gate_rl1b::{GAME_A, POOL_A, SERVER_A, bundle, resources, schedule_a, write_json};
use super::*;
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{RuntimeLifecyclePhase, RuntimePayload};
use serde_json::json;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The rule that names no outcome key.
const KEEP: &str = "fixture.keep";
/// The rule whose stop names, or does not, a key its package does not declare.
const SINK: &str = "fixture.sink";
const INSTANCE: &str = POLICY_INSTANCE_ALIAS;
/// The default `standard_packs.check_interval_ms`.
const INTERVAL_MS: u64 = 60_000;
/// The key SINK's stop names, which no package of the root declares.
const UNDECLARED: &str = "gone";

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

fn control(game: &Path, package: &str) -> PathBuf {
    game.join(package).join("control.json")
}

fn manifest(game: &Path, package: &str) -> PathBuf {
    game.join(package)
        .join("resources")
        .join("operations")
        .join("resources.json")
}

/// The game root below `packs`: the bundle registering KEEP and SINK, game A's `schedule.json`
/// with KEEP (producing pool A) and SINK, SINK's stop the outcome predicate on its own key
/// [`UNDECLARED`] when `undeclared`, and both packages, every declaration file's time `at(0)`.
fn place_root(packs: &Path, undeclared: bool) -> PathBuf {
    let game = packs.join(GAME_A);
    write_json(
        &game.join("bundle.json"),
        &bundle(GAME_A, SERVER_A, &[KEEP, SINK]),
    );
    let mut schedule = schedule_a(&[(KEEP, KEEP, 100), (SINK, SINK, 90)]);
    if undeclared {
        schedule["rules"][1]["feedback_stop"] = json!({
            "kind": "outcome",
            "task_id": SINK,
            "outcome_key": UNDECLARED,
            "comparison": "eq",
            "value": {"type": "boolean", "value": true}
        });
    }
    write_json(&game.join("schedule.json"), &schedule);
    write_package(&game.join(KEEP), KEEP, None, None);
    write_package(&game.join(SINK), SINK, None, None);
    for package in [KEEP, SINK] {
        set_time(&control(&game, package), at(0));
        set_time(&manifest(&game, package), at(0));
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

    /// The `standard_pack_read` outcomes of `code`, in ledger order.
    fn reads_of(&self, code: SharedCode) -> Vec<Outcome> {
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
            .filter(|outcome| outcome.is(code))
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
fn spc1_h1_a_rule_naming_an_undeclared_key_is_recorded_once_and_the_rules_are_activated() {
    let packs = TempDir::new().expect("standard-pack root");
    let game = place_root(packs.path(), true);
    let scene = Scene::start(packs.path());

    scene.cycle(0);
    assert_eq!(scene.activations(), 1, "composed and activated");
    assert_eq!(scene.tasks(), ids(&[KEEP, SINK]), "both rules");
    let recorded = scene.reads_of(SharedCode::StandardPackRuleOutcomeUndeclared);
    assert_eq!(recorded.len(), 1, "{recorded:#?}");
    let found = &recorded[0];
    assert_eq!(found.value("game"), Some(&json!(GAME_A)), "{found:#?}");
    assert_eq!(found.value("task_id"), Some(&json!(SINK)), "{found:#?}");
    assert_eq!(found.value("package_id"), Some(&json!(SINK)), "{found:#?}");
    assert_eq!(
        found.value("outcome_key"),
        Some(&json!(UNDECLARED)),
        "{found:#?}"
    );
    assert_eq!(
        found.value("json_pointer"),
        Some(&json!("/rules/1/feedback_stop/outcome_key")),
        "{found:#?}"
    );

    // A declaration file's time moved: the root is read and composed again, the rule unchanged.
    let reads = scene.schedule_reads();
    set_time(&control(&game, KEEP), at(10));
    scene.cycle(INTERVAL_MS);
    assert_eq!(scene.schedule_reads(), reads + 1, "the root is read again");
    assert_eq!(scene.tasks(), ids(&[KEEP, SINK]));
    assert_eq!(scene.activations(), 1, "the same rules, nothing activated");
    assert_eq!(
        scene
            .reads_of(SharedCode::StandardPackRuleOutcomeUndeclared)
            .len(),
        1,
        "recorded once while the rule names the key"
    );
    scene.close();
}

#[test]
fn spc1_h2_rules_that_name_no_undeclared_key_record_nothing() {
    let packs = TempDir::new().expect("standard-pack root");
    place_root(packs.path(), false);
    let scene = Scene::start(packs.path());

    scene.cycle(0);
    assert_eq!(scene.activations(), 1, "composed and activated");
    assert_eq!(scene.tasks(), ids(&[KEEP, SINK]));
    assert!(
        scene
            .reads_of(SharedCode::StandardPackRuleOutcomeUndeclared)
            .is_empty()
    );
    scene.close();
}
