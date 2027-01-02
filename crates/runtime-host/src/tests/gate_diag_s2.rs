// SPDX-License-Identifier: AGPL-3.0-only

// 0.12.205 (`contracts/policy-suspension.md`, "`actingd suspended`"): the report ends in time on a
// long ledger with hundreds of pairs, because it does no work that grows with either the packages
// or the ledger's length.
//
// - a: the report is judged by the generation the Runtime uses, read from the state root and
//   checked against the ledger: no package is read for it, it is the report the same rules composed
//   now give, and a game root broken since changes nothing of it and adds no warning.
// - b: without that generation the rules are composed now, and the report says so and why: there is
//   none, it is no composition, or the ledger does not name it.
// - c: the pairs and the last two days' activity are what the report's work follows: the same
//   policy records with four times the history after them cost it no more than half as many SQLite
//   steps again, and the same rows.
// - d: whatever look the deadline passes at, in the middle of a statement too, a table that is a
//   list is the whole report's list; one that was not read whole is `null`, never an empty list, and
//   named in `unread`, and its rows that were read stay, as the whole report has them
//   (`read_in_part`).
// - e: a pair that ran for the last time long before the range of the planning signals is listed by
//   its latest counting run, found through its value record, with the run before it, found through
//   the run index; the planning signals reach back to the latest daemon start and 48 h, and the
//   report says so (`signals_since`).
//
// Closed state roots an offline writer extends (`gate_rl1c_fix2::Appender`), and RL-1c's
// composer-mode host (`gate_rl1c::Scene`). Work is counted in SQLite steps, rows and packages read;
// a deadline is the fake read clock's. No sleep, no wall clock.

use super::gate_386_sr3::REFUSED_ID;
use super::gate_rl1b::{GAME_A, SERVER_A, bundle, schedule_a, write_json};
use super::gate_rl1c::Scene;
use super::gate_rl1c_fix2::{
    Appender, FixtureRun, TABLES, looks_of_whole_report, paused, report_at, report_within, warnings,
};
use super::gate_rl1c_follow::spread;
use super::*;
use crate::SuspendedReadBudget;
use crate::host::DECLARATIONS_READ_FOR_TEST;
use crate::pack_admission::PackAdmissionHold;
use actingcommand_contract::FactValue;
use actingcommand_contract::outcome::Outcome;
use actingcommand_ledger::{
    LedgerReadClock, SyntheticInstance, SyntheticLedgerSpec, ThreadStatementRecorder,
    write_synthetic_ledger,
};
use actingcommand_policy::PolicyCode;
use actingcommand_runtime_database::{DatabaseLocation, RuntimeDatabase};
use serde_json::{Value, json};

const HOUR_MS: u64 = 60 * 60 * 1000;
/// The head of the fixtures with a history.
const NOW_UNIX_MS: u64 = POLICY_NOW_UNIX_MS;
/// Another instance of the same tasks.
const OTHER_INSTANCE: &str = POLICY_INSTANCE_ALIAS_B;
const REPEATED: &str = "fixture.diag-s2.repeated";
const STOPPED: &str = "fixture.diag-s2.stopped";
const UNRECORDED: &str = "fixture.diag-s2.unrecorded";

const fn whole() -> SuspendedReadBudget {
    SuspendedReadBudget::until(None)
}

/// What `make` answers, and the packages whose files it read for a game root's declarations.
fn packages_read<T>(make: impl FnOnce() -> T) -> (T, u64) {
    DECLARATIONS_READ_FOR_TEST.with(|read| read.set(0));
    let made = make();
    (made, DECLARATIONS_READ_FOR_TEST.with(std::cell::Cell::get))
}

/// The composer-mode report of `schedule`.
fn composed_report(schedule: &crate::ConfiguredStandardPackSchedule) -> Value {
    crate::composed_suspension_report_within(
        &crate::ComposedSuspensionReportRequest {
            config_path: Path::new("actingd.config.json"),
            config_modified_unix_ms: None,
            schedule,
        },
        whole(),
    )
    .unwrap_or_else(|error| panic!("actingd suspended in composer mode: {error}"))
}

