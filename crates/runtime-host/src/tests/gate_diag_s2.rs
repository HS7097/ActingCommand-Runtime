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
// - c: the pairs and the last two days' activity are what the report's work follows: with four times
//   the earlier runs of the same 288 pairs (every record of them a read by type alone would scan) and
//   four times the capture records after them it costs no more than half as many SQLite steps again,
//   and reads the same rows.
// - d: whatever look the deadline passes at, in the middle of a statement too, a table that is a
//   list is the whole report's list; one that was not read whole is `null`, never an empty list, and
//   named in `unread`, and its rows that were read stay, as the whole report has them
//   (`read_in_part`). Which pairs are paused is read before the planning signals: where `suspended`
//   was not read, no table of the signals was, and a deadline passes between the two.
// - e: a pair that ran for the last time long before the range of the planning signals is listed by
//   its latest counting run, found through its value record, with the run before it, found through
//   the run index; the planning signals reach back to the latest daemon start and 48 h, and the
//   report says so (`signals_since`).
// - f: a run index that lags the ledger and ends between two dispatches of a pair tells nothing of
//   the pair: `suspended` and `lifted` are `null` and named, where the dispatch the index still holds
//   would have shown the pair as lifted while it is paused. A pair no failure in a row of which ends
//   at its latest completed dispatch is not paused whatever the index lacks: then only `repeating` is.
// - g: the rows of the report are those of a read of every dispatch intent and every execution record
//   of the ledger, as the report read them until 0.12.205, row by row: for every history of three runs
//   over a success, a pause, a failure that does not accumulate, a maintenance end, a stop and a late
//   settlement, and for every history of two with an interrupted settlement too, whose last execution
//   was recorded after the latest value record.
//
// Closed state roots an offline writer extends (`gate_rl1c_fix2::Appender`), and RL-1c's
// composer-mode host (`gate_rl1c::Scene`). Work is counted in SQLite steps, rows and packages read;
// a deadline is the fake read clock's. No sleep, no wall clock.

use super::clock_slot_report::ledger_events;
use super::gate_386_sr3::REFUSED_ID;
use super::gate_468_s4b::{rewrite_run_index, stored};
use super::gate_rl1b::{GAME_A, SERVER_A, bundle, schedule_a, write_json};
use super::gate_rl1c::Scene;
use super::gate_rl1c_fix2::{
    Appender, FixtureRun, TABLES, looks_of_whole_report, paused, report_at, report_within, warnings,
};
use super::gate_rl1c_follow::spread;
use super::*;
use crate::SuspendedReadBudget;
use crate::codes::{HostCode, MaintenanceCode};
use crate::failure_identity::{FailureIdentity, IdentityFrame, IdentityPackage, identifier_text};
use crate::host::DECLARATIONS_READ_FOR_TEST;
use crate::pack_admission::PackAdmissionHold;
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::{Outcome, RemedyProblem};
use actingcommand_contract::{
    EventLinksDraft, FactValue, PolicyConditionSettlement, PolicyFailureRecord,
    PolicyJournalDispatchRecord, RuntimePayload, scheduled_failure_code_str,
};
use actingcommand_ledger::{
    LedgerReadClock, SyntheticInstance, SyntheticLedgerSpec, SyntheticScheduleSpec,
    ThreadStatementRecorder, write_synthetic_ledger, write_synthetic_schedule,
};
use actingcommand_policy::PolicyCode;
use actingcommand_runtime_database::{DatabaseLocation, RuntimeDatabase};
use serde_json::{Value, json};
use std::ops::Range;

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

/// The pairs of the large shape: [`SHAPE_TASKS`] tasks on each of [`SHAPE_INSTANCES`] instances, more
/// than one statement or one page takes of them (256). Every third pair fails and is paused in each
/// round (`SyntheticScheduleSpec`).
const SHAPE_INSTANCES: u64 = 32;
const SHAPE_TASKS: u64 = 9;
const SHAPE_PAIRS: u64 = SHAPE_INSTANCES * SHAPE_TASKS;
/// The histories: the rounds of the pairs' runs before their latest one, and the capture records
/// after it. Even the short one holds more old records than the last page of a walk or of a look
/// back takes, so that both reports read the same rows: a look back takes 64 dispatches of a task,
/// two rounds of it, and one that reached the first round would read the ledger's first record, whose
/// check reads one row less than any other's, for no record is before it.
const SHORT_HISTORY: (u64, u64) = (3, 1_000);
const LONG_HISTORY: (u64, u64) = (12, 4_000);

