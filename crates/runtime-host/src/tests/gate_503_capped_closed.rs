// SPDX-License-Identifier: AGPL-3.0-only

//! #503 CAPPED-CLOSED round 2, step 1 (0.12.136; the coordinator's brief of 12-05): two PROBES, not
//! gates yet. In production one instance (an emulator alone on its device) kept a regenerating pool
//! at its cap in a capped episode for most of a day, its round number climbing into the hundreds,
//! while the pool was spent once or not at all; two readings of the code did not match the data.
//! Nothing here is compiled before CI, so each probe lays the situation out through the host and
//! records what every evaluation decided, then fails on purpose with the whole record as its
//! message, so CI's log holds the actual course. The next round replaces each panic with the
//! assertions of the rules it fixes.
//!
//! The fixture (every name neutral, every amount made up but the lines' offsets and the consumers'
//! sizes, which follow the case):
//! - the fixture instance alone on its device, one V2 catalog: the pool `pool.neutral` of
//!   capacity 120, regenerating 1 unit every 6 minutes, valued 1000 milli a unit, read from
//!   `resource.neutral` through the ledger, its trigger, stop and hard lines the catalog's
//!   constants 100, 80 and 44 (the capacity less 20, 40 and 76); `pool.out`, what the consumers
//!   produce, 1000 milli a unit;
//! - eight judged consumers of the pool, each due while the pool holds its consumption `c`, each
//!   producing `V` units of `pool.out`, every `V/c` below 1 (below the cap none is worth its
//!   cost), in their `V/c` order: `closed_c` (25 for 20) and `closed_b` (20 for 15), their
//!   packages closed on the instance with no end; `small_9` (9 for 6, `benefit_limited`);
//!   `windowed` (25 for 16), due also only while the fact `session.neutral.window_open` is true;
//!   `small_21` (21 for 13, `benefit_limited`), `small_12` (12 for 7) and `small_36` (36 for 20),
//!   the four small ones' packages closed from 16:00 to 19:50; `full` (the whole capacity, 120 for
//!   60), closed with no end;
//! - `neutral.home`, unmarked (so in the maintenance tier, before every judged candidate), spending
//!   and producing nothing, due while the fact `session.neutral.home_due` is true;
//! - each task bound to a package of its own, `neutral.pack.<name>`; the activity profile open all
//!   day with no run count bound and its interval fixed (`minimum_interval_ms` equal to
//!   `maximum_interval_ms`): each probe runs its script twice, under 1 ms and under 90 s.
//!
//! A step, every half minute: a second before it the pool's reading (as a package publishes it,
//! valid a minute) and the two facts are published; the evaluation; each dispatch it made is
//! admitted, completed and its lease ended at once, a consumer's run lowering the next reading by
//! its consumption (the regeneration, under a unit in a step, left out). Each step records the
//! evaluation's selected and dispatched tasks and next wake, one line per task (its state, its
//! deciding code, the values of its last `pool_line_held` or `capped_spend` reason:
//! `pool_line_hold`, `task_id`, `capped_episode`, `capped_round`, `gate_code`, `capped_rank`,
//! `pool_reading`; its wake; every reason's code), each admission, and the capped episode the
//! host keeps after it (its round's frozen order, each member passed with its gate code).
//!
//! - Probe A (the evening case): from 19:00 every consumer's package is closed but `windowed`'s,
//!   which is due throughout; `neutral.home` due at some steps and not at others.
//! - Probe B (the day case): from 10:14 `closed_b`, `closed_c` and `full` closed, the four small
//!   ones open; `windowed` not due for the first three steps (its own condition false), due from
//!   the fourth; `neutral.home` due at some steps.

use super::gate_372k2::at;
use super::*;
use actingcommand_contract::PackScheduleEditRow;
use actingcommand_contract::outcome::Outcome;
use actingcommand_policy::{
    PolicyCode, PolicyEvaluation, SCHEDULING_SCHEMA_VERSION_V2, SchedulingDecisionState,
};
use serde_json::{Value, json};

