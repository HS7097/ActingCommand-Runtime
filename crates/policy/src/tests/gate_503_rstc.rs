// SPDX-License-Identifier: AGPL-3.0-only

// #503 RST-C (0.12.107; register §1.568; contracts/scheduling/README.md, "Runtime Enforcement"
// and "Reset exclusions and the task's own last result"; contracts/standard-pack-schedule.md, step
// 4 "Ids"): a reset's key prefix names a rule by the file's id and reaches each instance's copy.
// One neutral `schedule.json` is composed for two instances of one game on one server (each rule,
// the profile and the event copied to both, their ids `<id>@<alias>`) and, in t3, for one. Its
// rules are due on their own success and stop on it (`dependency_completed` on themselves; one
// stops on its own outcome), so a stop is judged only while the run's window result stands. Every
// run settled inside the full-day window before the reset's latest occurrence, half an hour before
// the round. Every expected value comes from the work order and the contract text, never from what
// the code does.
//
// - t1: exclusions written for the rule's own keys keep both copies stopped (`feedback_stop_true`);
// - t2: without the member both copies are due (`task_eligible`);
// - t3: one instance composes the file's ids and decides with and without the member as before;
// - t4: an invalidation entry that names the rule clears each copy's window result;
// - t5: the event's copy for one instance never reaches the other instance's copy;
// - t6: an outcome-keyed window result is kept by the exclusion of the rule's outcomes;
// - t7: a dotted id's entry reaches its own copies and not those of the shorter id;
// - t8: facts, pool row lists and progress lists are matched by their keys as written.

use std::collections::BTreeMap;

use actingcommand_contract::{StandardPackRootBytes, read_standard_pack_root};
use serde_json::{Value, json};

use super::selection_catalog::{DAY_MS, HOUR_MS, NOW};
use crate::evaluator::{project_given_validity, project_time_validity};
use crate::{
    CatalogDocumentSource, CompiledCatalog, CompletedActivityWindow, DecisionReason,
    EligibilityState, EvaluationFacts, EvaluationResources, EvaluationTime, FactValue,
    GivenPoolReading, GivenPoolReadings, GivenReadingState, HandedRuns, HostResourceSnapshot,
    InstanceSnapshot, ListRowsUnknown, NeedsProjection, ObservedFact, ObservedOutcome,
    PolicyEvaluation, ProgressListUnknown, RESET_EXCLUSIONS_SUBSYSTEM, STANDARD_PACK_OPERATION_ID,
    SchedulingDecisionState, ScopeSelector, StandardPackBinding, StandardPackComposeInput,
    StandardPackComposition, StandardPackGameFiles, TaskDecision, TaskRuntimeSnapshot,
    TaskTerminalState, activity_window_at, compile_composed_catalog, compose_standard_pack_rules,
    evaluate,
};

const GAME: &str = "fixture-game-a";
const SERVER: &str = "s1";
const A: &str = "fixture-instance-a";
const B: &str = "fixture-instance-b";
// The rules: one stopping on its own success, one whose id extends that id by a dot, and one
// stopping on its own outcome.
const RULE: &str = "fixture.rule";
const DOTTED: &str = "fixture.rule.step";
const OUTCOME_RULE: &str = "fixture.outcome";
const OUTCOME_KEY: &str = "completed";
// The prefixes an author writes for them: the file's ids, as the entry's grammar admits.
const RULE_STATE: &str = "task.fixture.rule.";
const RULE_OUTCOMES: &str = "outcome.fixture.rule.";
const DOTTED_STATE: &str = "task.fixture.rule.step.";
const OUTCOME_RULE_OUTCOMES: &str = "outcome.fixture.outcome.";
// Two record lists of instance A, one below an excluded prefix.
const KEPT_LIST: &str = "inventory.list.kept";
const OTHER_LIST: &str = "inventory.list.other";
const PROFILE: &str = "fixture-activity";
const EVENT: &str = "fixture-reset";
// The reset's latest occurrence, half an hour before the round; its next one a day later.
const RESET_AT: u64 = NOW - 1_800_000;
// Every run was dispatched 90 minutes before the round and settled a minute later; every reading
// is two hours old: all of them before the reset, inside the day's window.
const RAN: u64 = NOW - 5_400_000;
const SETTLED: u64 = RAN + 60_000;
const READ_AT: u64 = NOW - 2 * HOUR_MS;
const SEED: u64 = 11;
const FEEDBACK_STOP_TRUE: &str = "feedback_stop_true";
const TASK_ELIGIBLE: &str = "task_eligible";

