// SPDX-License-Identifier: AGPL-3.0-only

// #506 S3 (0.12.106; register §1.565; the coordinator's rulings of 11-29 in work order
// `rd-1123/brief-506-s3.md`; contracts/remedies.md section 4, "Schedule values"), host half: the
// host reads `spend_bounded` from a dispatch's `policy_dispatch_parameters` as a boolean schedule
// value and overlays it on the run's instance fact snapshots as
// `session.dispatch.schedule.spend_bounded`; a run of a task that does not opt in holds no such
// fact.
// - `s3_h1`: the reason's value read as a boolean, after the values before it; a reason without it
//   gives none.
// - `s3_h2`: a policy run of `gate_411_b8`'s catalog task (an hourly clock, producing one unit of
//   its pool, reserving nothing, no goal, no valued pool: nothing bounds what it spends), opted in:
//   its dispatch carries `spend_bounded` false and the run's overlay holds the boolean fact false
//   under the exact key; the same task without the opt-in: no `policy_dispatch_parameters` and no
//   such fact. The package is `gate_411_b8`'s one select step from `home` to `result`, its policy
//   reading no schedule value, so both runs complete.

use super::*;
use crate::fact_refresh::dispatch_schedule_values;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{FactContent, FactValue, InstanceFactContext, InstanceFactSnapshot};
use actingcommand_policy::{PolicyCode, PolicyEvaluation};
use serde_json::{Value, json};

