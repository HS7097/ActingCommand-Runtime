// SPDX-License-Identifier: AGPL-3.0-only

// #503 PLACE-R (0.12.107; register §1.569; contracts/remedies.md section 7.1,
// contracts/standard-pack-schedule.md, "The workbench reads the declarations again",
// contracts/resource-readings.md, "Recognition maintenance packages"): a placement that changes a
// package's files and not the catalogue is read by the Runtime at the scheduler workbench's next
// check, not at its next start. The check that finds the files of a game in use's packages changed
// (the comparison that frees the entry pairs) has the remedy table built again by the next
// evaluation, so the goal page's view of a provider's parameter and the parameters a dispatch
// carries are what the package now declares, and reads the recognition maintenance packages'
// marks again. A value a person stored stays theirs: when the new declaration no longer has the
// option it names, a round that needs the provider stops `policy_remedy_unchosen`
// (`parameter_invalid`) and the page shows no value in effect. A check that finds nothing changed
// keeps the table it has; a placement that changes the catalogue activates it as before. Fix round
// 1: the same stored value, a person's or a configuration row's, withholds the provider's dispatch
// by its own rule too (`policy_remedy_parameter_invalid` on the instance's card, for as long as
// the value does not resolve); a recognition package whose marks could not be read at one check
// is read again at the next.
//
// REMEDY-FILES (contracts/remedies.md section 7.1; the tests `placer_f*`): while a stop is
// recorded, the interval `scheduling.suspension.lift_check_min_interval_ms` has the remedy table
// built again only when a file of the packages it was built from differs from what the build found
// (a file more or less, another length alone, another modification time alone) or the comparison
// passes its limit; the workbench's mark has it built at once as before. The fixture is the
// round's, its remedy without a package default, so its blocked result stops for a person; the
// workbench compares the packages' two declaration files, whose bytes and times these tests leave
// as they are but where they say so.
//
// A neutral fixture: one game root on disk in composer mode over a manual Runtime clock and one
// fake instance, the packages `gate_442_rem1`'s writer's, the declaration files' modification
// times set by the test (no sleep, no clock read). The provider's package provides `cap_x` with
// one parameter `param_p`. In the first shape its rule is due at every evaluation; in the second
// a blocked rule, due at every evaluation, maps `page_b` to `blocked_k`, whose remedy needs `cap_x`
// (its package default), and the provider's rule is never due by itself. The frames are 2x1 and
// their first pixel is the screen: red `home`, blue `page_b`, white `result`. Every expected value
// is the work order's requirement or `contracts/remedies.md`'s.

use super::gate_384_d2s4::{RECOGNITION_PACKAGE_ID, recognition_package};
use super::gate_442_rem1::write_package;
use super::gate_rl1b::{
    GAME_A, POOL_A, SERVER_A, bundle, pool, profiles, resources, rule, write_json,
};
use super::*;
use crate::remedy::TableCounts;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    ConfigParameter, ConfigParameterSource, FactScalar, GoalRemedyParameter, GoalView,
    RuntimeConfigManifest, RuntimeScheduleExplanation, ScheduleExplanationInstance,
};
use actingcommand_policy::PolicyEvaluation;
use actingcommand_runtime_config::scheduling::{
    REMEDY_CHOICES, SUSPENSION_LIFT_CHECK_MIN_INTERVAL_MS,
};
use serde_json::{Value, json};
use std::time::{SystemTime, UNIX_EPOCH};

/// The blocked rule: its task id and its package id.
const BLOCKED_TASK: &str = "fixture.blocked";
/// The provider's rule: its task id and its package id.
const SINK_TASK: &str = "fixture.sink";
const INSTANCE: &str = POLICY_INSTANCE_ALIAS;
const NEED: &str = "need_a";
const CAPABILITY: &str = "cap_x";
const PARAMETER: &str = "param_p";
const HOME: [u8; 3] = [255, 0, 0];
const PAGE_B: [u8; 3] = [0, 0, 255];
const RESULT: [u8; 3] = [255, 255, 255];
/// The default `standard_packs.check_interval_ms`.
const INTERVAL_MS: u64 = 60_000;
/// The provider's options as the start finds them.
const OPTIONS: [&str; 3] = ["opt_1", "opt_2", "opt_3"];

const PARAMETERS: &str = "policy_dispatch_parameters";
const UNCHOSEN: &str = "policy_remedy_unchosen";
const REQUESTED: &str = "policy_remedy_requested";
const VIEWED: &str = "request_goal_view_completed";
/// Fix round 1: the provider's dispatch by its own rule withheld at position 8a.
const WITHHELD: &str = "policy_remedy_parameter_invalid";

// ---- The game root.

/// Which rules the game root's `schedule.json` holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rules {
    /// The provider's rule alone, due at every evaluation: its dispatch carries its parameters.
    Provider,
    /// The blocked rule, due at every evaluation, and the provider's, never due by itself: a
    /// blocked result opens a round that requests the provider.
    Round,
}

/// A trigger true at every evaluation.
fn due(spec: &mut Value) {
    spec["trigger"] = json!({
        "kind": "clock",
        "schedule": {"kind": "interval", "clock_source": {"kind": "local"}, "every_ms": 1,
                     "anchor_ms": 0}
    });
}

/// The game root's `schedule.json` of `rules`, the provider's rule at `sink_priority`, every rule
/// producing into pool A, with room in the activity window for every run of a test.
fn schedule(rules: Rules, sink_priority: u64) -> Value {
    let mut sink = rule(SINK_TASK, SINK_TASK, sink_priority, Some(POOL_A));
    let mut specs = match rules {
        Rules::Provider => {
            due(&mut sink);
            vec![sink]
        }
        Rules::Round => {
            let mut blocked = rule(BLOCKED_TASK, BLOCKED_TASK, 100, Some(POOL_A));
            due(&mut blocked);
            sink["trigger"] = sink["feedback_stop"].clone();
            vec![blocked, sink]
        }
    };
    for spec in &mut specs {
        spec["loop_budget"]["window_iteration_limit"] = json!(8);
        // SCH-M ED-2: after its first run a task reserves its expected duration E, its run plus
        // the 300 000 ms margin; one hour holds every run of a test (as `gate_442_rem1`).
        spec["loop_budget"]["max_runtime_ms"] = json!(3_600_000);
    }
    let mut activity = profiles("", Some(POOL_A));
    for profile in &mut activity {
        profile["max_window_iterations"] = json!(8);
    }
    json!({
        "schema_version": "actingcommand.schedule.v1",
        "requires": [],
        "rules": specs,
        "pools": [pool(POOL_A)],
        "activity": activity,
        "timeline": [],
        "held": []
    })
}