// ---- Fixtures ----

/// Due on `id`'s own success.
fn own_success(id: &str) -> Value {
    json!({
        "kind": "dependency_completed",
        "task_id": id,
        "terminal_states": ["succeeded"]
    })
}

/// A rule `id` of the package `<id>.package`, due on its own success and stopping on
/// `feedback_stop`, every other member as the standard packs' rules write it.
fn rule_of(id: &str, feedback_stop: Value) -> Value {
    json!({
        "id": id,
        "package_id": format!("{id}.package"),
        "priority": 100,
        "trigger": own_success(id),
        "feedback_stop": feedback_stop,
        "consumes": [],
        "produces": [],
        "on_failure": {
            "action": "continue",
            "retry_limit": 2,
            "retry_backoff_ms": 30000,
            "escalation_threshold": 3
        },
        "sensitive": false,
        "next_run_clamp_ms": DAY_MS,
        "yield_points": [],
        "expected_duration_ms": 60000,
        "cooldown_ms": 1000,
        "load_profile": {"kind": "light"},
        "strategic_weight_milli": 1000
    })
}

/// The one profile of the file, active all day on every weekday, without its scope.
fn profile_of() -> Value {
    json!({
        "id": PROFILE,
        "windows": [{
            "weekdays": [1, 2, 3, 4, 5, 6, 7],
            "utc_offset_minutes": 0,
            "start_minute_of_day": 0,
            "end_minute_of_day": 0
        }],
        "daily_budget": 24,
        "max_window_iterations": 4,
        "session_max_ms": 7200000,
        "detection_budget": {
            "window_dispatch_limit": 4,
            "window_runtime_ms": 300000,
            "expected_duration_ms": 60000
        },
        "minimum_interval_ms": 60000,
        "maximum_interval_ms": 300000,
        "seed_source": "ledger",
        "resample_policy": "same_round_stable",
        "importance_milli": 1000,
        "goals": []
    })
}

/// The file's daily reset, without its scope, invalidating `invalidated` and, when given,
/// excluding `excluded`.
fn reset_of(invalidated: &[&str], excluded: Option<&[&str]>) -> Value {
    let mut event = json!({
        "id": EVENT,
        "event_kind": "reset",
        "schedule": {
            "kind": "interval",
            "clock_source": {"kind": "local"},
            "every_ms": DAY_MS,
            "anchor_ms": RESET_AT
        },
        "duration_ms": 0,
        "invalidates_fact_prefixes": invalidated,
        "validity": {"from_unix_ms": 0, "until_unix_ms": null}
    });
    if let Some(excluded) = excluded {
        event["excludes_fact_prefixes"] = json!(excluded);
    }
    event
}

/// The game root's `schedule.json`: the three rules, the profile and `event`. It relies on a reset
/// keeping a rule's own last result, so `requires` names `reset_exclusions` whether or not the
/// event writes the member.
fn schedule_of(event: Value) -> Value {
    json!({
        "schema_version": "actingcommand.schedule.v1",
        "requires": [RESET_EXCLUSIONS_SUBSYSTEM],
        "rules": [
            rule_of(RULE, own_success(RULE)),
            rule_of(DOTTED, own_success(DOTTED)),
            rule_of(OUTCOME_RULE, json!({
                "kind": "outcome",
                "task_id": OUTCOME_RULE,
                "outcome_key": OUTCOME_KEY,
                "comparison": "eq",
                "value": {"type": "boolean", "value": true}
            })),
        ],
        "activity": [profile_of()],
        "timeline": [event]
    })
}