const ALIAS: &str = POLICY_INSTANCE_ALIAS;
const GAME: &str = "fixture-game-a";
/// The capped pool, read from [`READING_KEY`], and the pool its consumers produce.
const POOL: &str = "pool.neutral";
const READING_KEY: &str = "resource.neutral";
const OUT: &str = "pool.out";
/// The facts that make `neutral.home` and `neutral.windowed` due.
const HOME_DUE_KEY: &str = "session.neutral.home_due";
const WINDOW_KEY: &str = "session.neutral.window_open";
/// The pool's capacity and its three lines, the capacity less 20, 40 and 76.
const CAPACITY: u64 = 120;
const TRIGGER_LINE: u64 = CAPACITY - 20;
const STOP_LINE: u64 = CAPACITY - 40;
const HARD_LINE: u64 = CAPACITY - 76;
const MINUTE_MS: u64 = 60_000;
const HOUR_MS: u64 = 60 * MINUTE_MS;
const DAY_MS: u64 = 24 * HOUR_MS;
/// The time between two steps, and how long a published fact stays valid.
const STEP_MS: u64 = 30_000;
const VALID_MS: u64 = 60_000;
/// The two activity intervals each script runs under.
const INTERVALS_MS: [u64; 2] = [1, 90_000];

/// The task that spends nothing of the pool.
const HOME: &str = "neutral.home";
const WINDOWED: &str = "neutral.windowed";
const CLOSED_B: &str = "neutral.closed_b";
const CLOSED_C: &str = "neutral.closed_c";
const FULL: &str = "neutral.full";
const SMALL_9: &str = "neutral.small_9";
const SMALL_21: &str = "neutral.small_21";
const SMALL_12: &str = "neutral.small_12";
const SMALL_36: &str = "neutral.small_36";

/// When the instance's pack schedule closes a consumer's package.
#[derive(Debug, Clone, Copy)]
enum Closed {
    Never,
    /// From the day's start, with no end.
    Always,
    /// From 16:00 to 19:50.
    Evening,
}

/// A judged consumer of the pool: `c` and `V` a run, its mark and its package's closing.
struct Consumer {
    id: &'static str,
    consumed: u64,
    produced: u64,
    limited: bool,
    closed: Closed,
}

/// The consumers in their `V ÷ c` order.
static CONSUMERS: [Consumer; 8] = [
    Consumer {
        id: CLOSED_C,
        consumed: 25,
        produced: 20,
        limited: false,
        closed: Closed::Always,
    },
    Consumer {
        id: CLOSED_B,
        consumed: 20,
        produced: 15,
        limited: false,
        closed: Closed::Always,
    },
    Consumer {
        id: SMALL_9,
        consumed: 9,
        produced: 6,
        limited: true,
        closed: Closed::Evening,
    },
    Consumer {
        id: WINDOWED,
        consumed: 25,
        produced: 16,
        limited: false,
        closed: Closed::Never,
    },
    Consumer {
        id: SMALL_21,
        consumed: 21,
        produced: 13,
        limited: true,
        closed: Closed::Evening,
    },
    Consumer {
        id: SMALL_12,
        consumed: 12,
        produced: 7,
        limited: false,
        closed: Closed::Evening,
    },
    Consumer {
        id: SMALL_36,
        consumed: 36,
        produced: 20,
        limited: false,
        closed: Closed::Evening,
    },
    Consumer {
        id: FULL,
        consumed: CAPACITY,
        produced: 60,
        limited: false,
        closed: Closed::Always,
    },
];

/// Probe A's steps from 19:00: (`neutral.home` due, `windowed` due).
static PROBE_A: [(bool, bool); 14] = [
    (true, true),
    (false, true),
    (false, true),
    (true, true),
    (true, true),
    (false, true),
    (false, true),
    (true, true),
    (true, true),
    (false, true),
    (false, true),
    (true, true),
    (false, true),
    (false, true),
];