/// The provider's `provides`: `cap_x`, not irreversible, with `param_p` of `options` and
/// `default`.
fn provides(options: &[&str], default: &str) -> Value {
    json!([{"capability": CAPABILITY, "irreversible": false, "parameters": [
        {"name": PARAMETER, "options": options, "default": default}
    ]}])
}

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

/// Sets the modification time of the two declaration files of the package in `directory`, the
/// files the workbench's check compares.
fn set_declaration_times(directory: &Path, when: SystemTime) {
    set_time(&directory.join("control.json"), when);
    set_time(
        &directory
            .join("resources")
            .join("operations")
            .join("resources.json"),
        when,
    );
}

/// Places the provider's package in its directory of the game root `game`, whole, as a placement
/// writes a package: `param_p` declared with `options` and `default`, its declaration files'
/// modification time `when`.
fn place_sink(game: &Path, options: &[&str], default: &str, when: SystemTime) {
    let directory = game.join(SINK_TASK);
    write_package(
        &directory,
        SINK_TASK,
        None,
        Some(provides(options, default)),
    );
    set_declaration_times(&directory, when);
}

/// Places the game root of `rules` below `packs`: its bundle, its `schedule.json` and its
/// packages, each in the directory the bundle names for it, every declaration file's time `at(0)`;
/// the provider declares [`OPTIONS`], its default `opt_1`.
fn place_game_root(packs: &Path, rules: Rules) {
    let game = packs.join(GAME_A);
    let packages: &[&str] = match rules {
        Rules::Provider => &[SINK_TASK],
        Rules::Round => &[BLOCKED_TASK, SINK_TASK],
    };
    write_json(
        &game.join("bundle.json"),
        &bundle(GAME_A, SERVER_A, packages),
    );
    write_json(&game.join("schedule.json"), &schedule(rules, 50));
    if rules == Rules::Round {
        let blocked = game.join(BLOCKED_TASK);
        write_package(
            &blocked,
            BLOCKED_TASK,
            Some(json!({"need": NEED, "capabilities": [CAPABILITY], "default": [CAPABILITY]})),
            None,
        );
        set_declaration_times(&blocked, at(0));
    }
    place_sink(&game, &OPTIONS, "opt_1", at(0));
}

/// REMEDY-FILES: writes the blocked rule's package in its directory of the game root `game`, its
/// remedy `remedy`, which stands in the package's task document alone; that document's
/// modification time is `when`. The bytes and the times of the two declaration files the workbench
/// compares are always the same.
fn place_blocked(game: &Path, remedy: Value, when: SystemTime) {
    let directory = game.join(BLOCKED_TASK);
    write_package(&directory, BLOCKED_TASK, Some(remedy), None);
    set_declaration_times(&directory, at(0));
    set_time(&task_document(game), when);
}

/// REMEDY-FILES: the task document of the blocked rule's package in the game root `game`.
fn task_document(game: &Path) -> PathBuf {
    game.join(BLOCKED_TASK)
        .join("resources")
        .join("operations")
        .join("task")
        .join("task.json")
}

/// REMEDY-FILES: the length and the modification time of the file at `path`.
fn length_and_time(path: &Path) -> (u64, SystemTime) {
    let metadata = fs::metadata(path).expect("the file's metadata");
    let time = metadata.modified().expect("the file's modification time");
    (metadata.len(), time)
}

/// The fixture's facts: the one instance bound to game A on server A, able to run the Runtime's
/// package operation, and no recorded outcome.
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

/// A person's value `value` for `param_p` of `cap_x` on the fixture instance, the record
/// `session.remedy.choices` observed at `observed_at_unix_ms`.
fn choice_record(value: &str, observed_at_unix_ms: u64) -> FactRecord {
    let token = |name: &str| FactScalar::String(name.to_owned());
    FactRecord {
        scope: FactScope::Instance {
            instance_id: INSTANCE.to_owned(),
        },
        key: "session.remedy.choices".to_owned(),
        content: FactContent::Inline {
            value: ContractFactValue::RecordList(vec![BTreeMap::from([
                ("row".to_owned(), token("parameter")),
                ("capability".to_owned(), token(CAPABILITY)),
                ("parameter".to_owned(), token(PARAMETER)),
                ("value".to_owned(), token(value)),
            ])]),
        },
        observed_at_unix_ms,
        expires_at_unix_ms: None,
        ttl_policy: None,
        confidence_milli: 1_000,
        source_detector: "agent.fixture".to_owned(),
        // One snapshot per observation: a second value under the first's snapshot id is refused
        // (`fact_source_snapshot_identity_conflict`).
        source_snapshot_id: format!("snapshot:placer-remedy-choices:{observed_at_unix_ms}"),
        schema_version: "fact.v1".to_owned(),
        resource_bundle_hash: "a".repeat(64),
        invalidate_on: Vec::new(),
    }
}

/// Fix round 1: the configuration's file layer of one key, the section's
/// `scheduling.remedy.choices` (every instance's rows): `value` for `param_p` of `cap_x`.
fn configured_choice(value: &str) -> Vec<ConfigParameter> {
    let rows = json!([{"row": "parameter", "capability": CAPABILITY, "parameter": PARAMETER,
                       "value": value}]);
    vec![ConfigParameter {
        key: REMEDY_CHOICES.to_owned(),
        value: FactScalar::String(rows.to_string()),
        source: ConfigParameterSource::Explicit,
        settable: false,
    }]
}

// ---- The device.

/// The device: `home` until the run's tap, then the page the test chose for the run.
struct Screen {
    taps_before: Arc<AtomicUsize>,
    after_tap: Arc<std::sync::Mutex<[u8; 3]>>,
}

impl Screen {
    fn install(state: &FakeState) -> Self {
        let taps_before = Arc::new(AtomicUsize::new(0));
        let after_tap = Arc::new(std::sync::Mutex::new(RESULT));
        let (before, after) = (Arc::clone(&taps_before), Arc::clone(&after_tap));
        *state.pixel_script.lock().expect("pixel script") =
            Some(Arc::new(move |_: usize, inputs: usize| {
                let page = if inputs <= before.load(Ordering::Acquire) {
                    HOME
                } else {
                    *after.lock().expect("the page after the tap")
                };
                vec![(0, page)]
            }));
        Self {
            taps_before,
            after_tap,
        }
    }