/// The configuration's rules as the report reads them.
fn in_use(config: &RuntimeHostConfig) -> crate::ConfiguredStandardPackSchedule {
    crate::standard_pack_schedule_in_use(config, whole())
        .unwrap_or_else(|error| panic!("the schedule in use: {error}"))
}

/// `report` without the member that says which schedule it was judged by.
fn but_its_schedule(mut report: Value) -> Value {
    report
        .as_object_mut()
        .expect("a report")
        .remove("schedule")
        .expect("a report says its schedule");
    report
}

#[test]
fn diag_s2_a_the_report_is_judged_by_the_generation_in_use_and_reads_no_package_for_it() {
    let (hold, release, finished) = PackAdmissionHold::open();
    let scene = Scene::start(hold);
    scene.suspend(&release, &finished);
    let config = scene.config();
    let Scene {
        host, state, packs, ..
    } = scene;
    host.close().expect("close the host");

    let (composed, read) = packages_read(|| {
        crate::compose_configured_standard_packs(&config)
            .unwrap_or_else(|error| panic!("compose the configuration's rules: {error}"))
    });
    assert!(read > 0, "setup: composing reads each registered package");
    let (active, read) = packages_read(|| in_use(&config));
    assert_eq!(read, 0, "the generation in use names its packages itself");
    assert!(active.problem_warnings().is_empty());

    let report = composed_report(&active);
    assert_eq!(
        report["schedule"]["basis"],
        json!("active_generation"),
        "{report:#}"
    );
    assert!(
        report["schedule"]["catalog_hash"]
            .as_str()
            .is_some_and(|hash| hash.starts_with("sha256:")),
        "{report:#}"
    );
    assert_eq!(
        report["packs"][0]["package_id"],
        json!(REFUSED_ID),
        "setup: the report has a row its bindings measure: {report:#}"
    );
    let report = but_its_schedule(report);
    assert_eq!(
        report,
        but_its_schedule(composed_report(&composed)),
        "the same rules composed now give the same report"
    );

    // A file of the game root that no longer reads: composing now refuses the game, and the report
    // judged by the generation in use says nothing of it.
    fs::write(packs.path().join(GAME_A).join("schedule.json"), b"{").expect("a broken file");
    let refused = crate::compose_configured_standard_packs(&config)
        .unwrap_or_else(|error| panic!("compose the configuration's rules: {error}"));
    assert!(
        !refused.problem_warnings().is_empty(),
        "setup: the game is refused now"
    );
    assert_eq!(but_its_schedule(composed_report(&in_use(&config))), report);
    drop(state);
}