/// The SQLite steps and rows of a report on a root of the large shape whose pairs ran
/// `earlier_rounds` times before their latest run and whose ledger goes on with `later_records`
/// capture records.
fn work_behind((earlier_rounds, later_records): (u64, u64)) -> (u64, u64) {
    let root = TempDir::new().expect("the state root");
    super::lean_scale::formal_root(root.path());
    let database = RuntimeDatabase::open_existing(root.path(), false).expect("the root's database");
    let instance = |index: u64| SyntheticInstance {
        alias: format!("fixture-shape-{index:02}"),
        instance_id: serde_json::from_str(&format!("\"instance_{index:032x}\""))
            .expect("a fixture instance id"),
    };
    let scheduled = write_synthetic_schedule(
        &database,
        &SyntheticScheduleSpec {
            instances: (1..=SHAPE_INSTANCES).map(instance).collect(),
            tasks: SHAPE_TASKS,
            rounds: earlier_rounds + 1,
            started_at_unix_ms: NOW_UNIX_MS - 2 * HOUR_MS,
            round_interval_ms: 7 * 24 * HOUR_MS,
        },
    )
    .expect("the scheduled runs");
    // What a report that read a type whole would read, which the report read until 0.12.205.
    for scanned in [
        "policy.dispatch_intent",
        "policy.dispatch_admitted",
        "policy.execution_recorded",
        "policy.control_state_recorded",
        "policy.planning_signal_observed",
    ] {
        assert_eq!(
            scheduled.record_types[scanned],
            SHAPE_PAIRS * (earlier_rounds + 1),
            "setup: {scanned}"
        );
    }
    let mut spec = SyntheticLedgerSpec::new(
        later_records,
        vec![SyntheticInstance {
            alias: "fixture-synthetic".to_owned(),
            instance_id: super::lean_scale::scale_instance_id(),
        }],
    );
    spec.first_timestamp_unix_ms = NOW_UNIX_MS;
    write_synthetic_ledger(&database, &spec).expect("the synthetic history");
    drop(database);

    let recorder = ThreadStatementRecorder::start();
    let report = report_within(&root, whole());
    let statements = recorder.take();
    drop(recorder);
    assert_eq!(report["unread"], json!([]), "{report:#}");
    let suspended = report["suspended"]
        .as_array()
        .unwrap_or_else(|| panic!("the suspended pairs: {report:#}"));
    assert_eq!(suspended.len() as u64, SHAPE_PAIRS / 3);
    for pair in suspended {
        assert!(
            pair["previous"]["execution_sequence"].is_u64(),
            "the failed run before it, by the run index: {pair:#}"
        );
    }
    assert_eq!(
        report["clock_slots_total"],
        json!(SHAPE_PAIRS),
        "the signals of the latest round, and none before it"
    );
    (
        statements.iter().map(|run| run.vm_steps).sum(),
        statements.iter().map(|run| run.rows).sum(),
    )
}

#[test]
fn diag_s2_c_the_reports_work_follows_its_pairs_and_not_the_ledgers_length() {
    let (short_steps, short_rows) = work_behind(SHORT_HISTORY);
    let (long_steps, long_rows) = work_behind(LONG_HISTORY);
    assert_eq!(long_rows, short_rows, "the same rows are read");
    assert!(
        long_steps * 2 <= short_steps * 3,
        "four times the history: {long_steps} steps against {short_steps}"
    );
}