/// Composes the file with `event` for the bound instances `aliases`, all of the one game on the
/// one server, without a Runtime manifest at hand: every rule, the profile and the event are
/// copied to each instance.
fn compose_for(aliases: &[&str], event: Value) -> StandardPackComposition {
    let packs = [RULE, DOTTED, OUTCOME_RULE]
        .into_iter()
        .map(|id| {
            json!({
                "package_id": format!("{id}.package"),
                "server": SERVER,
                "entry_task_id": "task",
                "path": format!("packs/{id}.package"),
                "file_count": 1,
                "byte_count": 64
            })
        })
        .collect::<Vec<_>>();
    let bundle = serde_json::to_vec(&json!({
        "schema_version": "actingcommand.bundle.v4",
        "game": GAME,
        "packs": packs
    }))
    .expect("bundle bytes");
    let root = read_standard_pack_root(
        StandardPackRootBytes {
            bundle: Some(bundle.as_slice()),
            ..StandardPackRootBytes::default()
        },
        GAME,
    )
    .unwrap_or_else(|issue| panic!("the root reads: {issue}"))
    .expect("the root holds bundle.json");
    let schedule_bytes = serde_json::to_vec(&schedule_of(event)).expect("schedule bytes");
    // Workflow #455 G-R2s: every package of the root reads, none irreversible.
    let irreversible = super::readable_root(&root);
    let games = BTreeMap::from([(
        GAME.to_owned(),
        StandardPackGameFiles {
            schedule: schedule_bytes.as_slice(),
            root: &root,
            maintenance: &[],
            irreversible: &irreversible,
            catalog: None,
        },
    )]);
    let instances = aliases
        .iter()
        .map(|alias| {
            (
                (*alias).to_owned(),
                StandardPackBinding {
                    game_id: GAME.to_owned(),
                    server_id: SERVER.to_owned(),
                },
            )
        })
        .collect::<BTreeMap<_, _>>();
    compose_standard_pack_rules(&StandardPackComposeInput {
        instances: &instances,
        games: &games,
        subsystems: None,
        catalog_version: 1,
    })
    .unwrap_or_else(|failure| panic!("the schedule composes: {failure}"))
}

fn catalog_for(aliases: &[&str], event: Value) -> CompiledCatalog {
    compose_for(aliases, event).compiled().clone()
}

/// The id of the copy of `id` for `alias` when two instances are bound.
fn copy_of(id: &str, alias: &str) -> String {
    format!("{id}@{alias}")
}

/// The id of the occurrence of the activity window of `alias`'s own profile in `catalog` that
/// holds the runs (and the round).
fn window_of(catalog: &CompiledCatalog, alias: &str) -> String {
    let scope = ScopeSelector::Instance {
        instance_id: alias.to_owned(),
    };
    let own = catalog
        .catalog()
        .activity
        .profiles
        .iter()
        .find(|candidate| candidate.scope == scope)
        .unwrap_or_else(|| panic!("{alias} has its own profile"));
    activity_window_at(own, SETTLED)
        .unwrap_or_else(|error| panic!("the window computes: {error}"))
        .unwrap_or_else(|| panic!("a window of {alias} holds the runs"))
        .window_id
}

/// `task_id`'s latest run on `alias`: dispatched at RAN, settled a minute later as succeeded,
/// inside the window of `alias`'s profile in `catalog`.
fn succeeded_on(catalog: &CompiledCatalog, task_id: &str, alias: &str) -> TaskRuntimeSnapshot {
    TaskRuntimeSnapshot {
        task_id: task_id.to_owned(),
        instance_id: alias.to_owned(),
        last_dispatched_unix_ms: Some(RAN),
        eligible_since_unix_ms: None,
        terminal_state: Some(TaskTerminalState::Succeeded),
        completed_window: Some(CompletedActivityWindow {
            window_id: window_of(catalog, alias),
            completed_at_unix_ms: SETTLED,
        }),
        last_duration_ms: None,
        failure_streak: None,
        expected_runtime_ms: None,
        expected_runtime_runs: None,
        clock_owed: false,
    }
}

/// The latest run of each instance's copy of `id`, as [`succeeded_on`].
fn copies_succeeded(catalog: &CompiledCatalog, id: &str) -> Vec<TaskRuntimeSnapshot> {
    [A, B]
        .into_iter()
        .map(|alias| succeeded_on(catalog, &copy_of(id, alias), alias))
        .collect()
}

/// `task_id`'s outcome `completed` on `alias`, true, observed as its run settled, in the window of
/// `alias`'s profile in `catalog`, without an expiry of its own.
fn outcome_on(catalog: &CompiledCatalog, task_id: &str, alias: &str) -> ObservedOutcome {
    ObservedOutcome {
        task_id: task_id.to_owned(),
        instance_id: alias.to_owned(),
        outcome_key: OUTCOME_KEY.to_owned(),
        value: FactValue::Boolean(true),
        observed_at_unix_ms: SETTLED,
        expires_at_unix_ms: None,
        activity_window_id: Some(window_of(catalog, alias)),
    }
}