/// Probe B's steps from 10:14: (`neutral.home` due, `windowed` due).
static PROBE_B: [(bool, bool); 14] = [
    (false, false),
    (true, false),
    (false, false),
    (false, true),
    (true, true),
    (false, true),
    (false, true),
    (true, true),
    (false, true),
    (false, true),
    (true, true),
    (false, true),
    (false, true),
    (true, true),
];

// ---- The catalog and the packages.

/// Every task of the catalog, `neutral.home` first, then the consumers in their order.
fn task_ids() -> impl Iterator<Item = &'static str> {
    std::iter::once(HOME).chain(CONSUMERS.iter().map(|consumer| consumer.id))
}

fn procedure(task_id: &str) -> String {
    format!("procedure.{task_id}")
}

/// The package a task runs.
fn package_of(task_id: &str) -> String {
    format!("neutral.pack.{}", task_id.trim_start_matches("neutral."))
}

/// What a run of `task_id` consumes of the pool.
fn consumption(task_id: &str) -> u64 {
    CONSUMERS
        .iter()
        .find(|consumer| consumer.id == task_id)
        .map_or(0, |consumer| consumer.consumed)
}

fn effect(pool: &str, direction: &str, amount: u64) -> Value {
    json!({
        "pool_id": pool,
        "direction": direction,
        "amount": amount,
        "observation_source": "scan_verified",
        "confidence_milli": 1000
    })
}

/// True while the pool holds `amount`.
fn enough(amount: u64) -> Value {
    json!({
        "kind": "resource_projection",
        "pool_id": POOL,
        "comparison": "greater_than_or_equal",
        "value": amount
    })
}

/// True while the instance's boolean fact `key` is true.
fn flag(key: &str) -> Value {
    json!({
        "kind": "fact",
        "scope": {"kind": "instance", "instance_id": ALIAS},
        "fact_key": key,
        "comparison": "eq",
        "value": {"type": "boolean", "value": true},
        "max_age_ms": 600_000
    })
}

/// A task of the instance on `trigger`, consuming and producing nothing, its feedback stop a clock
/// that never comes, no cooldown and no run count bound.
fn task(id: &str, trigger: Value) -> Value {
    json!({
        "id": id,
        "scope": {"kind": "instance", "instance_id": ALIAS},
        "entrypoint": {"operation_id": "operation.observe"},
        "procedure_ref": procedure(id),
        "priority": 100,
        "trigger": trigger,
        "feedback_stop": {
            "kind": "clock",
            "schedule": {
                "kind": "at",
                "clock_source": {
                    "kind": "server",
                    "timezone_id": "etc/utc",
                    "utc_offset_minutes": 0,
                    "dst_offset_minutes": 0,
                    "maintenance_drift_ms": 0
                },
                "at_ms": 4_102_444_800_000_u64
            }
        },
        "consumes": [],
        "produces": [],
        "on_failure": {
            "action": "continue",
            "retry_limit": 2,
            "retry_backoff_ms": 30000,
            "escalation_threshold": 3
        },
        "sensitive": false,
        "next_run_clamp_ms": 86_400_000,
        "yield_points": ["after_observation"],
        "expected_duration_ms": 60_000,
        "cooldown_ms": 0,
        "load_profile": {"kind": "weighted", "cpu_milli": 200, "gpu_milli": 100, "io_milli": 300},
        "strategic_weight_milli": 1000,
        "instance_overrides": []
    })
}

/// A pool of the instance read from `key` through the ledger, valued 1000 milli a unit.
fn pool(id: &str, key: &str, capacity: u64) -> Value {
    json!({
        "id": id,
        "scope": {"kind": "instance", "instance_id": ALIAS},
        "capacity": capacity,
        "projection": {"kind": "none"},
        "observation": {"kind": "fact", "fact_key": key},
        "value_source": {"kind": "ledger_fact", "minimum_confidence_milli": 500},
        "group_delay": {"minimum_delay_ms": 60000, "maximum_delay_ms": 300000},
        "valuation": {"name": "Fixture", "unit": "unit", "scale": 1, "base_weight_milli": 1000}
    })
}