    /// The next run starts on `home` and its tap shows `page`.
    fn next(&self, state: &FakeState, page: [u8; 3]) {
        self.taps_before
            .store(state.input_count.load(Ordering::Acquire), Ordering::Release);
        *self.after_tap.lock().expect("the page after the tap") = page;
    }
}

// ---- The fixture.

struct Scene {
    _state_root: TempDir,
    packs: TempDir,
    /// The recognition maintenance package bound to the instance, outside the game root, with
    /// the directory that holds it, when the scene binds one.
    recognition: Option<(TempDir, PathBuf)>,
    device: Arc<FakeState>,
    screen: Screen,
    clock: Arc<ManualRuntimeClock>,
    host: RuntimeHost,
}

impl Scene {
    /// A composer-mode host over the game root of `rules`, its clock at the fixture's time, with
    /// the recognition maintenance package of `gate_384_d2s4` bound to the instance when
    /// `recognition`; nothing is composed before its first cycle.
    fn start(rules: Rules, recognition: bool) -> Self {
        Self::start_with(rules, recognition, Vec::new())
    }

    /// Fix round 1: [`Self::start`], with the configuration's file layer `parameters` when there
    /// are any (every other key at its shipped default, as without them).
    fn start_with(rules: Rules, recognition: bool, mut parameters: Vec<ConfigParameter>) -> Self {
        let state_root = TempDir::new().expect("state root");
        let packs = TempDir::new().expect("standard-pack root");
        place_game_root(packs.path(), rules);
        let recognition = recognition.then(|| {
            let aside = TempDir::new().expect("the recognition package's directory");
            let package = aside.path().join("recognition.zip");
            fs::write(&package, recognition_package(false)).expect("write the recognition package");
            (aside, package)
        });
        let device = Arc::new(FakeState::default());
        let screen = Screen::install(&device);
        let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
        let mut host_config = config(&state_root)
            .with_policy_inputs(PolicyInputSnapshot::new(facts(), policy_resources()))
            .with_runtime_clock(clock.clone())
            .with_standard_packs_root(Some(packs.path().to_owned()))
            .with_standard_pack_schedule(true);
        if let Some((_, package)) = &recognition {
            host_config = host_config.with_recognition_packages(BTreeMap::from([(
                INSTANCE.to_owned(),
                package.clone(),
            )]));
        }
        if !parameters.is_empty() {
            actingcommand_runtime_config::annotate_settable(&mut parameters)
                .expect("every key is in the key table");
            host_config = host_config.with_config_manifest(RuntimeConfigManifest {
                subsystems: Vec::new(),
                parameters,
            });
        }
        let host = RuntimeHost::start(
            host_config,
            Arc::new(
                FakeProvider::one(INSTANCE, instance_id(), Arc::clone(&device))
                    .fixture_simulation(),
            ),
        )
        .expect("start the composer-mode host");
        Self {
            _state_root: state_root,
            packs,
            recognition,
            device,
            screen,
            clock,
            host,
        }
    }

    /// The game root.
    fn game(&self) -> PathBuf {
        self.packs.path().join(GAME_A)
    }

    /// The bound recognition maintenance package's location.
    fn recognition_package(&self) -> PathBuf {
        self.recognition
            .as_ref()
            .map(|(_, package)| package.clone())
            .expect("a scene that binds a recognition package")
    }

    /// The host's capacity at the clock's time, as its capacity monitor samples it.
    fn sample_capacity(&self) {
        self.host
            .capacity_sampler_for_test()
            .expect("capacity owner")()
        .expect("capacity sample");
    }

    /// One full evaluation at `at`, the Runtime clock moved there first; its cycle runs the
    /// scheduler workbench's check first, at most once per `INTERVAL_MS` of the clock.
    fn evaluate(&self, at: u64, seed: u64) -> PolicyEvaluation {
        advance_manual_clock_to(&self.clock, at);
        self.sample_capacity();
        self.host
            .evaluate_policy_cycle_with_test_inputs(
                &facts(),
                &resources(&[POOL_A]),
                EvaluationTime {
                    unix_ms: at,
                    monotonic_ms: at,
                },
                seed,
                PolicyTrigger::FactsChanged,
            )
            .unwrap_or_else(|error| panic!("evaluate the policy at {at}: {error}"))
            .evaluation
            .expect("a full evaluation")
    }

    /// The request of `task_id`'s package, at the place the composed procedure binds it.
    fn request(&self, task_id: &str) -> ContainedTaskRequest {
        ContainedTaskRequest::new(self.game().join(task_id).to_string_lossy().into_owned())
            .expect("contained task request")
    }

    /// Evaluates at `at`, then admits the dispatch of `task_id` it must select, runs its package
    /// with the device showing `page` after the tap, and settles the successful run.
    fn evaluate_and_run(
        &self,
        at: u64,
        seed: u64,
        task_id: &str,
        page: [u8; 3],
    ) -> Box<PolicyRunContext> {
        let evaluation = self.evaluate(at, seed);
        let (intent, chain) = dispatched(&evaluation, task_id)
            .unwrap_or_else(|| panic!("a dispatch of {task_id}: {evaluation:#?}"));
        self.sample_capacity();
        let admission = PolicyAdmissionContext {
            fact_ledger_position: intent.input_ledger_position,
            fact_snapshot_id: intent.fact_snapshot_id.clone(),
            approval_fact_ids: BTreeSet::new(),
            fencing_owner_epoch: self.host.runtime_info().owner_epoch(),
            now_unix_ms: intent.prerequisites.evaluated_at_unix_ms,
        };
        let PolicyDispatchAdmission::Granted { context } = self
            .host
            .admit_scheduled_policy_dispatch(
                &intent,
                &chain,
                &admission,
                &self.request(&intent.task_id),
            )
            .unwrap_or_else(|error| panic!("admit {}: {error}", intent.task_id))
        else {
            panic!("expected one policy run context")
        };
        self.screen.next(&self.device, page);
        let receipt = self
            .host
            .run_scheduled_contained_task(&context, &self.request(&intent.task_id))
            .expect("the scheduled run");
        assert_eq!(
            receipt.state(),
            RuntimeReceiptState::Completed,
            "{receipt:?}"
        );
        self.host
            .complete_scheduled_policy_run(&context, &receipt)
            .expect("the run settles");
        context
    }