/// A reading of `fact_key` on `alias`, at READ_AT, full confidence, without an expiry of its own.
fn fact_on(alias: &str, fact_key: &str) -> ObservedFact {
    ObservedFact {
        scope: ScopeSelector::Instance {
            instance_id: alias.to_owned(),
        },
        fact_key: fact_key.to_owned(),
        value: FactValue::Integer(1),
        observed_at_unix_ms: READ_AT,
        expires_at_unix_ms: None,
        confidence_milli: 1_000,
    }
}

/// The evaluation's input over the instances `aliases` (each on its own host, offering the package
/// operation), with these runs and outcomes and no reading.
fn facts_of(
    aliases: &[&str],
    tasks: Vec<TaskRuntimeSnapshot>,
    outcomes: Vec<ObservedOutcome>,
) -> EvaluationFacts {
    EvaluationFacts {
        ledger_position: 7,
        fact_snapshot_id: "snapshot:fixture-reset-copies".to_owned(),
        facts: Vec::new(),
        outcomes,
        tasks,
        instances: aliases
            .iter()
            .map(|alias| InstanceSnapshot {
                instance_id: (*alias).to_owned(),
                server_id: SERVER.to_owned(),
                game_id: GAME.to_owned(),
                host_id: format!("host.{alias}"),
                available: true,
                capability_operation_ids: vec![STANDARD_PACK_OPERATION_ID.to_owned()],
                preferred_task_ids: Vec::new(),
            })
            .collect(),
        priority_offsets: Vec::new(),
    }
}

fn round_time() -> EvaluationTime {
    EvaluationTime {
        unix_ms: NOW,
        monotonic_ms: NOW,
    }
}

/// Evaluates `facts` at NOW; each host has room for one heavy dispatch.
fn evaluated(catalog: &CompiledCatalog, facts: &EvaluationFacts) -> PolicyEvaluation {
    let resources = EvaluationResources {
        pools: Vec::new(),
        hosts: facts
            .instances
            .iter()
            .map(|instance| HostResourceSnapshot {
                host_id: instance.host_id.clone(),
                cpu_available_milli: 1_000,
                gpu_available_milli: 1_000,
                io_available_milli: 1_000,
                host_responsiveness_basis_points: 10_000,
                third_party_pressure_basis_points: 0,
                heavy_dispatch_limit: 1,
                active_heavy_dispatches: 0,
                heavy_threshold_milli: crate::DEFAULT_HEAVY_THRESHOLD_MILLI,
            })
            .collect(),
    };
    evaluate(catalog, facts, &resources, round_time(), SEED)
        .unwrap_or_else(|error| panic!("the evaluation succeeds: {error}"))
}

fn projected_at_round(catalog: &CompiledCatalog, facts: &EvaluationFacts) -> EvaluationFacts {
    project_time_validity(catalog, facts, round_time())
        .unwrap_or_else(|error| panic!("the projection succeeds: {error}"))
}

fn decided_on<'a>(
    evaluation: &'a PolicyEvaluation,
    task_id: &str,
    alias: &str,
) -> &'a TaskDecision {
    evaluation
        .decisions
        .iter()
        .find(|decided| decided.task_id == task_id && decided.instance_id.as_deref() == Some(alias))
        .unwrap_or_else(|| panic!("{task_id}'s decision on {alias}"))
}

fn code_of(reason: &DecisionReason) -> &str {
    reason.outcome.code().as_str()
}

fn codes_of(decided: &TaskDecision) -> Vec<&str> {
    decided.reasons.iter().map(code_of).collect()
}

/// `task_id` on `alias` read its run's window result: its stop was judged and fired.
fn assert_kept(evaluation: &PolicyEvaluation, task_id: &str, alias: &str) {
    let decided = decided_on(evaluation, task_id, alias);
    let codes = codes_of(decided);
    assert_eq!(
        decided.eligibility,
        EligibilityState::False,
        "{task_id} on {alias}: {codes:?}"
    );
    assert_eq!(
        decided.state,
        SchedulingDecisionState::Blocked,
        "{task_id} on {alias}: {codes:?}"
    );
    assert!(
        codes.contains(&FEEDBACK_STOP_TRUE),
        "{task_id} on {alias}: {codes:?}"
    );
}