/// The fixture's V2 catalog (module doc), its activity interval `interval_ms`.
fn sources(interval_ms: u64) -> CatalogSources {
    let header = json!({
        "catalog_id": "fixture.503-capped-closed",
        "catalog_version": 1,
        "approval_refs": ["approval:fixture-a"]
    });
    let document = |member: &str, entries: Value| {
        let mut document = json!({
            "schema_version": SCHEDULING_SCHEMA_VERSION_V2,
            "catalog": header,
        });
        document[member] = entries;
        document
    };
    let mut tasks = vec![task(HOME, flag(HOME_DUE_KEY))];
    for consumer in &CONSUMERS {
        let due = if consumer.id == WINDOWED {
            json!({"kind": "all", "predicates": [enough(consumer.consumed), flag(WINDOW_KEY)]})
        } else {
            enough(consumer.consumed)
        };
        let mut spec = task(consumer.id, due);
        spec["benefit_judged"] = json!(true);
        spec["consumes"] = json!([effect(POOL, "consume", consumer.consumed)]);
        spec["produces"] = json!([effect(OUT, "produce", consumer.produced)]);
        if consumer.limited {
            spec["benefit_limited"] = json!(true);
        }
        tasks.push(spec);
    }
    let mut capped = pool(POOL, READING_KEY, CAPACITY);
    capped["projection"] = json!({"amount": 1, "per_ms": 360_000});
    capped["trigger_line"] = json!(TRIGGER_LINE);
    capped["stop_line"] = json!(STOP_LINE);
    capped["hard_line"] = json!(HARD_LINE);
    let profile = json!({
        "id": "fixture-activity",
        "scope": {"kind": "game", "game_id": GAME},
        "windows": [{
            "weekdays": [1, 2, 3, 4, 5, 6, 7],
            "utc_offset_minutes": 0,
            "start_minute_of_day": 0,
            "end_minute_of_day": 0
        }],
        "detection_budget": {
            "window_dispatch_limit": 4,
            "window_runtime_ms": 300000,
            "expected_duration_ms": 60000
        },
        "minimum_interval_ms": interval_ms,
        "maximum_interval_ms": interval_ms,
        "seed_source": "ledger",
        "resample_policy": "same_round_stable",
        "importance_milli": 1000,
        "goals": []
    });
    let source = |name: &str, document: Value| {
        CatalogDocumentSource::new(
            format!("memory://fixture-503-capped-closed/{name}.json"),
            serde_json::to_vec(&document).expect("fixture document bytes"),
        )
    };
    CatalogSources {
        tasks: source("tasks", document("tasks", Value::Array(tasks))),
        pools: source(
            "pools",
            document(
                "pools",
                json!([pool(OUT, "resource.out", 1_000_000), capped]),
            ),
        ),
        activity: source("activity", document("profiles", json!([profile]))),
        timeline: source("timeline", document("events", json!([]))),
        selection: None,
    }
}

/// A package directory of `task_id`'s package under `root`, as the remedy table's scan reads a
/// bound package (`gate_429_r8`'s fixture package: its control declaration, its resource list and
/// one task).
fn write_package(root: &TempDir, task_id: &str) -> PathBuf {
    let path = root.path().join(task_id);
    let control = json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": package_of(task_id),
        "execution_mode": "navigable_route",
        "game": "neutral",
        "server": "test",
        "resolution": {"width": 16, "height": 9},
        "entry_task_id": "task",
        "capture_interval_ms": 10,
        "step_timeout_ms": 600,
        "timeout_ms": 8000,
        "max_steps": 2
    });
    let colour_probe = |page: &str, expected: [u8; 3]| {
        json!({
            "id": format!("{page}_colour"),
            "region": {"mode": "rect", "rect": {"x": 0, "y": 0, "width": 1, "height": 1}},
            "expected": expected
        })
    };
    let operations = json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "locale": "en-US",
        "goal": "CAPPED-CLOSED fixture",
        "coordinate_space": {"width": 16, "height": 9},
        "defaults": {"template_threshold": 0.9, "color_max_distance": 0.0},
        "color_probes": [colour_probe("home", [0, 0, 255]), colour_probe("page_b", [255, 0, 0])],
        "page_rules": {
            "home": {"required": ["home_colour"]},
            "page_b": {"required": ["page_b_colour"]}
        },
        "entry_page": "home",
        "target_page": "page_b",
        "operations": [{
            "id": "go",
            "from": "home",
            "to": "page_b",
            "click": {"kind": "point", "x": 1, "y": 0},
            "unguarded_trusted_coordinate": true,
            "retryable": false
        }]
    });
    for (file, value) in [
        ("control.json", control),
        (
            "resources/operations/resources.json",
            json!({"schema_version": "1.0", "resources": [], "resource_count": 0}),
        ),
        ("resources/operations/task/task.json", operations),
    ] {
        let file = path.join(file);
        fs::create_dir_all(file.parent().expect("a package file's directory"))
            .expect("the package's directory");
        fs::write(
            file,
            serde_json::to_vec_pretty(&value).expect("the package's JSON"),
        )
        .expect("a package file");
    }
    path
}