#[test]
fn diag_s2_b_without_a_generation_in_use_the_rules_are_composed_now_and_the_report_says_why() {
    // Game A's root with one rule, which composes now for the one instance bound to it.
    let packs = TempDir::new().expect("the standard-pack root");
    write_json(
        &packs.path().join(GAME_A).join("bundle.json"),
        &bundle(GAME_A, SERVER_A, &["fixture.read"]),
    );
    write_json(
        &packs.path().join(GAME_A).join("schedule.json"),
        &schedule_a(&[("fixture.read", "fixture.read", 100)]),
    );
    let composer = |root: &TempDir| {
        let mut facts = policy_facts();
        facts.outcomes.clear();
        facts.instances = vec![InstanceSnapshot {
            instance_id: POLICY_INSTANCE_ALIAS.to_owned(),
            server_id: SERVER_A.to_owned(),
            game_id: GAME_A.to_owned(),
            host_id: "fixture-host-a".to_owned(),
            available: true,
            capability_operation_ids: vec![
                actingcommand_policy::STANDARD_PACK_OPERATION_ID.to_owned(),
            ],
            preferred_task_ids: Vec::new(),
        }];
        config(root)
            .with_policy_inputs(PolicyInputSnapshot::new(facts, policy_resources()))
            .with_standard_packs_root(Some(packs.path().to_owned()))
            .with_standard_pack_schedule(true)
    };
    let says = |root: &TempDir| {
        let schedule = in_use(&composer(root));
        (
            serde_json::to_value(schedule.basis()).expect("a basis"),
            schedule.problem_warnings().first().cloned(),
        )
    };

    // No Runtime composed one yet.
    let empty = TempDir::new().expect("the state root");
    super::lean_scale::formal_root(empty.path());
    assert_eq!(
        says(&empty),
        (
            json!({"basis": "composed_now", "why": "no_active_generation"}),
            Some("schedule_composed_now:no_active_generation".to_owned())
        )
    );

    // A configured catalog's generation is active, which composed nothing.
    let root = TempDir::new().expect("the state root");
    let host = host_with_state(&root, POLICY_INSTANCE_ALIAS, Arc::new(FakeState::default()));
    for version in [1, 2] {
        host.activate_policy_catalog(&policy_sources(version))
            .expect("activate a configured catalog");
    }
    host.close().expect("close the host");
    assert_eq!(
        says(&root),
        (
            json!({"basis": "composed_now", "why": "active_not_composed"}),
            Some("schedule_composed_now:active_not_composed".to_owned())
        )
    );

    // The pointer names the first generation, and the ledger's newest activation the second, as in
    // `gate_preview_reread`: which one is in use is not known.
    RuntimeDatabase::open_existing(root.path(), false)
        .expect("the root's database")
        .connection(DatabaseLocation::OpenExistingDatabase.location())
        .expect("connection")
        .execute_batch(
            "BEGIN IMMEDIATE;
            DELETE FROM state_documents WHERE state_key='policy.catalog.active';
            DELETE FROM state_document_history WHERE state_key='policy.catalog.active' AND revision>1;
            INSERT INTO state_documents SELECT * FROM state_document_history WHERE state_key='policy.catalog.active' AND revision=1;
            COMMIT;",
        )
        .expect("retain the older pointer with the later ledger records");
    let (basis, warning) = says(&root);
    assert_eq!(basis["why"], json!("active_unverified"), "{basis:#}");
    assert_eq!(
        basis["failure"]["code"],
        json!("catalog_active_source_mismatch"),
        "{basis:#}"
    );
    assert_eq!(
        warning.as_deref(),
        Some("schedule_composed_now:active_unverified")
    );

    // The report carries both.
    let report = composed_report(&in_use(&composer(&root)));
    assert_eq!(report["schedule"], basis, "{report:#}");
    assert_eq!(warnings(&report).first(), warning.as_ref(), "{report:#}");
}

/// The pairs of the large shape: [`SHAPE_TASKS`] tasks on each of [`SHAPE_INSTANCES`] instances,
/// every third pair paused and the others settled as successes.
const SHAPE_INSTANCES: usize = 12;
const SHAPE_TASKS: usize = 5;
const SHORT_HISTORY: u64 = 3_000;
const LONG_HISTORY: u64 = 12_000;

/// The SQLite steps and rows of a report on a root with the large shape's pairs and `history`
/// synthetic records after them, and how many pairs it lists as suspended.
fn work_behind(history: u64) -> (u64, u64, usize) {
    let root = TempDir::new().expect("the state root");
    super::lean_scale::formal_root(root.path());
    let appender = Appender::open(&root);
    let mut at_unix_ms = NOW_UNIX_MS - 2 * HOUR_MS;
    appender.started(at_unix_ms);
    let mut paused_pairs = 0;
    for instance in 0..SHAPE_INSTANCES {
        let instance_id = format!("fixture-shape-{instance:02}");
        for task in 0..SHAPE_TASKS {
            at_unix_ms += 1_000;
            let task_id = format!("fixture.diag-s2.shape-{task}");
            let fails = (instance + task).is_multiple_of(3);
            let (outcome, failures) = if fails {
                paused_pairs += 1;
                (paused(at_unix_ms, 1), 1)
            } else {
                (PolicyExecutionOutcome::Succeeded { runtime_ms: 1_000 }, 0)
            };
            let dispatch = appender.run(
                FixtureRun {
                    at_unix_ms,
                    task_id: &task_id,
                    instance_id: &instance_id,
                    decision_id: &format!("decision.diag-s2.shape-{instance:02}-{task}"),
                    outcome,
                },
                failures,
            );
            appender.control(
                at_unix_ms + 200,
                (task_id.as_str(), instance_id.as_str()),
                vec![dispatch],
            );
        }
    }
    appender.close();
    let mut spec = SyntheticLedgerSpec::new(
        history,
        vec![SyntheticInstance {
            alias: "fixture-synthetic".to_owned(),
            instance_id: super::lean_scale::scale_instance_id(),
        }],
    );
    spec.first_timestamp_unix_ms = NOW_UNIX_MS;
    let database = RuntimeDatabase::open_existing(root.path(), false).expect("the root's database");
    write_synthetic_ledger(&database, &spec).expect("the synthetic history");
    drop(database);

    let recorder = ThreadStatementRecorder::start();
    let report = report_within(&root, whole());
    let statements = recorder.take();
    drop(recorder);
    assert_eq!(report["unread"], json!([]), "{report:#}");
    let listed = report["suspended"]
        .as_array()
        .unwrap_or_else(|| panic!("the suspended pairs: {report:#}"))
        .len();
    assert_eq!(listed, paused_pairs, "{report:#}");
    (
        statements.iter().map(|run| run.vm_steps).sum(),
        statements.iter().map(|run| run.rows).sum(),
        listed,
    )
}