/// `task_id` on `alias` had no window result: its stop was not judged and it is due again.
fn assert_due(evaluation: &PolicyEvaluation, task_id: &str, alias: &str) {
    let decided = decided_on(evaluation, task_id, alias);
    let codes = codes_of(decided);
    assert_eq!(
        decided.eligibility,
        EligibilityState::True,
        "{task_id} on {alias}: {codes:?}"
    );
    assert!(
        codes.contains(&TASK_ELIGIBLE),
        "{task_id} on {alias}: {codes:?}"
    );
    assert!(
        !codes.contains(&FEEDBACK_STOP_TRUE),
        "{task_id} on {alias}: {codes:?}"
    );
}

// ---- Tests ----

// t1 (study test 1): a reset that invalidates `task.` and `outcome.` and excludes the rule's own
// keys, written with the file's id, keeps each instance copy's window result through its
// occurrence: both copies are Blocked with `feedback_stop_true`. Before this slice the copies' keys
// `task.fixture.rule@<alias>.terminal_state` met none of the exclusions, the reset cleared both
// window results and both copies were due (`task_eligible`).
#[test]
fn rstc_t1_a_rules_excluded_keys_keep_each_instance_copy_stopped_through_the_reset() {
    let catalog = catalog_for(
        &[A, B],
        reset_of(
            &["task.", "outcome."],
            Some(&[RULE_STATE, RULE_OUTCOMES][..]),
        ),
    );
    let round = evaluated(
        &catalog,
        &facts_of(&[A, B], copies_succeeded(&catalog, RULE), Vec::new()),
    );
    for alias in [A, B] {
        assert_kept(&round, &copy_of(RULE, alias), alias);
    }
}

// t2 (study test 2): without `excludes_fact_prefixes` the same reset clears both copies' window
// results: both are due (`task_eligible`), their stops not judged.
#[test]
fn rstc_t2_without_the_exclusions_each_copy_is_due_after_the_reset() {
    let catalog = catalog_for(&[A, B], reset_of(&["task.", "outcome."], None));
    let round = evaluated(
        &catalog,
        &facts_of(&[A, B], copies_succeeded(&catalog, RULE), Vec::new()),
    );
    for alias in [A, B] {
        assert_due(&round, &copy_of(RULE, alias), alias);
    }
}

// t3 (study test 3): with one instance the composition keeps the file's ids (no `@` in any task
// id), and the rule decides as the reset exclusions decided before this slice: with the member its
// run stands in the projection exactly as given and its stop fires; without it the projection
// clears its terminal state and window result, nothing else, and it is due.
#[test]
fn rstc_t3_one_instance_keeps_the_files_ids_and_decides_as_before_with_and_without_the_member() {
    let excluded = catalog_for(
        &[A],
        reset_of(
            &["task.", "outcome."],
            Some(&[RULE_STATE, RULE_OUTCOMES][..]),
        ),
    );
    let mut ids = excluded
        .catalog()
        .tasks
        .tasks
        .iter()
        .map(|task| task.id.as_str())
        .collect::<Vec<_>>();
    ids.sort_unstable();
    assert_eq!(ids, [OUTCOME_RULE, RULE, DOTTED], "the file's ids");
    let kept_facts = facts_of(&[A], vec![succeeded_on(&excluded, RULE, A)], Vec::new());
    assert_kept(&evaluated(&excluded, &kept_facts), RULE, A);
    assert_eq!(
        projected_at_round(&excluded, &kept_facts).tasks,
        kept_facts.tasks,
        "the excluded run stands as given"
    );

    let plain = catalog_for(&[A], reset_of(&["task.", "outcome."], None));
    let plain_facts = facts_of(&[A], vec![succeeded_on(&plain, RULE, A)], Vec::new());
    assert_due(&evaluated(&plain, &plain_facts), RULE, A);
    let mut cleared = plain_facts.tasks.clone();
    cleared[0].terminal_state = None;
    cleared[0].completed_window = None;
    assert_eq!(
        projected_at_round(&plain, &plain_facts).tasks,
        cleared,
        "the reset clears the run's terminal state and window result alone"
    );
}