// The fixture instance's configured game and server, which a policy run's package declares.
const GAME: &str = "fixture-game-a";
const SERVER: &str = "fixture-server-a";
const TASK: &str = "t_bounded";
const PROCEDURE: &str = "procedure.bounded";
const PACKAGE_ID: &str = "neutral.test.bounded";
const SCHEDULE_PREFIX: &str = "session.dispatch.schedule.";
/// The exact key a run reads the value under.
const SPEND_BOUNDED_KEY: &str = "session.dispatch.schedule.spend_bounded";
const HOME: [u8; 3] = [255, 0, 0];
const RESULT: [u8; 3] = [255, 255, 255];
const GREEN: [u8; 3] = [0, 255, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const HOUR_MS: u64 = 3_600_000;

// h1. A reason that carries `spend_bounded` (true or false) beside B8's `daily_remaining` and
// SS-6's `run_cap` is read as the boolean `spend_bounded` after them; a reason without it reads as
// before, with no such value.
#[test]
fn s3_h1_the_reasons_spend_bounded_is_read_as_a_boolean_schedule_value() {
    for bounded in [true, false] {
        let outcome = Outcome::new(PolicyCode::PolicyDispatchParameters)
            .daily_remaining(2_u32)
            .spend_bounded(bounded)
            .run_cap(6_i64);
        assert_eq!(
            dispatch_schedule_values(&outcome),
            vec![
                ("daily_remaining".to_owned(), FactValue::Integer(2)),
                ("run_cap".to_owned(), FactValue::Integer(6)),
                ("spend_bounded".to_owned(), FactValue::Boolean(bounded)),
            ]
        );
    }
    let without = Outcome::new(PolicyCode::PolicyDispatchParameters).run_cap(6_i64);
    assert_eq!(
        dispatch_schedule_values(&without),
        vec![("run_cap".to_owned(), FactValue::Integer(6))]
    );
}

// h2. The opted-in run: its dispatch carries `spend_bounded` false, and its overlay holds exactly
// one record under `session.dispatch.schedule.spend_bounded`, the boolean false. The run without
// the opt-in: its chain carries no `policy_dispatch_parameters` and its overlay no schedule value.
#[test]
fn s3_h2_an_opted_in_run_holds_the_boolean_fact_and_one_without_the_opt_in_none() {
    let (chain, overlaid) = policy_run(true);
    let told = parameters(&chain).unwrap_or_else(|| panic!("the dispatch's values: {chain:?}"));
    assert_eq!(told.value("spend_bounded"), Some(&json!(false)), "{told:?}");
    let bounded = overlaid
        .iter()
        .filter(|(key, _)| key == SPEND_BOUNDED_KEY)
        .map(|(_, value)| value.clone())
        .collect::<Vec<_>>();
    assert_eq!(bounded, [FactValue::Boolean(false)], "{overlaid:?}");

    let (chain, overlaid) = policy_run(false);
    assert!(parameters(&chain).is_none(), "{chain:?}");
    assert!(overlaid.is_empty(), "{overlaid:?}");
}

// ---- The package: `gate_411_b8`'s, its policy reading no schedule value.

// The package as an archive.
fn package_bytes() -> Vec<u8> {
    let page = |name: &str| format!("{GAME}/{name}");
    let space = json!({"width": 2, "height": 1});
    let slots = [(0, "slot/first"), (1, "slot/second")]
        .into_iter()
        .map(|(x, target)| {
            json!({
                "rect": {"x": x, "y": 0, "width": 1, "height": 1},
                "click": {"x": x, "y": 0, "width": 1, "height": 1},
                "targets": {"first": target}
            })
        })
        .collect::<Vec<_>>();
    let layout = json!({
        "id": "choices",
        "page_id": page("home"),
        "kind": "fixed_slots",
        "features": [{"name": "first", "value": "passed"}],
        "slots": slots
    });
    let control = json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": PACKAGE_ID,
        "execution_mode": "navigable_route",
        "game": GAME,
        "server": SERVER,
        "resolution": space.clone(),
        "entry_task_id": "task",
        "capture_interval_ms": 10,
        "step_timeout_ms": 600,
        "timeout_ms": 8000,
        "max_steps": 2
    });
    let task = json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": GAME,
        "server_scope": [SERVER],
        "coordinate_space": space.clone(),
        "target_page": "result",
        "candidate_layouts": [layout.clone()],
        "operations": [{
            "id": "pick",
            "from": "home",
            "to": "result",
            "expect_after": {"page_id": "result"},
            "guard": {
                "page_id": "home",
                "target_id": "guard/ready",
                "expected_rect": {"x": 1, "y": 0, "width": 1, "height": 1},
                "color_probe": "guard/ready"
            },
            "select": {"layout_id": "choices", "policy": {"path": "policies/first.json"}},
            "retryable": false
        }]
    });
    let policy = json!({
        "schema_version": "actingcommand.selection-policy.v1",
        "policy_id": "first",
        "applies_to": {
            "candidate_layout_id": "choices",
            "outcome_keys": {"selected": "slot_selected", "empty": "slot_empty",
                             "insufficient": "slot_insufficient",
                             "ambiguous": "slot_ambiguous", "unknown": "slot_unknown"}
        },
        "fields": [{"name": "first", "value_type": {"type": "boolean"}}],
        "facts": [],
        "gates": [
            {"gate_id": "first",
             "predicate": {"kind": "boolean_equals", "value": {"source": "field", "field": "first"},
                           "expected": true},
             "on_unknown": {"kind": "abort_evaluation"}}
        ],
        "scoring": [],
        "selection": {"mode": "exactly_one", "required_count": 1},
        "tie_break": [{"kind": "candidate_id", "direction": "lowest_first"}]
    });
    let color = |id: &str, x: u32, expected: [u8; 3]| {
        json!({"type": "color", "id": id,
               "region": {"x": x, "y": 0, "width": 1, "height": 1}, "expected": expected})
    };
    let pack = json!({
        "schema_version": "0.7",
        "game": GAME,
        "server": SERVER,
        "coordinate_space": space,
        "defaults": {"color_max_distance": 0.0},
        "targets": [
            color("page/home", 0, HOME),
            color("page/result", 0, RESULT),
            color("guard/ready", 1, GREEN),
            color("slot/first", 1, GREEN),
            color("slot/second", 1, BLUE)
        ],
        "candidate_layouts": [layout]
    });
    let pages = json!({"schema_version": "0.3", "pages": [
        {"id": page("home"), "required": ["page/home"], "optional": [], "forbidden": []},
        {"id": page("result"), "required": ["page/result"], "optional": [], "forbidden": []}
    ]});
    let bytes = |value: Value| serde_json::to_vec(&value).expect("package JSON");
    let entries = [
        ("control.json".to_owned(), bytes(control)),
        (
            "resources/manifest.json".to_owned(),
            bytes(json!({"schema_version": "0.3", "entry_task_id": "task"})),
        ),
        (
            "resources/operations/task/task.json".to_owned(),
            bytes(task),
        ),
        (
            "resources/operations/task/policies/first.json".to_owned(),
            bytes(policy),
        ),
        (
            format!("resources/recognition/{GAME}.{SERVER}.pack.json"),
            bytes(pack),
        ),
        (
            format!("resources/recognition/{GAME}.{SERVER}.pages.json"),
            bytes(pages),
        ),
    ];
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, content) in entries {
        zip.start_file(path, options).expect("package entry");
        zip.write_all(&content).expect("package content");
    }
    zip.finish().expect("finish package").into_inner()
}