    /// The instance's goal page, as a client reads it.
    fn view(&self) -> GoalView {
        let mut client = TestClient::connect(&self.host);
        let request = client.request(RuntimeOperation::GoalView {
            instance_alias: INSTANCE.to_owned(),
        });
        let receipt = client.send(&request);
        assert_eq!(receipt.outcome().code().as_str(), VIEWED, "{receipt:?}");
        let Some(RuntimeResult::GoalViewed { view }) = receipt.result() else {
            panic!("a goal view: {receipt:?}");
        };
        (**view).clone()
    }

    /// The remedy table in effect.
    fn table(&self) -> crate::remedy::BuiltTable {
        self.host
            .remedy_table_for_test()
            .expect("the policy host")
            .expect("the remedy table")
    }

    /// REMEDY-FILES: how many remedy tables were built, and how many times the interval had their
    /// packages' files compared.
    fn counts(&self) -> TableCounts {
        self.host
            .remedy_table_counts_for_test()
            .expect("the policy host")
    }

    /// The hash of the active catalogue.
    fn catalog_hash(&self) -> String {
        self.host
            .active_policy_catalog()
            .expect("read the active catalog")
            .expect("an active catalog")
            .catalog_hash()
            .to_owned()
    }

    /// How many catalogues were activated.
    fn activations(&self) -> usize {
        self.host
            .query_persisted_events_for_test(EventQuery {
                event_type: Some(EventType::CatalogActivated),
                ..EventQuery::default()
            })
            .expect("ledger records")
            .len()
    }

    /// The recognition maintenance package the host holds bound to the instance.
    fn binding(&self) -> crate::fact_refresh::FactRefreshBinding {
        self.host
            .fact_refresh_binding_for_test(INSTANCE)
            .expect("the bindings")
            .expect("the instance's binding")
    }

    /// Fix round 1: the instance's card, the schedule explanation with candidates that
    /// `ac_schedule` reads for it.
    fn card(&self) -> ScheduleExplanationInstance {
        let mut client = TestClient::connect(&self.host);
        let request = client.request(RuntimeOperation::ScheduleExplanation {
            instance: Some(INSTANCE.to_owned()),
            candidates: true,
            with_paused_tasks: false,
        });
        let receipt = client.send(&request);
        assert_eq!(
            receipt.state(),
            RuntimeReceiptState::Completed,
            "{receipt:?}"
        );
        let Some(RuntimeResult::ScheduleExplanation { explanation }) = receipt.result() else {
            panic!("a schedule explanation: {:?}", receipt.result());
        };
        let RuntimeScheduleExplanation { instances, .. } = (**explanation).clone();
        let [entry] = instances.as_slice() else {
            panic!("one entry for the instance: {instances:#?}");
        };
        entry.clone()
    }

    fn close(self) {
        self.host.close().expect("close the composer-mode host");
    }
}

/// REMEDY-FILES: a scene with a recorded stop: the blocked rule's package, its remedy without a
/// default and its task document's time `at(0)`, ran at the fixture's time and ended blocked, and
/// the evaluation two seconds later stopped its round for a person. The remedy table was built
/// once, at the fixture's time. The blocked run is answered beside it.
fn stopped_scene(parameters: Vec<ConfigParameter>) -> (Scene, Box<PolicyRunContext>) {
    let scene = Scene::start_with(Rules::Round, false, parameters);
    place_blocked(
        &scene.game(),
        json!({"need": NEED, "capabilities": [CAPABILITY]}),
        at(0),
    );
    let blocked = scene.evaluate_and_run(POLICY_NOW_UNIX_MS, 7, BLOCKED_TASK, PAGE_B);
    assert_stopped(&scene.evaluate(POLICY_NOW_UNIX_MS + 2_000, 8));
    (scene, blocked)
}

/// REMEDY-FILES: in `evaluation` the blocked task waits with its round's stop and nothing is
/// dispatched.
fn assert_stopped(evaluation: &PolicyEvaluation) {
    assert!(
        dispatched(evaluation, BLOCKED_TASK).is_none(),
        "{evaluation:#?}"
    );
    assert!(
        dispatched(evaluation, SINK_TASK).is_none(),
        "{evaluation:#?}"
    );
    let reasons = decision_reasons(evaluation, BLOCKED_TASK);
    assert!(
        reasons
            .iter()
            .any(|reason| reason.code().as_str() == UNCHOSEN),
        "{reasons:?}"
    );
}

/// REMEDY-FILES: when the instance may run its next dispatch after the run of `context`.
fn next_eligible(context: &PolicyRunContext) -> u64 {
    context.admission().activity.next_eligible_unix_ms
}

/// REMEDY-FILES: `counts` with `built` more tables built and `compared` more comparisons.
fn more(counts: TableCounts, built: u64, compared: u64) -> TableCounts {
    TableCounts {
        built: counts.built + built,
        compared: counts.compared + compared,
    }
}

// The evaluation's dispatch of `task_id` with its reason chain, if it has one.
fn dispatched(
    evaluation: &PolicyEvaluation,
    task_id: &str,
) -> Option<(DispatchIntent, DecisionReasonChain)> {
    let intent = evaluation
        .dispatch_intents
        .iter()
        .find(|intent| intent.task_id == task_id && intent.instance_id == INSTANCE)?
        .clone();
    let chain = evaluation
        .reason_chains
        .iter()
        .find(|chain| chain.id == intent.reason_chain_id)
        .expect("the intent's reason chain")
        .clone();
    Some((intent, chain))
}

// The provider's dispatch in `evaluation`, which it must select.
fn sink_chain(evaluation: &PolicyEvaluation) -> DecisionReasonChain {
    dispatched(evaluation, SINK_TASK)
        .unwrap_or_else(|| panic!("the provider's dispatch: {evaluation:#?}"))
        .1
}

// The `run_parameters` of the chain's `policy_dispatch_parameters`, if it carries one.
fn run_parameters(chain: &DecisionReasonChain) -> Option<Value> {
    chain
        .reasons
        .iter()
        .find(|reason| reason.outcome.code().as_str() == PARAMETERS)
        .and_then(|reason| reason.outcome.value("run_parameters").cloned())
}

// The `run_parameters` of a dispatch whose `param_p` is `value`, the package's default.
fn by_default(value: &str) -> Value {
    json!([{"parameter_name": PARAMETER, "parameter_value": value, "remedy_source": "package"}])
}