/// Every task's procedure bound at its own package under `root`, as actingd binds a scheduled
/// procedure.
fn manifest(root: &TempDir) -> ProcedureManifest {
    ProcedureManifest::new(task_ids().map(|task_id| {
        let path = write_package(root, task_id);
        ProcedureBinding::new(
            procedure(task_id),
            "operation.observe",
            vec!["after_observation".to_owned()],
        )
        .expect("a procedure binding")
        .with_package_path(path.to_string_lossy())
    }))
    .expect("the procedure manifest")
}

/// The instance layer's rows of a package closed `closed`.
fn closing_rows(closed: Closed) -> Vec<PackScheduleEditRow> {
    let row = |from_unix_ms, until_unix_ms| PackScheduleEditRow {
        from_unix_ms,
        until_unix_ms,
        schedulable: false,
    };
    match closed {
        Closed::Never => Vec::new(),
        Closed::Always => vec![row(at(1, 0, 0), None)],
        Closed::Evening => vec![row(at(1, 16, 0), Some(at(1, 19, 50)))],
    }
}

// ---- The inputs of a step.

fn instance_scope() -> FactScope {
    FactScope::Instance {
        instance_id: ALIAS.to_owned(),
    }
}

/// The pool's reading `value` as a package publishes it (`gate_455_sl3`'s reading), observed at
/// `observed_at`, valid for [`VALID_MS`], under a snapshot of its own for step `step`.
fn reading_record(value: u64, observed_at: u64, step: u64) -> FactRecord {
    let mut record = stored_fact(
        instance_scope(),
        READING_KEY,
        ContractFactValue::Integer(i64::try_from(value).unwrap_or(i64::MAX)),
        &format!("run:fixture/frame:503-cc/{step}"),
        Vec::new(),
    );
    record.observed_at_unix_ms = observed_at;
    record.expires_at_unix_ms = Some(observed_at + VALID_MS);
    record.confidence_milli = 990;
    record.source_detector = format!(
        "{}task/k2",
        actingcommand_contract::RESOURCE_READING_DETECTOR_PREFIX
    );
    record
}

/// The instance's boolean fact `key`, observed at `observed_at`, valid for [`VALID_MS`].
fn flag_record(key: &str, value: bool, observed_at: u64, step: u64) -> FactRecord {
    let mut record = stored_fact(
        instance_scope(),
        key,
        ContractFactValue::Boolean(value),
        &format!("snapshot:503-cc:{key}:{step}"),
        Vec::new(),
    );
    record.observed_at_unix_ms = observed_at;
    record.expires_at_unix_ms = Some(observed_at + VALID_MS);
    record
}

/// The fixture's evaluation resources: its host, no static pool reading.
fn resources() -> EvaluationResources {
    let mut resources = policy_resources();
    resources.pools.clear();
    resources
}

// ---- The record.

/// `hh:mm:ss` UTC of `unix_ms`.
fn clock_text(unix_ms: u64) -> String {
    let in_day = unix_ms % DAY_MS;
    let (hours, minutes, seconds) = (
        in_day / HOUR_MS,
        in_day / MINUTE_MS % 60,
        in_day / 1_000 % 60,
    );
    format!("{hours:02}:{minutes:02}:{seconds:02}")
}