// The device: `home` until the run's tap, then `result`.
fn show_home_until_the_tap(state: &FakeState) {
    *state.pixel_script.lock().expect("pixel script") =
        Some(Arc::new(|_: usize, inputs: usize| {
            vec![(0, if inputs == 0 { HOME } else { RESULT })]
        }));
}

// ---- The policy run.

// The fixture catalog declared as `actingcommand.scheduling.v2` (each timeline event with its
// explicit unbounded validity), with the one task `t_bounded` on an hourly clock, opted in when
// `opt_in` is true.
fn catalog(opt_in: bool) -> CatalogSources {
    let mut sources = policy_sources(1);
    for source in [
        &mut sources.tasks,
        &mut sources.pools,
        &mut sources.activity,
        &mut sources.timeline,
    ] {
        let mut document: Value = serde_json::from_slice(&source.bytes).expect("fixture document");
        document["schema_version"] = json!(actingcommand_policy::SCHEDULING_SCHEMA_VERSION_V2);
        if let Some(events) = document.get_mut("events").and_then(Value::as_array_mut) {
            for event in events {
                event["validity"] = json!({"from_unix_ms": 0, "until_unix_ms": null});
            }
        }
        source.bytes = serde_json::to_vec_pretty(&document).expect("V2 fixture bytes");
    }
    let mut tasks: Value = serde_json::from_slice(&sources.tasks.bytes).expect("fixture tasks");
    let mut task = tasks["tasks"][0].clone();
    task["id"] = json!(TASK);
    task["procedure_ref"] = json!(PROCEDURE);
    task["trigger"] = json!({
        "kind": "clock",
        "schedule": {"kind": "interval", "clock_source": {"kind": "local"}, "every_ms": HOUR_MS,
                     "anchor_ms": 0}
    });
    if opt_in {
        task["dispatch_parameters"] = json!(true);
    }
    tasks["tasks"] = json!([task]);
    sources.tasks.bytes = serde_json::to_vec_pretty(&tasks).expect("fixture task bytes");
    sources
}

// The fixture's facts without a scheduling outcome (the catalog references none).
fn facts() -> EvaluationFacts {
    let mut facts = policy_facts();
    facts.outcomes.clear();
    facts
}