// The reasons of the evaluation's decision of `task_id` on the fixture instance.
fn decision_reasons(evaluation: &PolicyEvaluation, task_id: &str) -> Vec<Outcome> {
    evaluation
        .decisions
        .iter()
        .filter(|decision| {
            decision.task_id == task_id && decision.instance_id.as_deref() == Some(INSTANCE)
        })
        .flat_map(|decision| decision.reasons.iter().map(|reason| reason.outcome.clone()))
        .collect()
}

// The outcome's value of `key` as text.
fn text<'a>(outcome: &'a Outcome, key: &str) -> Option<&'a str> {
    outcome.value(key).and_then(Value::as_str)
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

// The provider's one parameter as the goal page lists it.
fn sink_parameter(view: &GoalView) -> &GoalRemedyParameter {
    let [parameter] = view.remedy_parameters.as_slice() else {
        panic!("one remedy parameter: {view:?}");
    };
    assert_eq!(
        (
            parameter.task_id.as_str(),
            parameter.capability.as_str(),
            parameter.parameter_name.as_str()
        ),
        (SINK_TASK, CAPABILITY, PARAMETER),
        "{view:?}"
    );
    parameter
}

// Fix round 1: the `run_parameters` of a dispatch whose `param_p` is `value`, stored in `source`.
fn stored(value: &str, source: &str) -> Value {
    json!([{"parameter_name": PARAMETER, "parameter_value": value, "remedy_source": source}])
}

// Fix round 1: in `evaluation` the provider is not dispatched; its decision carries
// `policy_remedy_parameter_invalid` naming the provider, `source`, `cap_x` and `param_p`, and
// nothing else; the instance's card shows that reason for it. The card row's start, which an
// unchanged reason keeps from one evaluation to the next.
fn assert_withheld(scene: &Scene, evaluation: &PolicyEvaluation, source: &str) -> u64 {
    assert!(
        dispatched(evaluation, SINK_TASK).is_none(),
        "{evaluation:#?}"
    );
    let expected = json!({"task_id": SINK_TASK, "remedy_source": source,
                          "capability": CAPABILITY, "parameter_name": PARAMETER});
    let reasons = decision_reasons(evaluation, SINK_TASK);
    let withheld = reasons
        .iter()
        .find(|reason| reason.code().as_str() == WITHHELD)
        .unwrap_or_else(|| panic!("the provider is withheld: {reasons:?}"));
    assert_eq!(Some(withheld.values()), expected.as_object(), "{withheld}");
    let card = scene.card();
    assert_eq!(
        card.not_running.task_id.as_deref(),
        Some(SINK_TASK),
        "{card:#?}"
    );
    assert_eq!(card.not_running.why.code().as_str(), WITHHELD, "{card:#?}");
    assert_eq!(
        Some(card.not_running.why.values()),
        expected.as_object(),
        "{card:#?}"
    );
    card.not_running.since_unix_ms
}

// ---- Tests.

// Work order, test 1 (rulings 1 to 3): the provider's package is placed again, its parameter with
// a fourth option and its default moved to it; the catalogue's hash does not change. The
// evaluation of the workbench's next check builds the remedy table again: the provider's
// dispatch carries the new default, and the goal page lists the four options, the new default and
// the value in effect. Nothing is activated. On the build before the slice the table stays the
// one of the first evaluation (same catalogue, same procedure manifest, no round open), so the
// dispatch carries `opt_1` and the page lists three options: the second half fails there.
#[test]
fn placer_h1_a_package_placed_without_a_new_catalogue_is_read_at_the_next_check() {
    let scene = Scene::start(Rules::Provider, false);
    let first = scene.evaluate(POLICY_NOW_UNIX_MS, 7);
    assert_eq!(
        run_parameters(&sink_chain(&first)),
        Some(by_default("opt_1"))
    );
    let view = scene.view();
    let listed = sink_parameter(&view);
    assert_eq!(listed.options, strings(&OPTIONS));
    assert_eq!(listed.default_option, "opt_1");
    assert_eq!(listed.parameter_value.as_deref(), Some("opt_1"));
    assert_eq!(listed.remedy_source.as_deref(), Some("package"));
    let catalog = scene.catalog_hash();
    assert_eq!(
        scene.activations(),
        1,
        "the first check composes and activates"
    );

    place_sink(
        &scene.game(),
        &["opt_1", "opt_2", "opt_3", "opt_4"],
        "opt_4",
        at(10),
    );
    let next = scene.evaluate(POLICY_NOW_UNIX_MS + INTERVAL_MS, 8);
    assert_eq!(
        scene.catalog_hash(),
        catalog,
        "the catalogue's hash is the same"
    );
    assert_eq!(scene.activations(), 1, "nothing is activated");
    assert_eq!(
        run_parameters(&sink_chain(&next)),
        Some(by_default("opt_4")),
        "the dispatch carries the new default"
    );
    let view = scene.view();
    let listed = sink_parameter(&view);
    assert_eq!(
        listed.options,
        strings(&["opt_1", "opt_2", "opt_3", "opt_4"])
    );
    assert_eq!(listed.default_option, "opt_4");
    assert_eq!(listed.parameter_value.as_deref(), Some("opt_4"));
    assert_eq!(listed.remedy_source.as_deref(), Some("package"));
    assert_eq!(scene.table().catalog_hash(), catalog);
    scene.close();
}