#[test]
fn diag_s2_c_the_reports_work_follows_its_pairs_and_not_the_ledgers_length() {
    let (short_steps, short_rows, listed) = work_behind(SHORT_HISTORY);
    let (long_steps, long_rows, still_listed) = work_behind(LONG_HISTORY);
    assert!(listed > 0, "setup: pairs to list");
    assert_eq!(still_listed, listed);
    assert_eq!(long_rows, short_rows, "the same rows are read");
    assert!(
        long_steps * 2 <= short_steps * 3,
        "four times the history: {long_steps} steps against {short_steps}"
    );
}

/// The outcome of a remedy round's stop: its text values are not needed, for the entry then names
/// its record alone.
fn stop() -> Outcome {
    Outcome::new(PolicyCode::PolicyRemedyUnchosen)
}

/// A closed state root whose pairs ran for the last time ten days before its head, with a daemon
/// start at `started_at_unix_ms` and a remedy stop ten days, sixty hours and a day before the head:
///
/// - [`REPEATED`] failed twice with the same error, with three runs of the other instance between
///   the two; its value record names the later run alone;
/// - [`STOPPED`] failed and was then stopped; its value record names both;
/// - [`UNRECORDED`] failed after the last value record, and has none.
fn aged_root(started_at_unix_ms: u64) -> TempDir {
    let root = TempDir::new().expect("the state root");
    super::lean_scale::formal_root(root.path());
    let appender = Appender::open(&root);
    let long_ago = NOW_UNIX_MS - 240 * HOUR_MS;
    let run = |minute: u64, (task_id, instance_id): (&str, &str), outcome, failures| {
        appender.run(
            FixtureRun {
                at_unix_ms: long_ago + minute * 60_000,
                task_id,
                instance_id,
                decision_id: &format!("decision.diag-s2.{minute}"),
                outcome,
            },
            failures,
        )
    };
    let own = |task_id: &'static str| (task_id, POLICY_INSTANCE_ALIAS);
    let success = || PolicyExecutionOutcome::Succeeded { runtime_ms: 1_000 };

    run(0, own(REPEATED), paused(long_ago, 1), 1);
    let mut other = None;
    for minute in 1..=3 {
        other = Some(run(minute, (REPEATED, OTHER_INSTANCE), success(), 0));
    }
    let repeated = run(4, own(REPEATED), paused(long_ago + 4 * 60_000, 2), 2);
    let failed = run(5, own(STOPPED), paused(long_ago + 5 * 60_000, 1), 1);
    let stopped = run(
        6,
        own(STOPPED),
        PolicyExecutionOutcome::Stopped {
            outcome: Outcome::new(RuntimeErrorCode::ContainedTaskCancelled),
            runtime_ms: 1_000,
        },
        1,
    );
    let recorded = long_ago + 7 * 60_000;
    for (pair, dispatches) in [
        (
            (REPEATED, OTHER_INSTANCE),
            other.into_iter().collect::<Vec<_>>(),
        ),
        (own(REPEATED), vec![repeated]),
        (own(STOPPED), vec![failed, stopped]),
    ] {
        appender.control(recorded, pair, dispatches);
    }
    run(8, own(UNRECORDED), paused(long_ago + 8 * 60_000, 1), 1);

    let signal = |hours: u64, round: &str| {
        appender.signal(
            NOW_UNIX_MS - hours * HOUR_MS,
            &format!("signal:remedy:stopped:{round}"),
            REPEATED,
            stop(),
        );
    };
    signal(239, "ten-days");
    let mut rounds = vec![(60, "sixty-hours"), (24, "one-day")];
    rounds.retain(|(hours, round)| {
        let before = NOW_UNIX_MS - hours * HOUR_MS < started_at_unix_ms;
        if before {
            signal(*hours, round);
        }
        !before
    });
    appender.started(started_at_unix_ms);
    for (hours, round) in rounds {
        signal(hours, round);
    }
    appender.fact(
        NOW_UNIX_MS,
        "task.fixture-filler.attempts",
        FactValue::Integer(1),
    );
    appender.close();
    root
}

