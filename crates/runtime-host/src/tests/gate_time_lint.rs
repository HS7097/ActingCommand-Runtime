// SPDX-License-Identifier: AGPL-3.0-only

// TIME-LINT and PROFILE-LINT (contracts/standard-pack-schedule.md, "A time a rule's trigger fixes",
// "A server without an activity profile"; the owner's direction: the software is driven by goals,
// and a time is a trigger that is given, never written first; the coordinator's ruling of 12-20 on
// what is told), the host's half: where the scheduler workbench records the declaration problems of
// the game roots it composes, it records, by the policy crate's two functions, a rule whose trigger
// waits on a clock that fixes a time no reset of the file gives, `standard_pack_rule_clock_fixed`,
// once per rule, and a server of the rules without an activity profile,
// `standard_pack_activity_profile_missing`, once per server; warnings: the generation is activated
// as without them.
// - `tl_h1_a_fixed_clock_is_recorded_once_per_rule_and_the_rules_are_activated`: the first check
//   composes and activates both rules (catalog-a's trigger: an hourly clock or a reading, under
//   `any`) and records each rule's clock once, naming its `schedule` and the rule, and no missing
//   profile (the file has catalog-a's); the root read again with the rules unchanged records
//   nothing more;
// - `tl_h2_a_server_without_a_profile_is_recorded_once_and_the_rules_are_activated`: the same root
//   without its profiles activates both rules and records the server once, with its two rules.
//
// A neutral fixture: `gate_end_not_stopped`'s game root (`gate_rl1b`'s rules, `gate_442_rem1`'s
// packages); every declaration file's modification time is set by the test (no sleep, no clock
// read). The host runs in composer mode over a manual Runtime clock and one fake instance.

use super::gate_442_rem1::write_package;
use super::gate_rl1b::{GAME_A, POOL_A, SERVER_A, bundle, resources, schedule_a, write_json};
use super::*;
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{RuntimeLifecyclePhase, RuntimePayload};
use serde_json::json;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const KEEP: &str = "fixture.keep";
const OTHER: &str = "fixture.other";
const INSTANCE: &str = POLICY_INSTANCE_ALIAS;
/// The default `standard_packs.check_interval_ms`.
const INTERVAL_MS: u64 = 60_000;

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

/// The game root below `packs`: the bundle registering KEEP and OTHER on server A, game A's
/// `schedule.json` with both rules (KEEP producing pool A), catalog-a's profiles when `profiled`
/// and none otherwise, and catalog-a's reset event; both packages, every declaration file's time
/// `at(0)`.
fn place_root(packs: &Path, profiled: bool) -> PathBuf {
    let game = packs.join(GAME_A);
    write_json(
        &game.join("bundle.json"),
        &bundle(GAME_A, SERVER_A, &[KEEP, OTHER]),
    );
    let mut schedule = schedule_a(&[(KEEP, KEEP, 100), (OTHER, OTHER, 90)]);
    if !profiled {
        schedule["activity"] = json!([]);
    }
    write_json(&game.join("schedule.json"), &schedule);
    for package in [KEEP, OTHER] {
        write_package(&game.join(package), package, None, None);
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

    /// The `standard_pack_read` outcomes of `code`, in ledger order.
    fn told(&self, code: SharedCode) -> Vec<Outcome> {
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
fn tl_h1_a_fixed_clock_is_recorded_once_per_rule_and_the_rules_are_activated() {
    let packs = TempDir::new().expect("standard-pack root");
    let game = place_root(packs.path(), true);
    let scene = Scene::start(packs.path());

    scene.cycle(0);
    assert_eq!(scene.activations(), 1, "composed and activated");
    assert_eq!(scene.tasks(), ids(&[KEEP, OTHER]), "both rules");
    let recorded = scene.told(SharedCode::StandardPackRuleClockFixed);
    assert_eq!(recorded.len(), 2, "{recorded:#?}");
    for (index, (found, rule)) in recorded.iter().zip([KEEP, OTHER]).enumerate() {
        assert_eq!(found.value("game"), Some(&json!(GAME_A)), "{found:#?}");
        assert_eq!(found.value("task_id"), Some(&json!(rule)), "{found:#?}");
        assert_eq!(
            found.value("json_pointer"),
            Some(&json!(format!(
                "/rules/{index}/trigger/predicates/0/schedule"
            ))),
            "{found:#?}"
        );
        assert_eq!(found.value("package_id"), None, "{found:#?}");
    }
    assert!(
        scene
            .told(SharedCode::StandardPackActivityProfileMissing)
            .is_empty()
    );

    // A declaration file's time moved: the root is read and composed again, the rules unchanged.
    let reads = scene.schedule_reads();
    let [keep_control, _, _] = declaration_files(&game, KEEP);
    set_time(&keep_control, at(10));
    scene.cycle(INTERVAL_MS);
    assert_eq!(scene.schedule_reads(), reads + 1, "the root is read again");
    assert_eq!(scene.tasks(), ids(&[KEEP, OTHER]));
    assert_eq!(scene.activations(), 1, "the same rules, nothing activated");
    assert_eq!(
        scene.told(SharedCode::StandardPackRuleClockFixed).len(),
        2,
        "recorded once per rule while its clock stays"
    );
    scene.close();
}

#[test]
fn tl_h2_a_server_without_a_profile_is_recorded_once_and_the_rules_are_activated() {
    let packs = TempDir::new().expect("standard-pack root");
    place_root(packs.path(), false);
    let scene = Scene::start(packs.path());

    scene.cycle(0);
    assert_eq!(scene.activations(), 1, "composed and activated");
    assert_eq!(scene.tasks(), ids(&[KEEP, OTHER]), "both rules");
    let recorded = scene.told(SharedCode::StandardPackActivityProfileMissing);
    assert_eq!(recorded.len(), 1, "{recorded:#?}");
    let found = &recorded[0];
    assert_eq!(found.value("game"), Some(&json!(GAME_A)), "{found:#?}");
    assert_eq!(found.value("server"), Some(&json!(SERVER_A)), "{found:#?}");
    assert_eq!(found.value("count"), Some(&json!(2)), "{found:#?}");
    assert_eq!(
        found.value("json_pointer"),
        Some(&json!("/activity")),
        "{found:#?}"
    );
    scene.close();
}