// Work order, test 2 (ruling 3): a person's value `opt_2` for the provider's parameter is stored
// while the package declares it; the package is then placed again without `opt_2`, its default
// `opt_4`. The value stays the person's: at the next check the blocked task's result opens a
// round, and the round stops for a person with the existing `policy_remedy_unchosen`
// (`parameter_invalid`, its source the stored record, the capability), the provider not
// requested; the goal page lists the new options and default and no value in effect.
#[test]
fn placer_h2_a_stored_value_naming_a_removed_option_stays_and_stops_the_round_unchosen() {
    let scene = Scene::start(Rules::Round, false);
    scene.evaluate(POLICY_NOW_UNIX_MS, 7);
    let written_at = POLICY_NOW_UNIX_MS + 1_000;
    advance_manual_clock_to(&scene.clock, written_at);
    scene
        .host
        .publish_fact(choice_record("opt_2", written_at))
        .expect("the person's value, an option the package declares");

    place_sink(&scene.game(), &["opt_1", "opt_3", "opt_4"], "opt_4", at(10));
    let checked_at = POLICY_NOW_UNIX_MS + INTERVAL_MS;
    let blocked = scene.evaluate_and_run(checked_at, 8, BLOCKED_TASK, PAGE_B);
    let round = blocked.decision_id().to_owned();

    let stopped = scene.evaluate(checked_at + 2_000, 9);
    assert!(dispatched(&stopped, BLOCKED_TASK).is_none(), "{stopped:#?}");
    assert!(dispatched(&stopped, SINK_TASK).is_none(), "{stopped:#?}");
    let reasons = decision_reasons(&stopped, BLOCKED_TASK);
    let stop = reasons
        .iter()
        .find(|reason| reason.code().as_str() == UNCHOSEN)
        .unwrap_or_else(|| panic!("the round stops for a person: {reasons:?}"));
    assert_eq!(text(stop, "remedy_problem"), Some("parameter_invalid"));
    assert_eq!(text(stop, "remedy_source"), Some("target"));
    assert_eq!(text(stop, "capability"), Some(CAPABILITY));
    assert_eq!(text(stop, "need"), Some(NEED));
    assert_eq!(text(stop, "decision_id"), Some(round.as_str()));

    let view = scene.view();
    let listed = sink_parameter(&view);
    assert_eq!(listed.options, strings(&["opt_1", "opt_3", "opt_4"]));
    assert_eq!(listed.default_option, "opt_4");
    assert_eq!(listed.parameter_value, None, "no value in effect");
    assert_eq!(listed.remedy_source, None);
    scene.close();
}

// Work order, test 3 (ruling 5): a check that finds nothing changed (a placement that changes
// nothing writes nothing) keeps the remedy table the first evaluation built, its build time
// included, and activates nothing; the dispatch carries the default as before.
#[test]
fn placer_h3_a_check_that_finds_nothing_changed_keeps_the_table_built_before() {
    let scene = Scene::start(Rules::Provider, false);
    scene.evaluate(POLICY_NOW_UNIX_MS, 7);
    let built = scene.table();
    let next = scene.evaluate(POLICY_NOW_UNIX_MS + INTERVAL_MS, 8);
    assert_eq!(scene.table(), built, "the table is not built again");
    assert_eq!(scene.activations(), 1);
    assert_eq!(
        run_parameters(&sink_chain(&next)),
        Some(by_default("opt_1"))
    );
    scene.close();
}

// Work order, test 3 (ruling 5): a placement that changes the catalogue (the provider's rule at
// another priority) and the package activates a new catalogue at the next check, as before, and
// the table is the new catalogue's, read from the files as they are.
#[test]
fn placer_h4_a_placement_that_changes_the_catalogue_activates_it_as_before() {
    let scene = Scene::start(Rules::Provider, false);
    scene.evaluate(POLICY_NOW_UNIX_MS, 7);
    let before = scene.catalog_hash();
    let game = scene.game();
    write_json(&game.join("schedule.json"), &schedule(Rules::Provider, 60));
    set_time(&game.join("schedule.json"), at(10));
    place_sink(
        &game,
        &["opt_1", "opt_2", "opt_3", "opt_4"],
        "opt_4",
        at(10),
    );
    let next = scene.evaluate(POLICY_NOW_UNIX_MS + INTERVAL_MS, 8);
    assert_eq!(scene.activations(), 2, "a new catalogue is activated");
    let after = scene.catalog_hash();
    assert_ne!(after, before);
    assert_eq!(
        scene.table().catalog_hash(),
        after,
        "the new catalogue's table"
    );
    assert_eq!(
        run_parameters(&sink_chain(&next)),
        Some(by_default("opt_4"))
    );
    scene.close();
}

// Work order, the other row of ruling 1's table (ruling 2): the marks of the recognition
// maintenance package the start read are read again by the check that finds the game's packages
// changed. The placement replaces the recognition package by one that cannot be read and places
// the provider's package again: a cycle before the check reads nothing; at the check the binding
// keeps its location and binds no key (ruling 4: what cannot be read is no old copy kept).
#[test]
fn placer_h5_the_recognition_package_marks_are_read_again_at_the_check() {
    let scene = Scene::start(Rules::Provider, true);
    let read = Some((
        RECOGNITION_PACKAGE_ID.to_owned(),
        BTreeSet::from(["resource.k1".to_owned(), "resource.k2".to_owned()]),
    ));
    assert_eq!(scene.binding().marks, read, "read at the start");
    scene.evaluate(POLICY_NOW_UNIX_MS, 7);

    let package = scene.recognition_package();
    fs::write(&package, b"no package").expect("replace the recognition package");
    place_sink(
        &scene.game(),
        &["opt_1", "opt_2", "opt_3", "opt_4"],
        "opt_4",
        at(10),
    );
    scene.evaluate(POLICY_NOW_UNIX_MS + 1_000, 8);
    assert_eq!(
        scene.binding().marks,
        read,
        "a cycle between two checks reads nothing again"
    );
    scene.evaluate(POLICY_NOW_UNIX_MS + INTERVAL_MS, 9);
    let binding = scene.binding();
    assert_eq!(binding.path, package, "the binding keeps its location");
    assert_eq!(
        binding.marks, None,
        "a package that cannot be read binds no key"
    );
    scene.close();
}

// Fix round 1, ruling 1 (a person's choice): the provider's rule is due at every evaluation. A
// person's `opt_2` is stored while the package declares it, and the dispatch carries it. The
// package is then placed again without `opt_2`: from the workbench's next check on the provider is
// not dispatched by its own rule, its decision and the instance's card say
// `policy_remedy_parameter_invalid` (`remedy_source` `target`, `cap_x`, `param_p`), and the card's
// row keeps its start over the next evaluation: the reason is one standing reason, not one per
// evaluation. Once the person chooses `opt_3`, an option the package declares, the next
// evaluation dispatches the provider with it.
#[test]
fn placer_h6_a_stored_choice_naming_a_removed_option_withholds_the_providers_own_dispatch() {
    let scene = Scene::start(Rules::Provider, false);
    scene.evaluate(POLICY_NOW_UNIX_MS, 7);
    let written_at = POLICY_NOW_UNIX_MS + 1_000;
    advance_manual_clock_to(&scene.clock, written_at);
    scene
        .host
        .publish_fact(choice_record("opt_2", written_at))
        .expect("the person's value, an option the package declares");
    let chosen = scene.evaluate(POLICY_NOW_UNIX_MS + INTERVAL_MS, 8);
    assert_eq!(
        run_parameters(&sink_chain(&chosen)),
        Some(stored("opt_2", "target"))
    );

    place_sink(&scene.game(), &["opt_1", "opt_3", "opt_4"], "opt_4", at(10));
    let withheld = scene.evaluate(POLICY_NOW_UNIX_MS + 2 * INTERVAL_MS, 9);
    let since = assert_withheld(&scene, &withheld, "target");
    let still = scene.evaluate(POLICY_NOW_UNIX_MS + 3 * INTERVAL_MS, 10);
    assert_eq!(
        assert_withheld(&scene, &still, "target"),
        since,
        "one standing reason"
    );

    let chosen_again_at = POLICY_NOW_UNIX_MS + 3 * INTERVAL_MS + 1_000;
    advance_manual_clock_to(&scene.clock, chosen_again_at);
    scene
        .host
        .publish_fact(choice_record("opt_3", chosen_again_at))
        .expect("the person's value, an option the new package declares");
    let resolved = scene.evaluate(POLICY_NOW_UNIX_MS + 4 * INTERVAL_MS, 11);
    assert_eq!(
        run_parameters(&sink_chain(&resolved)),
        Some(stored("opt_3", "target")),
        "the provider runs again with the value chosen"
    );
    scene.close();
}