// t4 (study test 4): an invalidation entry that names the rule by the file's id,
// `task.fixture.rule.`, clears the window result of each instance's copy: both copies lose their
// terminal state and window result in the projection and are due. Before this slice it cleared
// nothing on the copies and both stayed stopped.
#[test]
fn rstc_t4_an_invalidation_entry_that_names_the_rule_clears_each_copys_window_result() {
    let catalog = catalog_for(&[A, B], reset_of(&[RULE_STATE], None));
    let facts = facts_of(&[A, B], copies_succeeded(&catalog, RULE), Vec::new());
    let round = evaluated(&catalog, &facts);
    let projected = projected_at_round(&catalog, &facts);
    for alias in [A, B] {
        assert_due(&round, &copy_of(RULE, alias), alias);
        let state = projected
            .tasks
            .iter()
            .find(|state| state.instance_id == alias)
            .unwrap_or_else(|| panic!("the copy's run on {alias}"));
        assert!(
            state.terminal_state.is_none() && state.completed_window.is_none(),
            "{alias}: {state:?}"
        );
    }
}

// t5 (study test 5): the event's copy for one instance never reaches another instance's copy.
// t4's composition with the event's copy for instance A taken out of the composed timeline: the
// copy for B, whose entry `task.fixture.rule.` is a prefix of A's copy's key in the file's id,
// clears B's copy only; A's copy keeps its window result and its stop fires.
#[test]
fn rstc_t5_the_events_copy_for_one_instance_does_not_touch_the_other_instances_copy() {
    let composition = compose_for(&[A, B], reset_of(&[RULE_STATE], None));
    let mut sources = composition.sources().clone();
    let mut timeline: Value =
        serde_json::from_slice(&sources.timeline.bytes).expect("the composed timeline");
    let own = copy_of(EVENT, A);
    timeline["events"]
        .as_array_mut()
        .expect("the composed events")
        .retain(|event| event["id"].as_str() != Some(own.as_str()));
    assert_eq!(
        timeline["events"].as_array().map(Vec::len),
        Some(1),
        "the copy for B alone"
    );
    sources.timeline = CatalogDocumentSource::new(
        sources.timeline.source_uri.clone(),
        serde_json::to_vec(&timeline).expect("timeline bytes"),
    );
    let catalog = compile_composed_catalog(&sources).unwrap_or_else(|failure| {
        panic!(
            "the composition without A's event compiles: {:?}",
            failure.diagnostics()
        )
    });
    let round = evaluated(
        &catalog,
        &facts_of(&[A, B], copies_succeeded(&catalog, RULE), Vec::new()),
    );
    assert_kept(&round, &copy_of(RULE, A), A);
    assert_due(&round, &copy_of(RULE, B), B);
}

// t6 (study test 6): a rule that stops on its own outcome has an outcome-keyed window result (its
// copy's outcome, in the window, unexpired). A reset that invalidates `task.` and `outcome.` and
// excludes the rule's outcomes by the file's id keeps each copy's outcome, so each copy's stop is
// judged on it and fires; without the member both outcomes are cleared and both copies are due.
// Before this slice `outcome.fixture.outcome@<alias>.completed` met no exclusion and both were due.
#[test]
fn rstc_t6_an_outcome_keyed_window_result_is_kept_by_its_exclusion_in_each_copy() {
    let runs = |catalog: &CompiledCatalog| {
        facts_of(
            &[A, B],
            copies_succeeded(catalog, OUTCOME_RULE),
            [A, B]
                .into_iter()
                .map(|alias| outcome_on(catalog, &copy_of(OUTCOME_RULE, alias), alias))
                .collect(),
        )
    };
    let excluded = catalog_for(
        &[A, B],
        reset_of(&["task.", "outcome."], Some(&[OUTCOME_RULE_OUTCOMES][..])),
    );
    let kept = evaluated(&excluded, &runs(&excluded));
    let plain = catalog_for(&[A, B], reset_of(&["task.", "outcome."], None));
    let cleared = evaluated(&plain, &runs(&plain));
    for alias in [A, B] {
        assert_kept(&kept, &copy_of(OUTCOME_RULE, alias), alias);
        assert_due(&cleared, &copy_of(OUTCOME_RULE, alias), alias);
    }
}