/// A value of `outcome`: a text as it is, any other value as JSON, `-` when absent.
fn shown(outcome: &Outcome, key: &str) -> String {
    match outcome.value(key) {
        Some(Value::String(text)) => text.clone(),
        Some(other) => other.to_string(),
        None => "-".to_owned(),
    }
}

/// One line of `task_id`'s decision on the instance.
fn decision_line(evaluation: &PolicyEvaluation, task_id: &str) -> String {
    let Some(decision) = evaluation.decisions.iter().find(|decision| {
        decision.task_id == task_id && decision.instance_id.as_deref() == Some(ALIAS)
    }) else {
        return format!("    {task_id:<17} no decision");
    };
    let last = decision
        .reasons
        .last()
        .map_or("-", |reason| reason.outcome.code().as_str());
    let codes = decision
        .reasons
        .iter()
        .map(|reason| reason.outcome.code().as_str())
        .collect::<Vec<_>>()
        .join(",");
    let capped = decision
        .reasons
        .iter()
        .rev()
        .find(|reason| {
            reason.outcome.is(PolicyCode::PoolLineHeld)
                || reason.outcome.is(PolicyCode::CappedSpend)
        })
        .map_or_else(String::new, |reason| {
            let outcome = &reason.outcome;
            format!(
                " | {} hold={} task_id={} episode={} round={} gate_code={} rank={} reading={}",
                outcome.code().as_str(),
                shown(outcome, "pool_line_hold"),
                shown(outcome, "task_id"),
                shown(outcome, "capped_episode"),
                shown(outcome, "capped_round"),
                shown(outcome, "gate_code"),
                shown(outcome, "capped_rank"),
                shown(outcome, "pool_reading"),
            )
        });
    let wake = decision
        .next_wake_unix_ms
        .map_or_else(|| "-".to_owned(), clock_text);
    format!(
        "    {task_id:<17} {:?} last={last}{capped} | wake={wake} | reasons [{codes}]",
        decision.state
    )
}

/// The capped episodes the host keeps, one line each.
fn memory_lines(host: &RuntimeHost) -> Vec<String> {
    let memory = match host.capped_episodes_for_test() {
        Ok(memory) => memory,
        Err(error) => return vec![format!("    memory unreadable: {error}")],
    };
    let kept = memory.kept();
    if kept.is_empty() {
        return vec!["    memory: no episode".to_owned()];
    }
    kept.iter()
        .map(|episode| {
            let round = match &episode.round {
                None => "no round under way".to_owned(),
                Some(round) => {
                    let order = round
                        .order
                        .iter()
                        .map(|member| match (member.passed, member.gate_code) {
                            (true, Some(gate)) => format!(
                                "{}({}) passed[{}]",
                                member.task_id,
                                member.consumed,
                                gate.as_str()
                            ),
                            (true, None) => {
                                format!("{}({}) passed", member.task_id, member.consumed)
                            }
                            (false, _) => format!("{}({})", member.task_id, member.consumed),
                        })
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!(
                        "started {} from {}, order [{order}]",
                        clock_text(round.started_at_unix_ms),
                        round.reading
                    )
                }
            };
            format!(
                "    memory: {} episode {} round {}: {round}",
                episode.pool_id, episode.number, episode.rounds
            )
        })
        .collect()
}

// ---- The probe.

/// A script on a host of its own: from `start`, one step per [`STEP_MS`].
struct Case {
    name: &'static str,
    start: u64,
    interval_ms: u64,
    script: &'static [(bool, bool)],
}