// Fix round 1, ruling 1 (a configuration row): the same with the section's
// `scheduling.remedy.choices` row `opt_2` in the configuration's file layer: the dispatch carries
// it, the placement without `opt_2` withholds the provider with `remedy_source` `configuration`
// over two evaluations, and placing the package again with `opt_2` declared lets the next
// evaluation dispatch it with the configured value.
#[test]
fn placer_h7_a_configuration_row_naming_a_removed_option_withholds_the_providers_own_dispatch() {
    let scene = Scene::start_with(Rules::Provider, false, configured_choice("opt_2"));
    let first = scene.evaluate(POLICY_NOW_UNIX_MS, 7);
    assert_eq!(
        run_parameters(&sink_chain(&first)),
        Some(stored("opt_2", "configuration"))
    );

    place_sink(&scene.game(), &["opt_1", "opt_3", "opt_4"], "opt_4", at(10));
    let withheld = scene.evaluate(POLICY_NOW_UNIX_MS + INTERVAL_MS, 8);
    let since = assert_withheld(&scene, &withheld, "configuration");
    let still = scene.evaluate(POLICY_NOW_UNIX_MS + 2 * INTERVAL_MS, 9);
    assert_eq!(
        assert_withheld(&scene, &still, "configuration"),
        since,
        "one standing reason"
    );

    place_sink(
        &scene.game(),
        &["opt_1", "opt_2", "opt_3", "opt_4"],
        "opt_4",
        at(20),
    );
    let resolved = scene.evaluate(POLICY_NOW_UNIX_MS + 3 * INTERVAL_MS, 10);
    assert_eq!(
        run_parameters(&sink_chain(&resolved)),
        Some(stored("opt_2", "configuration")),
        "the option declared again"
    );
    scene.close();
}

// Fix round 1, ruling 3: the recognition package cannot be read at the check that finds the
// provider's package changed, so the binding binds no key; the package is then written whole
// again, with no other change. A cycle before the next check reads nothing; the next check, which
// finds no package of the game changed, reads the binding again and binds its keys.
#[test]
fn placer_h8_a_binding_that_could_not_be_read_is_read_again_at_the_next_check() {
    let scene = Scene::start(Rules::Provider, true);
    let read = Some((
        RECOGNITION_PACKAGE_ID.to_owned(),
        BTreeSet::from(["resource.k1".to_owned(), "resource.k2".to_owned()]),
    ));
    assert_eq!(scene.binding().marks, read, "read at the start");
    scene.evaluate(POLICY_NOW_UNIX_MS, 7);

    let package = scene.recognition_package();
    fs::write(&package, b"no package").expect("a recognition package half written");
    place_sink(
        &scene.game(),
        &["opt_1", "opt_2", "opt_3", "opt_4"],
        "opt_4",
        at(10),
    );
    scene.evaluate(POLICY_NOW_UNIX_MS + INTERVAL_MS, 8);
    assert_eq!(scene.binding().marks, None, "it could not be read");

    fs::write(&package, recognition_package(false)).expect("the recognition package written whole");
    scene.evaluate(POLICY_NOW_UNIX_MS + INTERVAL_MS + 1_000, 9);
    assert_eq!(
        scene.binding().marks,
        None,
        "a cycle between two checks reads nothing again"
    );
    scene.evaluate(POLICY_NOW_UNIX_MS + 2 * INTERVAL_MS, 10);
    let binding = scene.binding();
    assert_eq!(binding.path, package, "the binding keeps its location");
    assert_eq!(binding.marks, read, "read again at the next check");
    scene.close();
}

// REMEDY-FILES, the first gate: a stop is recorded and no file changes. At each interval the files
// are compared, once, and the table is not built again; the interval runs from the last
// comparison, so an evaluation between two of them compares nothing. The stop stays.
#[test]
fn placer_f1_at_the_interval_unchanged_files_are_compared_and_the_table_is_kept() {
    let (scene, _) = stopped_scene(Vec::new());
    let start = scene.counts();
    for (seconds, seed, compared) in [(58, 9, 0), (60, 10, 1), (90, 11, 1), (120, 12, 2)] {
        assert_stopped(&scene.evaluate(POLICY_NOW_UNIX_MS + seconds * 1_000, seed));
        assert_eq!(
            scene.counts(),
            more(start, 0, compared),
            "{seconds} s after the build"
        );
    }
    scene.close();
}