#[test]
fn diag_s2_d_a_deadline_leaves_an_unread_table_null_and_named_and_keeps_the_rows_read() {
    let root = aged_root(NOW_UNIX_MS - 72 * HOUR_MS);
    let complete = report_within(&root, whole());
    assert_eq!(complete["unread"], json!([]), "{complete:#}");
    assert!(complete.get("read_in_part").is_none(), "{complete:#}");
    assert!(
        !warnings(&complete).contains(&"ledger_read_incomplete".to_owned()),
        "{complete:#}"
    );
    let looks = looks_of_whole_report(&root);
    let (mut kept_in_part, mut read_and_unread) = (0, 0);
    for ahead in 0..looks {
        let report = report_at(&root, ahead);
        assert_unread_is_named(&report, &complete, ahead);
        kept_in_part += u64::from(report.get("read_in_part").is_some());
        let unread = report["unread"].as_array().map_or(0, Vec::len);
        read_and_unread += u64::from(unread > 0 && unread < TABLES.len());
    }
    assert!(
        kept_in_part > 0,
        "a deadline passed in the middle of a table ({looks} looks)"
    );
    assert!(
        read_and_unread > 0,
        "a deadline passed after one table and before another ({looks} looks)"
    );

    // In the middle of a statement: with a look every few steps the clock is looked at more often
    // than between the rows, and the report it stops there is held to the same.
    let often = |ahead: u64| {
        let clock = LedgerReadClock::arm(ahead);
        let report = report_within(
            &root,
            SuspendedReadBudget {
                check_vm_steps: 5,
                ..SuspendedReadBudget::until(Some(clock.deadline()))
            },
        );
        let taken = clock.looks();
        drop(clock);
        (report, taken)
    };
    let (_, looks_inside) = often(u64::MAX);
    assert!(
        looks_inside > looks,
        "{looks_inside} looks inside the statements against {looks}"
    );
    for ahead in spread(0, looks_inside - 1) {
        let (report, _) = often(ahead);
        assert_unread_is_named(&report, &complete, ahead);
    }
}