/// The pack schedule of every consumer whose package is closed, on the instance layer, edited at
/// `from` and the milliseconds after it.
fn close_packages(host: &RuntimeHost, clock: &ManualRuntimeClock, from: u64) -> Result<(), String> {
    for (offset, consumer) in (1_u64..).zip(&CONSUMERS) {
        let rows = closing_rows(consumer.closed);
        if rows.is_empty() {
            continue;
        }
        clock.set_unix_ms(from + offset);
        let mut client = TestClient::connect(host);
        let request = client.request(RuntimeOperation::EditPackSchedule {
            scope: instance_scope(),
            package_id: package_of(consumer.id),
            rows,
            expected_version: None,
        });
        let receipt = client.send(&request);
        if receipt.state() != RuntimeReceiptState::Completed {
            return Err(format!(
                "the pack schedule of {} is not edited: {receipt:?}",
                consumer.id
            ));
        }
    }
    Ok(())
}

/// Runs `case`, its lines added to `record`; the first failure ends it.
fn drive(case: &Case, record: &mut Vec<String>) -> Result<(), String> {
    let root = TempDir::new().map_err(|error| format!("a temporary root: {error}"))?;
    let sources = sources(case.interval_ms);
    if let Err(failure) = compile_catalog(&sources) {
        return Err(format!(
            "the fixture's catalog does not compile: {:?}",
            failure.diagnostics()
        ));
    }
    let setup_at = case.start - 10 * MINUTE_MS;
    let clock = Arc::new(ManualRuntimeClock::new(setup_at, 0));
    let registered = instance_id();
    let mut facts = policy_facts();
    facts.outcomes.clear();
    let host = RuntimeHost::start(
        config(&root)
            .with_policy_inputs(PolicyInputSnapshot::new(facts.clone(), resources()))
            .with_runtime_clock(clock.clone())
            .with_procedure_manifest(manifest(&root))
            .with_config_manifest(no_progress_off_manifest(&registered)),
        Arc::new(FakeProvider::one(
            ALIAS,
            registered,
            Arc::new(FakeState::default()),
        )),
    )
    .map_err(|error| format!("the host does not start: {error}"))?;
    host.activate_policy_catalog(&sources)
        .map_err(|error| format!("the catalog is not activated: {error}"))?;
    close_packages(&host, &clock, setup_at)?;

    let mut reading = CAPACITY;
    let mut approved = false;
    for (offset, &(home_due, window_open)) in (0_u64..).zip(case.script) {
        let step = offset + 1;
        let now = case.start + offset * STEP_MS;
        let read_at = now - 1_000;
        clock.set_unix_ms(read_at);
        for published in [
            reading_record(reading, read_at, step),
            flag_record(HOME_DUE_KEY, home_due, read_at, step),
            flag_record(WINDOW_KEY, window_open, read_at, step),
        ] {
            host.publish_fact(published)
                .map_err(|error| format!("step {step}: a fact is not published: {error}"))?;
        }
        clock.set_unix_ms(now);
        let sample = host
            .capacity_sampler_for_test()
            .map_err(|error| format!("step {step}: the capacity owner: {error}"))?;
        sample().map_err(|error| format!("step {step}: the capacity sample: {error}"))?;
        let cycle = host
            .evaluate_policy_cycle_with_test_inputs(
                &facts,
                &resources(),
                EvaluationTime {
                    unix_ms: now,
                    monotonic_ms: now,
                },
                7,
                PolicyTrigger::Recovery,
            )
            .map_err(|error| format!("step {step}: the evaluation fails: {error}"))?;
        let time = clock_text(now);
        let Some(evaluation) = cycle.evaluation.as_ref() else {
            record.push(format!("  step {step} at {time}: no evaluation"));
            continue;
        };
        let selected = evaluation
            .decisions
            .iter()
            .filter(|decision| decision.state == SchedulingDecisionState::Selected)
            .map(|decision| decision.task_id.as_str())
            .collect::<Vec<_>>();
        let dispatched = evaluation
            .dispatch_intents
            .iter()
            .map(|intent| intent.task_id.as_str())
            .collect::<Vec<_>>();
        let next_wake = evaluation
            .next_wake_unix_ms
            .map_or_else(|| "none".to_owned(), clock_text);
        record.push(format!(
            "  step {step} at {time} (home_due {home_due}, window_open {window_open}, reading \
             {reading}): selected {selected:?}, dispatched {dispatched:?}, next wake {next_wake}"
        ));
        for task_id in task_ids() {
            record.push(decision_line(evaluation, task_id));
        }
        for intent in &evaluation.dispatch_intents {
            let task_id = intent.task_id.as_str();
            let Some(chain) = evaluation
                .reason_chains
                .iter()
                .find(|chain| chain.id == intent.reason_chain_id)
            else {
                record.push(format!("    {task_id}: no reason chain"));
                continue;
            };
            if !approved {
                record_policy_approval(&host, intent);
                approved = true;
            }
            let line =
                match host.admit_policy_dispatch(intent, chain, &policy_context(&host, intent)) {
                    Ok(PolicyDispatchAdmission::Granted { context }) => {
                        let completed = host.complete_policy_dispatch(&intent.decision_id);
                        let released = host.release_policy_dispatch_lease_for_test(&context);
                        let failed = [completed.err(), released.err()]
                            .into_iter()
                            .flatten()
                            .map(|error| error.to_string())
                            .collect::<Vec<_>>();
                        if failed.is_empty() {
                            reading = reading.saturating_sub(consumption(task_id));
                            format!(
                                "    {task_id}: admitted, completed, its lease ended; next reading \
                             {reading}"
                            )
                        } else {
                            format!("    {task_id}: admitted; completing it failed: {failed:?}")
                        }
                    }
                    Ok(other) => format!("    {task_id}: not granted: {other:?}"),
                    Err(error) => format!("    {task_id}: admission refused: {error}"),
                };
            record.push(line);
        }
        record.extend(memory_lines(&host));
    }
    match host.fatal_error() {
        Ok(None) => {}
        Ok(Some(error)) => record.push(format!("  the host holds a fatal error: {error}")),
        Err(error) => record.push(format!("  the host's health is unreadable: {error}")),
    }
    host.close()
        .map_err(|error| format!("the host does not close: {error}"))
}