// REMEDY-FILES: a stop is recorded and the blocked package's task document alone is changed in
// place: its remedy gains a default, which makes the document longer; its modification time is
// set to the one it had, so the length alone tells the change. The two files the workbench
// compares are as they were, so it marks nothing. Before the interval the stop stands and nothing
// is read; the first evaluation past it compares the files, builds the table again and lifts the
// stop (the remedy's inputs are others), so the blocked task follows its own rule; blocked again,
// its round requests the provider by the package's new default.
#[test]
fn placer_f2_a_changed_task_document_is_read_at_the_interval_and_the_stop_follows_it() {
    let (scene, blocked) = stopped_scene(Vec::new());
    let start = scene.counts();
    let document = task_document(&scene.game());
    let (length, time) = length_and_time(&document);
    place_blocked(
        &scene.game(),
        json!({"need": NEED, "capabilities": [CAPABILITY], "default": [CAPABILITY]}),
        at(0),
    );
    let (longer, same_time) = length_and_time(&document);
    assert!(longer > length, "another length: {longer}, {length}");
    assert_eq!(same_time, time, "the same modification time");
    assert_stopped(&scene.evaluate(POLICY_NOW_UNIX_MS + 30_000, 9));
    assert_eq!(scene.counts(), start, "before the interval");

    let past = next_eligible(&blocked).max(POLICY_NOW_UNIX_MS + INTERVAL_MS);
    let again = scene.evaluate_and_run(past, 10, BLOCKED_TASK, PAGE_B);
    assert_eq!(scene.counts(), more(start, 1, 1), "compared, then built");

    let requesting = scene.evaluate(next_eligible(&again), 11);
    let (_, chain) = dispatched(&requesting, SINK_TASK)
        .unwrap_or_else(|| panic!("the round requests its remedy: {requesting:#?}"));
    let requested = chain
        .reasons
        .iter()
        .map(|reason| &reason.outcome)
        .find(|outcome| outcome.code().as_str() == REQUESTED)
        .unwrap_or_else(|| panic!("a request: {chain:?}"));
    assert_eq!(text(requested, "decision_id"), Some(again.decision_id()));
    assert_eq!(text(requested, "remedy_source"), Some("package"));
    scene.close();
}

// REMEDY-FILES: a stop is recorded and a package gains a file, then loses it, its other files as
// they were: each has the table built again at the next interval, and an interval between them
// that finds nothing changed keeps it.
#[test]
fn placer_f3_a_file_more_or_less_in_a_package_has_the_table_built_at_the_interval() {
    let (scene, _) = stopped_scene(Vec::new());
    let start = scene.counts();
    let added = scene
        .game()
        .join(SINK_TASK)
        .join("resources")
        .join("notes.txt");
    fs::write(&added, b"a note").expect("add a file to the package");
    assert_stopped(&scene.evaluate(POLICY_NOW_UNIX_MS + INTERVAL_MS, 9));
    assert_eq!(scene.counts(), more(start, 1, 1), "a file more");
    assert!(
        scene.table().unreadable.is_empty(),
        "the package with the file still reads"
    );
    assert_stopped(&scene.evaluate(POLICY_NOW_UNIX_MS + 2 * INTERVAL_MS, 10));
    assert_eq!(scene.counts(), more(start, 1, 2), "nothing changed since");
    fs::remove_file(&added).expect("take the file out again");
    assert_stopped(&scene.evaluate(POLICY_NOW_UNIX_MS + 3 * INTERVAL_MS, 11));
    assert_eq!(scene.counts(), more(start, 2, 3), "a file less");
    scene.close();
}

// REMEDY-FILES: the workbench's mark is as before. A stop is recorded and the interval is an hour;
// the provider's package is placed again with a fourth option. The evaluation of the workbench's
// next check, a minute after the build, builds the table at once, with no comparison, and the goal
// page lists the four options.
#[test]
fn placer_f4_the_workbenchs_mark_has_the_table_built_before_the_interval() {
    let (scene, _) = stopped_scene(vec![ConfigParameter {
        key: SUSPENSION_LIFT_CHECK_MIN_INTERVAL_MS.to_owned(),
        value: FactScalar::DurationMs(3_600_000),
        source: ConfigParameterSource::Explicit,
        settable: false,
    }]);
    let start = scene.counts();
    let options = ["opt_1", "opt_2", "opt_3", "opt_4"];
    place_sink(&scene.game(), &options, "opt_4", at(10));
    assert_stopped(&scene.evaluate(POLICY_NOW_UNIX_MS + 58_000, 9));
    assert_eq!(scene.counts(), start, "before the workbench's check");
    scene.evaluate(POLICY_NOW_UNIX_MS + INTERVAL_MS, 10);
    assert_eq!(scene.counts(), more(start, 1, 0), "built by the mark alone");
    assert_eq!(sink_parameter(&scene.view()).options, strings(&options));
    scene.close();
}

// REMEDY-FILES: a stop is recorded and the blocked package's task document alone is changed in
// place, to one of the same length: its remedy names another need of as many letters. Its
// modification time, set to another fixed one, alone tells the change: the interval compares the
// files and builds the table again, which holds the new need.
#[test]
fn placer_f5_a_file_of_another_time_alone_has_the_table_built_at_the_interval() {
    let (scene, _) = stopped_scene(Vec::new());
    let start = scene.counts();
    let document = task_document(&scene.game());
    let (length, time) = length_and_time(&document);
    let other = "need_b";
    place_blocked(
        &scene.game(),
        json!({"need": other, "capabilities": [CAPABILITY]}),
        at(10),
    );
    let (same_length, later) = length_and_time(&document);
    assert_eq!(same_length, length, "the same length");
    assert_ne!(later, time, "another modification time");
    scene.evaluate(POLICY_NOW_UNIX_MS + INTERVAL_MS, 9);
    assert_eq!(scene.counts(), more(start, 1, 1), "compared, then built");
    let needs = scene
        .table()
        .table
        .remedies
        .iter()
        .map(|remedy| remedy.need.clone())
        .collect::<Vec<_>>();
    assert_eq!(needs, strings(&[other]), "the document as it is now");
    scene.close();
}

// REMEDY-FILES: a comparison that passes its limit counts as files that cannot be listed. A stop
// is recorded and no file changes. With a limit of no time at all the interval's comparison lists
// nothing and the table is built again, every package read; with the product's limit again, the
// next interval's comparison finds nothing changed and keeps it.
#[test]
fn placer_f6_a_comparison_past_its_limit_has_the_table_built() {
    let (scene, _) = stopped_scene(Vec::new());
    let start = scene.counts();
    scene
        .host
        .set_remedy_comparison_budget_for_test(Some(Duration::ZERO))
        .expect("the policy host");
    assert_stopped(&scene.evaluate(POLICY_NOW_UNIX_MS + INTERVAL_MS, 9));
    assert_eq!(scene.counts(), more(start, 1, 1), "past its limit: built");
    assert!(scene.table().unreadable.is_empty(), "every package reads");
    scene
        .host
        .set_remedy_comparison_budget_for_test(None)
        .expect("the policy host");
    assert_stopped(&scene.evaluate(POLICY_NOW_UNIX_MS + 2 * INTERVAL_MS, 10));
    assert_eq!(scene.counts(), more(start, 1, 2), "within it: kept");
    scene.close();
}