// A host on the fixture instance with the package written and bound at its location, as actingd
// binds a scheduled procedure, the catalog of `catalog(opt_in)` active and the clock at the
// fixture's time; evaluates there, admits the dispatch of `t_bounded` as the scheduler does
// (capacity sampled, its approval recorded), runs it to completion and settles it: the dispatch's
// reason chain and the schedule values the run's snapshots were overlaid with.
fn policy_run(opt_in: bool) -> (DecisionReasonChain, Vec<(String, FactValue)>) {
    let root = TempDir::new().expect("tempdir");
    let package = root.path().join("bounded.zip");
    fs::write(&package, package_bytes()).expect("write the package");
    let state = Arc::new(FakeState::default());
    show_home_until_the_tap(&state);
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let manifest = ProcedureManifest::new([ProcedureBinding::new(
        PROCEDURE,
        "operation.observe",
        vec!["after_observation".to_owned()],
    )
    .expect("procedure binding")
    .with_package_path(package.to_string_lossy())])
    .expect("procedure manifest");
    let host = RuntimeHost::start(
        config(&root)
            .with_runtime_clock(clock.clone())
            .with_procedure_manifest(manifest),
        Arc::new(
            FakeProvider::one(POLICY_INSTANCE_ALIAS, instance_id(), Arc::clone(&state))
                .fixture_simulation(),
        ),
    )
    .expect("runtime host");
    host.activate_policy_catalog(&catalog(opt_in))
        .expect("activate the catalog");

    advance_manual_clock_to(&clock, POLICY_NOW_UNIX_MS);
    let evaluation: PolicyEvaluation = host
        .evaluate_policy_cycle_with_test_inputs(
            &facts(),
            &policy_resources(),
            EvaluationTime {
                unix_ms: POLICY_NOW_UNIX_MS,
                monotonic_ms: POLICY_NOW_UNIX_MS,
            },
            7,
            PolicyTrigger::FactsChanged,
        )
        .expect("evaluate the policy")
        .evaluation
        .expect("a full evaluation");
    let intent = evaluation
        .dispatch_intents
        .iter()
        .find(|intent| intent.task_id == TASK && intent.instance_id == POLICY_INSTANCE_ALIAS)
        .unwrap_or_else(|| panic!("a dispatch of {TASK}: {evaluation:#?}"))
        .clone();
    let chain = evaluation
        .reason_chains
        .iter()
        .find(|chain| chain.id == intent.reason_chain_id)
        .expect("the intent's reason chain")
        .clone();
    host.capacity_sampler_for_test().expect("capacity owner")()
        .expect("capacity sample at the admission time");
    record_policy_approval(&host, &intent);
    let request = ContainedTaskRequest::new(package.to_string_lossy().into_owned())
        .expect("contained task request");
    let PolicyDispatchAdmission::Granted { context } = host
        .admit_scheduled_policy_dispatch(&intent, &chain, &policy_context(&host, &intent), &request)
        .expect("policy admission")
    else {
        panic!("expected one policy run context")
    };
    let receipt = host
        .run_scheduled_contained_task(&context, &request)
        .expect("the scheduled run");
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    host.complete_scheduled_policy_run(&context, &receipt)
        .expect("the run settles");
    let overlaid = schedule_overlay(&host);
    host.close().expect("close the runtime host");
    (chain, overlaid)
}

// The `policy_dispatch_parameters` of `chain`, if it carries one.
fn parameters(chain: &DecisionReasonChain) -> Option<&Outcome> {
    chain
        .reasons
        .iter()
        .find(|reason| reason.outcome.is(PolicyCode::PolicyDispatchParameters))
        .map(|reason| &reason.outcome)
}

// Each `(key, value)` under `session.dispatch.schedule.` of an empty snapshot of the fixture
// instance overlaid with what `host`'s last run read: what the run's snapshots hold of them.
fn schedule_overlay(host: &RuntimeHost) -> Vec<(String, FactValue)> {
    let runs = host
        .run_parameters_for_test()
        .expect("the parameters of the host's runs");
    let read = runs.last().expect("a run read its parameters");
    let mut snapshot = InstanceFactSnapshot {
        snapshot_id: "snapshot-506-s3-host".to_owned(),
        ledger_position: 1,
        context: InstanceFactContext {
            instance_id: POLICY_INSTANCE_ALIAS.to_owned(),
            server_id: SERVER.to_owned(),
            game_id: GAME.to_owned(),
        },
        records: Vec::new(),
    };
    read.overlay(&mut snapshot, POLICY_NOW_UNIX_MS);
    snapshot
        .records
        .iter()
        .filter(|record| record.key.starts_with(SCHEDULE_PREFIX))
        .map(|record| match &record.content {
            FactContent::Inline { value } => (record.key.clone(), value.clone()),
            other => panic!("an overlay record is inline: {other:?}"),
        })
        .collect()
}