/// A report a deadline cut after `ahead` looks, against the whole one: `null` and named are the same
/// tables, a list is the whole report's, each row kept of an unread table is one of the whole
/// report's, and the warning says that something is missing.
fn assert_unread_is_named(report: &Value, complete: &Value, ahead: u64) {
    let unread = report["unread"]
        .as_array()
        .unwrap_or_else(|| panic!("{ahead}: {report:#}"));
    for table in TABLES {
        let named = unread.contains(&json!(table));
        let value = report
            .get(table)
            .unwrap_or_else(|| panic!("{ahead}: {table} has a member: {report:#}"));
        assert_eq!(value.is_null(), named, "{ahead}: {table}: {report:#}");
        if !named && table != "suspended" {
            assert_eq!(value, &complete[table], "{ahead}: {table}: {report:#}");
        }
        // A suspended pair whose run was not read is listed without what the run tells.
        let pairs = |rows: &Value| {
            rows.as_array()
                .into_iter()
                .flatten()
                .map(|row| row["task_id"].clone())
                .collect::<Vec<_>>()
        };
        if !named && table == "suspended" {
            assert_eq!(
                pairs(value),
                pairs(&complete[table]),
                "{ahead}: {table}: {report:#}"
            );
        }
        let Some(part) = report
            .get("read_in_part")
            .and_then(|in_part| in_part.get(table))
        else {
            continue;
        };
        assert!(named, "{ahead}: {table} was read whole: {report:#}");
        let rows = part.as_array().map_or(0, Vec::len);
        assert!(rows > 0, "{ahead}: {table}: {report:#}");
        let of_whole = complete[table].as_array().expect("the whole table");
        for row in part.as_array().into_iter().flatten() {
            assert!(
                of_whole.iter().any(|known| {
                    known["task_id"] == row["task_id"] && known["signal_id"] == row["signal_id"]
                }),
                "{ahead}: {table}: {report:#}"
            );
        }
    }
    assert_eq!(
        warnings(report).last().map(String::as_str),
        Some("ledger_read_incomplete"),
        "{ahead}: {report:#}"
    );
}

#[test]
fn diag_s2_e_an_old_pair_is_found_by_the_indexes_and_old_signals_are_not_read() {
    // The latest start lies before the last 48 h: the signals since it are read.
    let started = NOW_UNIX_MS - 72 * HOUR_MS;
    let report = report_within(&aged_root(started), whole());
    assert_eq!(report["unread"], json!([]), "{report:#}");
    assert_eq!(
        report["daemon_started_at_unix_ms"],
        json!(started),
        "{report:#}"
    );
    let pairs = report["suspended"]
        .as_array()
        .unwrap_or_else(|| panic!("the suspended pairs: {report:#}"));
    assert_eq!(
        pairs
            .iter()
            .map(|pair| (
                pair["task_id"].as_str().expect("a task"),
                pair["instance_id"].as_str().expect("an instance"),
                pair["paused"]["decision_id"].as_str().expect("a decision"),
            ))
            .collect::<Vec<_>>(),
        [
            (REPEATED, POLICY_INSTANCE_ALIAS, "decision.diag-s2.4"),
            (STOPPED, POLICY_INSTANCE_ALIAS, "decision.diag-s2.5"),
            (UNRECORDED, POLICY_INSTANCE_ALIAS, "decision.diag-s2.8"),
        ],
        "each by its latest run that counts: {report:#}"
    );
    let (repeated, unrecorded) = (&pairs[0], &pairs[2]);
    let (latest, previous) = (
        repeated["paused"]["execution_sequence"]
            .as_u64()
            .expect("the latest run"),
        repeated["previous"]["execution_sequence"]
            .as_u64()
            .unwrap_or_else(|| panic!("the run before it: {report:#}")),
    );
    // Each run is seven records, and three runs of the other instance lie between the two.
    assert_eq!(latest - previous, 4 * 7, "the pair's own run: {report:#}");
    assert_eq!(unrecorded["previous"], Value::Null, "{report:#}");

    let rounds = |report: &Value| {
        report["remedies"]
            .as_array()
            .unwrap_or_else(|| panic!("the remedy stops: {report:#}"))
            .iter()
            .map(|stop| {
                stop["signal_id"]
                    .as_str()
                    .expect("a record's id")
                    .to_owned()
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        rounds(&report),
        [
            "signal:remedy:stopped:one-day",
            "signal:remedy:stopped:sixty-hours"
        ],
        "{report:#}"
    );
    assert_eq!(
        report["signals_since"]["unix_ms"],
        json!(NOW_UNIX_MS - 48 * HOUR_MS),
        "{report:#}"
    );
    assert!(
        report["signals_since"]["daemon_start_sequence"].is_u64(),
        "{report:#}"
    );

    // The latest start lies within them: the last 48 h are read, before the start too.
    let report = report_within(&aged_root(NOW_UNIX_MS - HOUR_MS), whole());
    assert_eq!(
        rounds(&report),
        ["signal:remedy:stopped:one-day"],
        "{report:#}"
    );
}