/// The outcome of the stop of a remedy round of [`REPEATED`], with the values its code requires.
fn stop(round: &str) -> Outcome {
    Outcome::new(PolicyCode::PolicyRemedyUnchosen)
        .task_id(REPEATED)
        .instance_id(POLICY_INSTANCE_ALIAS)
        .decision_id(format!("decision.diag-s2.{round}"))
        .outcome_key("fixture_blocked")
        .need("fixture_need")
        .remedy_problem(RemedyProblem::NoChoice)
        .remedy_inputs_digest(format!("sha256:{}", "a".repeat(64)))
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
            stop(round),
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
    let (mut kept_in_part, mut read_and_unread, mut paused_without_signals) = (0, 0, 0);
    for ahead in 0..looks {
        let report = report_at(&root, ahead);
        assert_unread_is_named(&report, &complete, ahead);
        kept_in_part += u64::from(report.get("read_in_part").is_some());
        let unread = report["unread"].as_array().map_or(0, Vec::len);
        read_and_unread += u64::from(unread > 0 && unread < TABLES.len());
        // The signals are read once every pair's pause is judged.
        let signals_read = !report["remedies"].is_null();
        let pauses_read = report["suspended"].is_array() && report["lifted"].is_array();
        assert!(
            pauses_read || !signals_read,
            "{ahead}: the signals were read before the pauses: {report:#}"
        );
        paused_without_signals += u64::from(pauses_read && !signals_read);
    }
    assert!(
        paused_without_signals > 0,
        "a deadline the signals use up leaves the pauses read ({looks} looks)"
    );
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
                    known["task_id"] == row["task_id"]
                        && known["recorded_sequence"] == row["recorded_sequence"]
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

    let stopped_at = |report: &Value| {
        report["remedies"]
            .as_array()
            .unwrap_or_else(|| panic!("the remedy stops: {report:#}"))
            .iter()
            .map(|stop| {
                stop["recorded_at_unix_ms"]
                    .as_u64()
                    .unwrap_or_else(|| panic!("a stop that reads back: {report:#}"))
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        stopped_at(&report),
        [NOW_UNIX_MS - 24 * HOUR_MS, NOW_UNIX_MS - 60 * HOUR_MS],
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
        stopped_at(&report),
        [NOW_UNIX_MS - 24 * HOUR_MS],
        "{report:#}"
    );
}

/// How a scheduled run ended, as the policy records it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    Succeeded,
    /// It failed and paused its pair.
    Paused,
    /// It failed with an error that does not accumulate.
    NotAccumulating,
    /// A maintenance page ended it and a condition settled it: no failure in a row.
    Maintenance,
    /// A person stopped it: it does not count for its pair.
    Stopped,
    /// An earlier start refused to settle it and a later one settled it as interrupted: it does not
    /// count for its pair either.
    Late,
    /// The next start settled it as interrupted: the first in a row is lifted by that start.
    Interrupted,
}

/// The ends of (g): a history of two runs is made of all of them, one of three of those before the
/// last.
static ENDS: [End; 7] = [
    End::Succeeded,
    End::Paused,
    End::NotAccumulating,
    End::Maintenance,
    End::Stopped,
    End::Late,
    End::Interrupted,
];

/// The failures of a pair as its settlements leave them: those in a row, which the value record
/// keeps (`policy_host::failures_through`), and those of its latest error, which the execution
/// record keeps.
#[derive(Debug, Clone, Copy, Default)]
struct Failures {
    in_a_row: u64,
    of_one_error: Option<(End, u16)>,
}

impl Failures {
    /// Settles a run that ended as `end`: the count its own execution record keeps.
    fn settle(&mut self, end: End) -> u16 {
        let before = self.of_one_error;
        let count = match before {
            Some((same, count)) if same == end => count + 1,
            _ => 1,
        };
        match end {
            End::Succeeded => *self = Self::default(),
            End::Paused | End::NotAccumulating | End::Interrupted => {
                self.in_a_row += 1;
                self.of_one_error = Some((end, count));
            }
            End::Maintenance => return before.map_or(0, |(_, count)| count),
            End::Stopped | End::Late => {}
        }
        count
    }
}

/// The policy's record of the run `decision_id` that ended as `end`, the `count`th of its error in a
/// row.
fn outcome_of(end: End, count: u16, at_unix_ms: u64, decision_id: &str) -> PolicyExecutionOutcome {
    let not_accumulating = |base: &str| {
        FailureIdentity {
            base: base.to_owned(),
            key: "0".repeat(12),
            main: IdentityPackage {
                id_hash: "0a1b2c3d".to_owned(),
                hash: "0123456789ab".to_owned(),
            },
            layers: Vec::new(),
            frame: IdentityFrame::unique(decision_id),
        }
        .encode()
    };
    let PolicyExecutionOutcome::Failed { mut failure } = paused(at_unix_ms, count) else {
        panic!("a paused run failed");
    };
    match end {
        End::Succeeded => return PolicyExecutionOutcome::Succeeded { runtime_ms: 1_000 },
        End::Stopped => {
            return PolicyExecutionOutcome::Stopped {
                outcome: Outcome::new(RuntimeErrorCode::ContainedTaskCancelled),
                runtime_ms: 1_000,
            };
        }
        End::Paused => {}
        End::NotAccumulating | End::Maintenance => {
            failure.original_class = PolicyFailureClass::Recoverable;
            failure.effective_class = PolicyFailureClass::Recoverable;
            failure.disposition = PolicyFailureDisposition::Continue;
            failure.failure_identity = Some(not_accumulating("page_confirmation_failed"));
        }
        End::Late | End::Interrupted => {
            failure.outcome = Outcome::new(SharedCode::PolicySettlementInterrupted);
            failure.failure_identity = None;
        }
    }
    if end == End::Maintenance {
        failure.outcome = Outcome::new(MaintenanceCode::RunEnded).page_id("fixture/maintenance");
        failure.failure_identity = Some(not_accumulating("contained_task_maintenance"));
        failure.condition = Some(PolicyConditionSettlement {
            refunded: true,
            count: 1,
            expires_at_unix_ms: at_unix_ms + HOUR_MS,
        });
    }
    PolicyExecutionOutcome::Failed { failure }
}

#[test]
fn diag_s2_f_a_lagging_run_index_tells_nothing_of_a_pair_and_never_shows_it_lifted() {
    // Three runs of one pair: interrupted, which the start lifted; then failed, which paused it; then
    // settled late, which does not count. The value record names the third alone, so the second is
    // found by the run index.
    let root = TempDir::new().expect("the state root");
    super::lean_scale::formal_root(root.path());
    let appender = Appender::open(&root);
    let pair = (REPEATED, POLICY_INSTANCE_ALIAS);
    let at = |minute: u64| NOW_UNIX_MS - HOUR_MS + minute * 60_000;
    let run = |minute: u64, decision_id, end, failures| {
        appender.run(
            FixtureRun {
                at_unix_ms: at(minute),
                task_id: pair.0,
                instance_id: pair.1,
                decision_id,
                outcome: outcome_of(end, 1, at(minute), decision_id),
            },
            failures,
        )
    };
    let lifted = run(0, "decision.diag-s2.lifted", End::Interrupted, 1);
    let holds = run(1, "decision.diag-s2.holds", End::Paused, 2);
    let late_links = appender.run_links();
    let late = "decision.diag-s2.late";
    let intent_sequence = appender.intent(at(2), &late_links, pair, late);
    let refused = appender.refusal(at(2), &late_links, pair);
    let execution = appender.execution(
        &late_links,
        FixtureRun {
            at_unix_ms: at(2),
            task_id: pair.0,
            instance_id: pair.1,
            decision_id: late,
            outcome: outcome_of(End::Late, 1, at(2), late),
        },
    );
    appender.control(
        at(3),
        pair,
        vec![PolicyJournalDispatchRecord {
            intent_sequence,
            admitted_sequence: Some(refused),
            completed_sequence: Some(execution),
            failures: Some(2),
        }],
    );
    appender.close();

    let report = report_within(&root, whole());
    assert_eq!(report["unread"], json!([]), "{report:#}");
    assert_eq!(report["lifted"], json!([]), "{report:#}");
    assert_eq!(
        report["suspended"][0]["paused"]["decision_id"],
        json!("decision.diag-s2.holds"),
        "{report:#}"
    );

    // The index ends between the first two dispatches: it holds the lifted one alone.
    assert!(lifted.intent_sequence < holds.intent_sequence);
    end_run_index_at(&root, holds.intent_sequence - 1);
    let report = report_within(&root, whole());
    for table in ["suspended", "lifted", "repeating"] {
        assert_eq!(report.get(table), Some(&Value::Null), "{table}: {report:#}");
    }
    assert_eq!(
        report["unread"],
        json!(["suspended", "lifted", "repeating"]),
        "{report:#}"
    );
    assert!(
        report.get("read_in_part").is_none(),
        "no row of the pair in its place: {report:#}"
    );
    assert_eq!(
        warnings(&report).last().map(String::as_str),
        Some("ledger_read_incomplete"),
        "{report:#}"
    );

    // A pair whose only run was stopped: no failure in a row, so it is not paused, whatever the
    // index lacks.
    let root = TempDir::new().expect("the state root");
    super::lean_scale::formal_root(root.path());
    let appender = Appender::open(&root);
    for second in [2, 1] {
        appender.started(NOW_UNIX_MS - second * 1_000);
    }
    let stopped = appender.run(
        FixtureRun {
            at_unix_ms: NOW_UNIX_MS,
            task_id: pair.0,
            instance_id: pair.1,
            decision_id: "decision.diag-s2.stopped",
            outcome: outcome_of(End::Stopped, 1, NOW_UNIX_MS, "decision.diag-s2.stopped"),
        },
        0,
    );
    appender.control(NOW_UNIX_MS + 1_000, pair, vec![stopped]);
    appender.close();
    end_run_index_at(&root, stopped.intent_sequence - 2);
    let report = report_within(&root, whole());
    assert_eq!(report["unread"], json!(["repeating"]), "{report:#}");
    assert_eq!(report["suspended"], json!([]), "{report:#}");
    assert_eq!(report["lifted"], json!([]), "{report:#}");
}

/// Leaves the run index of the closed `root` as batches that could not write their rows after
/// `through` leave it.
fn end_run_index_at(root: &TempDir, through: u64) {
    rewrite_run_index(
        root,
        &[
            format!(
                "UPDATE ledger_run_facts_extent SET through_sequence={} WHERE singleton=1",
                stored(through)
            ),
            format!(
                "DELETE FROM ledger_run_facts WHERE sequence>{}",
                stored(through)
            ),
        ],
    );
}

/// A pair of (g) with the ends of its runs in admission order.
struct MixedPair {
    task_id: String,
    instance_id: String,
    ends: Vec<End>,
    failures: Failures,
    /// Its completed dispatches as the journal keeps them.
    completed: Vec<(End, PolicyJournalDispatchRecord)>,
}

/// A run of (g) whose dispatch intent is written and whose execution is not.
struct Admitted {
    pair: usize,
    end: End,
    at_unix_ms: u64,
    decision_id: String,
    links: EventLinksDraft,
    intent_sequence: u64,
}

/// The ledger of (g) while it is written. Nothing but the records the pairs' tables are read from:
/// dispatch intents, refusals, execution records and value records.
struct Mix {
    appender: Appender,
    pairs: Vec<MixedPair>,
    at_unix_ms: u64,
}

impl Mix {
    /// Adds the pairs of `histories`, spread over the tasks `<task>-0` to `<task>-2`; their places.
    fn add(&mut self, task: &str, histories: Vec<Vec<End>>) -> Range<usize> {
        let first = self.pairs.len();
        self.pairs.extend(
            histories
                .into_iter()
                .enumerate()
                .map(|(index, ends)| MixedPair {
                    task_id: format!("fixture.diag-s2.{task}-{}", index % 3),
                    instance_id: format!("fixture-mix-{:02}", index / 3),
                    ends,
                    failures: Failures::default(),
                    completed: Vec::new(),
                }),
        );
        first..self.pairs.len()
    }

    /// Writes the dispatch intent of one run of the pair at `pair`, which will end as `end`.
    fn admit(&mut self, pair: usize, end: End) -> Admitted {
        self.at_unix_ms += 1_000;
        let at_unix_ms = self.at_unix_ms;
        let decision_id = format!("decision.diag-s2.mix-{at_unix_ms}");
        let links = self.appender.run_links();
        let of = &self.pairs[pair];
        let intent_sequence = self.appender.intent(
            at_unix_ms,
            &links,
            (of.task_id.as_str(), of.instance_id.as_str()),
            &decision_id,
        );
        Admitted {
            pair,
            end,
            at_unix_ms,
            decision_id,
            links,
            intent_sequence,
        }
    }

    /// Writes the dispatch intents of the run `round` of each of `pairs`.
    fn admit_round(&mut self, pairs: Range<usize>, round: usize) -> Vec<Admitted> {
        pairs
            .map(|pair| {
                let end = self.pairs[pair].ends[round];
                self.admit(pair, end)
            })
            .collect()
    }

    /// Writes the execution record of `run`, after the refusal of a late settlement.
    fn settle(&mut self, run: Admitted) {
        let pair = &mut self.pairs[run.pair];
        let count = pair.failures.settle(run.end);
        if run.end == End::Late {
            self.appender.refusal(
                run.at_unix_ms,
                &run.links,
                (pair.task_id.as_str(), pair.instance_id.as_str()),
            );
        }
        let execution = self.appender.execution(
            &run.links,
            FixtureRun {
                at_unix_ms: run.at_unix_ms,
                task_id: &pair.task_id,
                instance_id: &pair.instance_id,
                decision_id: &run.decision_id,
                outcome: outcome_of(run.end, count, run.at_unix_ms, &run.decision_id),
            },
        );
        pair.completed.push((
            run.end,
            PolicyJournalDispatchRecord {
                completed_sequence: Some(execution),
                failures: Some(pair.failures.in_a_row),
                ..open_dispatch(run.intent_sequence)
            },
        ));
    }

    /// Writes the value record of the pair at `pair` with the dispatches the journal names
    /// (`policy_host::journal_records_of`): the `open` one, the latest completed one in admission
    /// order and, behind a stopped one, the latest that settled.
    fn record(&self, pair: usize, open: Option<u64>) {
        let pair = &self.pairs[pair];
        let mut completed = pair.completed.clone();
        completed.sort_by_key(|(_, dispatch)| dispatch.intent_sequence);
        let settled = completed.iter().rfind(|(end, _)| *end != End::Stopped);
        let mut named = match completed.last() {
            Some((End::Stopped, latest)) => settled
                .map(|(_, dispatch)| *dispatch)
                .into_iter()
                .chain([*latest])
                .collect::<Vec<_>>(),
            latest => latest.map(|(_, dispatch)| *dispatch).into_iter().collect(),
        };
        named.extend(open.map(open_dispatch));
        self.appender.control(
            self.at_unix_ms,
            (pair.task_id.as_str(), pair.instance_id.as_str()),
            named,
        );
    }
}

/// The dispatch whose intent is at `intent_sequence` as a value record names it while it is open. The
/// report never reads the admission, for which the record after the intent stands.
fn open_dispatch(intent_sequence: u64) -> PolicyJournalDispatchRecord {
    PolicyJournalDispatchRecord {
        intent_sequence,
        admitted_sequence: Some(intent_sequence + 1),
        completed_sequence: None,
        failures: None,
    }
}

/// The closed root of (g): see the head of this file.
fn mixed_root() -> TempDir {
    let root = TempDir::new().expect("the state root");
    super::lean_scale::formal_root(root.path());
    let mut mix = Mix {
        appender: Appender::open(&root),
        pairs: Vec::new(),
        at_unix_ms: NOW_UNIX_MS - 2 * HOUR_MS,
    };
    let of_three = ENDS[..6]
        .iter()
        .flat_map(|first| {
            ENDS[..6].iter().flat_map(move |second| {
                ENDS[..6]
                    .iter()
                    .map(move |third| vec![*first, *second, *third])
            })
        })
        .collect::<Vec<_>>();
    let of_two = || {
        ENDS.iter()
            .flat_map(|first| ENDS.iter().map(move |second| vec![*first, *second]))
            .collect::<Vec<_>>()
    };
    // The runs of three rounds: a pair's own earlier run lies more than one page of a look back
    // behind it (64 dispatches of its task). A late settlement is written after every later run.
    let threes = mix.add("three", of_three);
    let mut late = Vec::new();
    for round in 0..3 {
        let admitted = mix.admit_round(threes.clone(), round);
        for run in admitted {
            if run.end == End::Late {
                late.push(run);
            } else {
                mix.settle(run);
            }
        }
    }
    for run in late {
        mix.settle(run);
    }
    // Every other pair has a dispatch of its own still open, without an execution.
    for pair in threes {
        let open = pair
            .is_multiple_of(2)
            .then(|| mix.admit(pair, End::Succeeded).intent_sequence);
        mix.record(pair, open);
    }
    // The last run's execution is recorded after the latest value record: its dispatch open in the
    // pair's value record, or admitted after it too.
    let mut after_the_records = Vec::new();
    for (task, named) in [("open", true), ("later", false)] {
        let pairs = mix.add(task, of_two());
        for run in mix.admit_round(pairs.clone(), 0) {
            mix.settle(run);
        }
        let last = if named {
            mix.admit_round(pairs.clone(), 1)
        } else {
            Vec::new()
        };
        for (place, pair) in pairs.clone().enumerate() {
            mix.record(pair, last.get(place).map(|run| run.intent_sequence));
        }
        after_the_records.push((pairs, last));
    }
    for (pairs, last) in after_the_records {
        let last = if last.is_empty() {
            mix.admit_round(pairs, 1)
        } else {
            last
        };
        for run in last {
            mix.settle(run);
        }
    }
    mix.appender.close();
    root
}

/// One execution of a pair that counts for it, as a read of the whole ledger finds it.
struct Counted {
    intent_sequence: u64,
    sequence: u64,
    run_id: String,
    decision_id: String,
    observed_at_unix_ms: u64,
    outcome: PolicyExecutionOutcome,
}

/// Each pair's executions that count, in admission order, by every dispatch intent and every
/// execution record of the ledger, as the report read them until 0.12.205.
fn counted_by_a_full_read(events: &[PersistedEvent]) -> BTreeMap<(String, String), Vec<Counted>> {
    let mut intents = BTreeMap::new();
    let mut refused = BTreeSet::new();
    let mut pairs = BTreeMap::<(String, String), Vec<Counted>>::new();
    for event in events {
        let run_id = event.links().run_id().map(identifier_text);
        match event.payload() {
            EventPayload::Policy(PolicyPayload::DispatchIntent(payload)) => {
                intents.insert(payload.decision_id().to_owned(), event.sequence());
            }
            EventPayload::Runtime(RuntimePayload::Failed(record))
                if record
                    .outcome()
                    .is(HostCode::PolicySettlementDispatchUnsettled) =>
            {
                refused.insert(run_id.expect("a refusal names its run"));
            }
            EventPayload::Policy(PolicyPayload::ExecutionRecorded(payload)) => {
                let run_id = run_id.expect("an execution names its run");
                let outcome = payload.policy_result().clone();
                let late = crate::policy_host::settled_as_interrupted(&outcome)
                    && refused.contains(&run_id);
                if late || matches!(outcome, PolicyExecutionOutcome::Stopped { .. }) {
                    continue;
                }
                pairs
                    .entry((
                        payload.task_id().to_owned(),
                        payload.instance_id().to_owned(),
                    ))
                    .or_default()
                    .push(Counted {
                        intent_sequence: intents[payload.decision_id()],
                        sequence: event.sequence(),
                        run_id,
                        decision_id: payload.decision_id().to_owned(),
                        observed_at_unix_ms: payload.observed_at_unix_ms(),
                        outcome,
                    });
            }
            _ => {}
        }
    }
    for executions in pairs.values_mut() {
        executions.sort_by_key(|execution| (execution.intent_sequence, execution.sequence));
    }
    pairs
}

fn identity_prefix(failure: &PolicyFailureRecord) -> Option<String> {
    let identity = failure.failure_identity.as_deref()?;
    FailureIdentity::parse(identity).map(|identity| identity.prefix())
}

/// The rows of `suspended`, `lifted` and `repeating` a full read gives, each with the members that
/// depend on which executions were read ([`READ_MEMBERS`]).
fn rows_of_a_full_read(events: &[PersistedEvent]) -> [Vec<Value>; 3] {
    let (mut suspended, mut lifted, mut repeating) = (Vec::new(), Vec::new(), Vec::new());
    for ((task_id, instance_id), executions) in counted_by_a_full_read(events) {
        let (latest, before) = executions.split_last().expect("a pair's executions");
        let PolicyExecutionOutcome::Failed { failure } = &latest.outcome else {
            continue;
        };
        let previous = before.last().and_then(|previous| match &previous.outcome {
            PolicyExecutionOutcome::Failed { failure } => Some((previous, failure)),
            PolicyExecutionOutcome::Succeeded { .. } | PolicyExecutionOutcome::Stopped { .. } => {
                None
            }
        });
        let paused = json!({
            "execution_sequence": latest.sequence,
            "observed_at_unix_ms": latest.observed_at_unix_ms,
            "decision_id": latest.decision_id,
            "run_id": latest.run_id,
        });
        if failure.disposition == PolicyFailureDisposition::PausedTask {
            if crate::policy_control::interruption_lifted_by_restart(
                &scheduled_failure_code_str(&failure.outcome),
                failure.consecutive_same_error,
            ) {
                lifted.push(json!({
                    "task_id": task_id,
                    "instance_id": instance_id,
                    "lifted_by": "restart",
                    "paused": paused,
                }));
                continue;
            }
            let repeated = previous.filter(|_| failure.consecutive_same_error > 1).map(
                |(previous, failure)| {
                    json!({
                        "execution_sequence": previous.sequence,
                        "disposition": failure.disposition,
                        "run_id": previous.run_id,
                    })
                },
            );
            suspended.push(json!({
                "task_id": task_id,
                "instance_id": instance_id,
                "failure": failure.outcome,
                "failure_identity": failure.failure_identity,
                "consecutive_same_error": failure.consecutive_same_error,
                "paused": paused,
                "previous": repeated,
            }));
            continue;
        }
        let Some((previous, _)) =
            previous.filter(|(_, previous)| identity_prefix(previous) == identity_prefix(failure))
        else {
            continue;
        };
        repeating.push(json!({
            "task_id": task_id,
            "instance_id": instance_id,
            "failure": failure.outcome,
            "failure_identity": failure.failure_identity,
            "latest": { "execution_sequence": latest.sequence, "run_id": latest.run_id },
            "previous": { "execution_sequence": previous.sequence, "run_id": previous.run_id },
        }));
    }
    [suspended, lifted, repeating]
}

/// The tables of (g) with the members of their rows that depend on which executions were read.
const READ_MEMBERS: [(&str, &[&str]); 3] = [
    (
        "suspended",
        &[
            "task_id",
            "instance_id",
            "failure",
            "failure_identity",
            "consecutive_same_error",
            "paused",
            "previous",
        ],
    ),
    ("lifted", &["task_id", "instance_id", "lifted_by", "paused"]),
    (
        "repeating",
        &[
            "task_id",
            "instance_id",
            "failure",
            "failure_identity",
            "latest",
            "previous",
        ],
    ),
];

#[test]
fn diag_s2_g_the_report_lists_the_rows_a_read_of_every_execution_gives() {
    let root = mixed_root();
    let report = report_within(&root, whole());
    assert_eq!(report["unread"], json!([]), "{:#}", report["warnings"]);
    assert!(
        warnings(&report).contains(&"daemon_start_unknown".to_owned())
            && report["daemon_started_at_unix_ms"].is_null()
            && report["signals_since"]["daemon_start_sequence"].is_null(),
        "no start is recorded, and the report says so: {:#}",
        report["signals_since"]
    );
    let expected = rows_of_a_full_read(&ledger_events(&root));
    for ((table, members), expected) in READ_MEMBERS.into_iter().zip(expected) {
        let rows = report[table]
            .as_array()
            .unwrap_or_else(|| panic!("{table} is a list"))
            .iter()
            .map(|row| {
                Value::Object(
                    members
                        .iter()
                        .map(|member| ((*member).to_owned(), row[*member].clone()))
                        .collect(),
                )
            })
            .collect::<Vec<_>>();
        assert!(!expected.is_empty(), "setup: {table} has rows");
        for (row, expected) in rows.iter().zip(&expected) {
            assert_eq!(row, expected, "{table}: {row:#}\nagainst {expected:#}");
        }
        assert_eq!(rows.len(), expected.len(), "{table}");
    }
}