/// The record of probe `name`'s script from `start` under each interval of [`INTERVALS_MS`].
fn probe_record(name: &'static str, start: u64, script: &'static [(bool, bool)]) -> String {
    let mut record = vec![format!(
        "#503 CAPPED-CLOSED probe {name} (a probe: it fails on purpose, its record is the \
             result). Pool {POOL}: capacity {CAPACITY}, trigger line {TRIGGER_LINE}, stop line \
             {STOP_LINE}, hard line {HARD_LINE}, read at the cap at the first step. Consumers in \
             their V/c order:"
    )];
    for consumer in &CONSUMERS {
        record.push(format!(
            "  {} c={} V={}{} package closed: {:?}",
            consumer.id,
            consumer.consumed,
            consumer.produced,
            if consumer.limited {
                " benefit_limited"
            } else {
                ""
            },
            consumer.closed
        ));
    }
    for interval_ms in INTERVALS_MS {
        let case = Case {
            name,
            start,
            interval_ms,
            script,
        };
        record.push(format!(
            "== probe {} from {}, activity interval {} ms",
            case.name,
            clock_text(case.start),
            case.interval_ms
        ));
        if let Err(failure) = drive(&case, &mut record) {
            record.push(format!("  STOPPED: {failure}"));
        }
    }
    record.join("\n")
}

/// Probe A: the evening case. From 19:00 only `windowed`'s package is open and it is due at every
/// step; the two closed consumers lead the round's order; `neutral.home` due at some steps.
#[test]
fn cc_probe_a_one_open_consumer_behind_closed_ones_at_the_cap() {
    let record = probe_record("A", at(1, 19, 0), &PROBE_A);
    panic!("{record}");
}

/// Probe B: the day case. From 10:14 the four small consumers' packages are open (two marked
/// `benefit_limited`), the two leading ones and the full one closed; `windowed` due from the fourth
/// step; `neutral.home` due at some steps.
#[test]
fn cc_probe_b_small_open_consumers_behind_closed_ones_at_the_cap() {
    let record = probe_record("B", at(1, 10, 14), &PROBE_B);
    panic!("{record}");
}