// t7 (study test 7): an entry written for a dotted id, `task.fixture.rule.step.`, reaches the
// copies of `fixture.rule.step` and not those of `fixture.rule`, as with one instance: under a
// reset of `task.` the dotted rule's copies keep their window results and stop, the shorter id's
// copies are cleared and due.
#[test]
fn rstc_t7_a_dotted_ids_entry_reaches_its_own_copies_and_not_the_shorter_ids() {
    let catalog = catalog_for(&[A, B], reset_of(&["task."], Some(&[DOTTED_STATE][..])));
    let mut runs = copies_succeeded(&catalog, RULE);
    runs.extend(copies_succeeded(&catalog, DOTTED));
    let round = evaluated(&catalog, &facts_of(&[A, B], runs, Vec::new()));
    for alias in [A, B] {
        assert_kept(&round, &copy_of(DOTTED, alias), alias);
        assert_due(&round, &copy_of(RULE, alias), alias);
    }
}

// t8 (study test 8): facts, the lists pools are read from and progress lists are matched by their
// keys as written, whatever copies the catalog holds. Under t1's reset, which also invalidates
// `inventory.list.` and excludes `inventory.list.kept`: the copy's own run stands (this slice);
// a fact keyed by the copy's id (`task.fixture.rule@<alias>.completed_at_unix_ms`) is cleared, as
// no exclusion is its prefix; a fact keyed by the file's id is kept, its expiry not capped; a
// reading below no invalidated prefix is untouched; the kept list's pool reading and progress list
// stay fresh with their own expiry, the other list's are missing (`fact_missing`).
#[test]
fn rstc_t8_facts_pool_row_lists_and_progress_lists_are_matched_by_their_keys_as_written() {
    let catalog = catalog_for(
        &[A, B],
        reset_of(
            &["task.", "outcome.", "inventory.list."],
            Some(&[RULE_STATE, RULE_OUTCOMES, KEPT_LIST][..]),
        ),
    );
    let copy_fact = format!("task.{}.completed_at_unix_ms", copy_of(RULE, A));
    let file_fact = format!("task.{RULE}.completed_at_unix_ms");
    let mut facts = facts_of(
        &[A, B],
        vec![succeeded_on(&catalog, &copy_of(RULE, A), A)],
        Vec::new(),
    );
    facts.facts = vec![
        fact_on(A, &copy_fact),
        fact_on(A, &file_fact),
        fact_on(A, "resource.fixture.amount"),
    ];
    let projected = projected_at_round(&catalog, &facts);
    assert_eq!(projected.tasks, facts.tasks, "the copy's run stands");
    let survivors = projected
        .facts
        .iter()
        .map(|fact| (fact.fact_key.as_str(), fact.expires_at_unix_ms))
        .collect::<Vec<_>>();
    assert_eq!(
        survivors,
        [
            (file_fact.as_str(), None::<u64>),
            ("resource.fixture.amount", None::<u64>)
        ],
        "the copy's settlement fact is cleared, the file's id's is kept"
    );

    let mut readings = GivenPoolReadings::default();
    for (pool_id, list) in [
        ("fixture-pool-kept", KEPT_LIST),
        ("fixture-pool-other", OTHER_LIST),
    ] {
        readings.give(
            pool_id,
            GivenPoolReading {
                instance_id: A.to_owned(),
                fact_key: list.to_owned(),
                state: GivenReadingState::Read {
                    value: 3,
                    observed_at_unix_ms: READ_AT,
                    expires_at_unix_ms: None,
                },
            },
        );
    }
    let given = project_given_validity(&catalog, &readings, &facts.instances, round_time())
        .unwrap_or_else(|error| panic!("the given readings project: {error}"));
    assert_eq!(
        given.get("fixture-pool-kept").map(|reading| reading.state),
        Some(GivenReadingState::Read {
            value: 3,
            observed_at_unix_ms: READ_AT,
            expires_at_unix_ms: None,
        })
    );
    assert_eq!(
        given.get("fixture-pool-other").map(|reading| reading.state),
        Some(GivenReadingState::Unknown(ListRowsUnknown::FactMissing))
    );

    let needs = NeedsProjection::new(
        &catalog,
        &facts,
        &GivenPoolReadings::default(),
        round_time(),
        &HandedRuns::default(),
    )
    .unwrap_or_else(|error| panic!("the needs projection builds: {error}"));
    assert_eq!(needs.list_freshness(A, KEPT_LIST, READ_AT, None), Ok(None));
    assert_eq!(
        needs.list_freshness(A, OTHER_LIST, READ_AT, None),
        Err(ProgressListUnknown::FactMissing)
    );
}
