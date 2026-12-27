// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 BOOK-B4b-4b (`contracts/resource-readings.md`, "Bookings", *A row that stands for the
// runs before it*; `contracts/scheduling/README.md`, "Pool lines", *A run its row covers*), on the benches
// of `gate_522_book_chain` and `gate_522_book_b4b4a`: with `scheduling.resource_book.spending` on beside
// `scheduling.resource_book.enabled`, the host marks a row that may stand for the runs before it, and the
// scheduler goes on by it without a reading after each run it told its turns.
//
// - The one function that judges a row (`crate::book_covering`): each thing it takes, alone (p1), and a
//   row read back (p2). What it is told of a row of no run that ended or waits (p3), of a catalog put in
//   force while the row stood (p4), of a row no reading was compared with (p5) and of a match in too wide
//   a range (p6).
// - End to end, with what the instance truly holds kept beside it: switched off, or on alone, the inputs
//   are those of before (e1); a proved pool is spent down to its reserve on one reading, never below it,
//   by a package that books, through a chain and by one that reads the balance back (e2), and so is one
//   that comes back meanwhile (e7); a drift takes the trust away and a match gives it back (e3); either
//   switch turned off reads the key once (e4); a start proves again (e5); a price that rose is found at
//   the last run its package allows, and takes the trust away (e8). (An admission after the trust was
//   taken back, e6: `gate_522_book_b4b4b_refusal`.)
// - End to end, what marks no row though everything else holds: a head no reading matched, and a select
//   step (n1); a package that booked on a row another read back (n2); a last run that changed nothing
//   (n3); another catalog (n4); a capacity that moved (n5); a reading that never expires (n6); a run that
//   goes on without its lease (n7); a row whose first runs were not seen (n8); one that follows a row no
//   reading was compared with (n10). And a row of no run whose step lost its lease, or failed, is waited
//   for (n9).
//
// The keys, the runs and the events are made up. Nothing sleeps and nothing here reads a clock but the
// manual one, which the fake device's frames carry too.

use super::*;
use crate::book_covering::{CoveringLook, covering_run};
use crate::book_proof::KeptRow;
use crate::resource_booking::{awaits_reading, stop_book};
use actingcommand_contract::ConfigSettingChange;
use actingcommand_policy::FACT_REFRESH_TASK_ID;
use actingcommand_runtime_config::scheduling::{RESOURCE_BOOK_ENABLED, RESOURCE_BOOK_SPENDING};

/// Both switches on.
const BOTH: [&str; 2] = [RESOURCE_BOOK_ENABLED, RESOURCE_BOOK_SPENDING];

// ---- One row, and each thing it takes to stand for the runs before it. ----

/// What [`covering_run`] looks at, of one key.
struct Looked {
    spending: bool,
    leases_held: bool,
    given: GivenBookState,
    row: ResourceBookRow,
    record: BookBase,
    seen: Option<RowContents>,
    proved: BTreeSet<String>,
    catalog: Option<&'static str>,
    capacity_since_unix_ms: Option<u64>,
}

impl Looked {
    // `row` in force on `record`, `seen` kept of it and the contents `proved` matched; everything beside
    // them holds.
    fn of(row: ResourceBookRow, record: BookBase, seen: RowContents, proved: &[&str]) -> Self {
        Self {
            spending: true,
            leases_held: true,
            given: row_state(&row, &record).expect("a row in force"),
            row,
            record,
            seen: Some(seen),
            proved: proved.iter().map(|content| (*content).to_owned()).collect(),
            catalog: Some("one"),
            capacity_since_unix_ms: Some(0),
        }
    }

    // A row that stands: 40 left of the 100 of `event-a` after two runs of `step`, handed on by `head`,
    // both matched since the start.
    fn standing() -> Self {
        Self::of(
            in_force(
                "event-a",
                100,
                START_MS + 10,
                0,
                60,
                2,
                ("run-1", "run-2"),
                NOW_MS - 100,
            ),
            base("event-a", 100, START_MS + 10),
            RowContents {
                first_run: text("run-1"),
                last_run: text("run-2"),
                last_changed: true,
                contents: BTreeMap::from([(text("step"), Some(30))]),
                heads: BTreeSet::from([text("head")]),
                catalog_hash: text("one"),
                max_runs: Some(3),
                ..RowContents::default()
            },
            &["head", "step"],
        )
    }

    // A row that stands: `run-1`, of `reader`, took what it does not say and read the 500 left; nothing of
    // the key is proved.
    fn read_back() -> Self {
        Self::of(
            in_force(
                "event-own",
                500,
                READ_AT,
                0,
                0,
                1,
                ("run-1", "run-1"),
                NOW_MS,
            ),
            base("event-own", 500, READ_AT),
            RowContents {
                first_run: text("run-1"),
                last_run: text("run-1"),
                contents: BTreeMap::from([(text("reader"), None)]),
                read_back: text("reader"),
                catalog_hash: text("one"),
                ..RowContents::default()
            },
            &[],
        )
    }

    // The same row once `run-2`, of `step`, booked on it, `changed` or not.
    fn read_back_and_booked(changed: bool, proved: &[&str]) -> Self {
        let losses = if changed { 30 } else { 0 };
        let runs = ("run-1", "run-2");
        let mut look = Self::read_back();
        look.row = in_force("event-own", 500, READ_AT, 0, losses, 2, runs, NOW_MS);
        look.given = row_state(&look.row, &look.record).expect("a row in force");
        look.proved = proved.iter().map(|content| (*content).to_owned()).collect();
        let seen = look.seen();
        seen.last_run = text("run-2");
        seen.last_changed = changed;
        seen.contents.insert(text("step"), Some(30));
        seen.max_runs = Some(3);
        look
    }

    fn seen(&mut self) -> &mut RowContents {
        self.seen.as_mut().expect("a row is kept")
    }

    // The run the row is marked by, if it is.
    fn covering(&self) -> Option<&str> {
        covering_run(&CoveringLook {
            spending: self.spending,
            leases_held: self.leases_held,
            given: self.given,
            row: &self.row,
            record: &self.record,
            kept: self.seen.as_ref().map(|row| KeptRow {
                row,
                proved: &self.proved,
            }),
            catalog_hash: self.catalog,
            capacity_since_unix_ms: self.capacity_since_unix_ms,
        })
    }
}

// The row that stands is marked by its last run. With any one of the things it takes missing, wrong or
// not known, and all the others as they were, it is not. A capacity that has been what it is since the
// very instant the row was last set is no later one, and a row on which no package declared how many runs
// it takes has no last one.
#[test]
fn book_b4b4b_p1_any_one_condition_missing_leaves_a_row_unmarked() {
    let but = |change: fn(&mut Looked)| {
        let mut look = Looked::standing();
        change(&mut look);
        look.covering().map(str::to_owned)
    };
    assert_eq!(but(|_| ()), text("run-2"));
    let since_it_was_set = but(|look| look.capacity_since_unix_ms = Some(look.row.as_of_unix_ms));
    assert_eq!(since_it_was_set, text("run-2"));
    assert_eq!(but(|look| look.seen().max_runs = None), text("run-2"));
    for (case, found) in [
        ("the switch off", but(|look| look.spending = false)),
        ("a lease gone", but(|look| look.leases_held = false)),
        (
            "given as stopped",
            but(|look| {
                look.given = GivenBookState::Stopped {
                    as_of_unix_ms: look.row.as_of_unix_ms,
                };
            }),
        ),
        (
            "ended",
            but(|look| look.row.state = ResourceBookState::Ended),
        ),
        ("no run booked on it", but(|look| look.row.runs = 0)),
        (
            "as many runs as a package on it allows",
            but(|look| look.seen().max_runs = Some(2)),
        ),
        (
            "more than one allows",
            but(|look| look.seen().max_runs = Some(1)),
        ),
        (
            "no first run named",
            but(|look| {
                look.row.first_run = None;
                look.seen().first_run = None;
            }),
        ),
        (
            "no last run named",
            but(|look| {
                look.row.last_run = None;
                look.seen().last_run = None;
            }),
        ),
        ("nothing kept of it", but(|look| look.seen = None)),
        (
            "another first run kept",
            but(|look| look.seen().first_run = text("run-0")),
        ),
        (
            "another last run kept",
            but(|look| look.seen().last_run = text("run-1")),
        ),
        (
            "nobody known on it",
            but(|look| look.seen().contents.clear()),
        ),
        (
            "a package not proved",
            but(|look| {
                look.proved.remove("step");
            }),
        ),
        (
            "one of two packages not proved",
            but(|look| {
                look.seen().contents.insert(text("other"), Some(30));
            }),
        ),
        (
            "a package not known",
            but(|look| {
                look.seen().contents.insert(None, Some(30));
            }),
        ),
        (
            "a head not proved",
            but(|look| {
                look.proved.remove("head");
            }),
        ),
        (
            "a head not known",
            but(|look| {
                look.seen().heads.insert(None);
            }),
        ),
        (
            "a last run that changed nothing",
            but(|look| look.seen().last_changed = false),
        ),
        ("a select step", but(|look| look.seen().chooses = true)),
        ("no catalog in force", but(|look| look.catalog = None)),
        (
            "another catalog in force",
            but(|look| look.catalog = Some("two")),
        ),
        (
            "several catalogs, or one not known",
            but(|look| look.seen().catalog_hash = None),
        ),
        (
            "no catalog on either side",
            but(|look| {
                look.catalog = None;
                look.seen().catalog_hash = None;
            }),
        ),
        (
            "a capacity since",
            but(|look| look.capacity_since_unix_ms = Some(look.row.as_of_unix_ms + 1)),
        ),
        (
            "a capacity not known",
            but(|look| look.capacity_since_unix_ms = None),
        ),
        (
            "a reading that never expires",
            but(|look| look.record.expires_at_unix_ms = None),
        ),
    ] {
        assert_eq!(found, None, "{case}");
    }
}

// The package that opened the row by reading the balance back needs no proof there, and its run needs to
// have changed nothing. It alone: a package that booked on the row after it does, and so does the opener
// once it booked a change on it, and a head that left the row to its steps. The same row of a run that
// booked the key and confirmed nothing, and one whose opener is not known, stand for nothing.
#[test]
fn book_b4b4b_p2_only_the_one_that_read_the_key_back_needs_no_proof() {
    let but = |change: fn(&mut Looked)| {
        let mut look = Looked::read_back();
        change(&mut look);
        look
    };
    for (case, look, expected) in [
        ("as it was opened", but(|_| ()), Some("run-1")),
        (
            "booked on by a proved package",
            Looked::read_back_and_booked(true, &["step"]),
            Some("run-2"),
        ),
        (
            "booked on by one not proved",
            Looked::read_back_and_booked(true, &[]),
            None,
        ),
        (
            "then by a run that changed nothing",
            Looked::read_back_and_booked(false, &["step"]),
            None,
        ),
        (
            "the opener booked a change",
            but(|look| {
                look.seen().contents.insert(text("reader"), Some(30));
            }),
            None,
        ),
        (
            "left by a head not proved",
            but(|look| {
                look.seen().heads.insert(text("head"));
            }),
            None,
        ),
        (
            "not read back",
            but(|look| look.seen().read_back = None),
            None,
        ),
        (
            "by nobody known",
            but(|look| {
                look.seen().read_back = None;
                look.seen().contents = BTreeMap::from([(None, None)]);
            }),
            None,
        ),
    ] {
        assert_eq!(look.covering(), expected, "{case}");
    }
}

// The row a chain's head opened on `event-a`, which read `read`: no run is on it yet.
fn headed(read: i64) -> ResourceBookRow {
    in_force(
        "event-a",
        read,
        START_MS + 10,
        0,
        0,
        0,
        ("", ""),
        NOW_MS - 100,
    )
}

// A row of no run yet that ends says that its key is not known, whichever way it ended: the reading it
// rests on is from before the step. A run that ends it is counted on it, nothing booked: one that failed,
// ended as its package does not list, made turns nobody can count, took more than there was, or left no
// terminal. A start, a takeover and an outside input name no run, and the row counts as it is; it goes
// where a later run's write takes its record. The row that keeps other runs from a run's own reading says
// nothing, as before. In force it says nothing either, and waits once something may have been left out of
// it since its reading.
#[test]
fn book_b4b4b_p3_a_row_of_no_run_that_ended_is_not_taken_for_its_reading() {
    let spending =
        |outcome_key: Option<&str>| run("run-2", outcome_key, vec![spent(8)], &[NOW_MS - 1]);
    let unknown = Some(GivenBookState::Stopped {
        as_of_unix_ms: NOW_MS - 100,
    });
    let ended =
        |row: &ResourceBookRow, reason, by| stopped(row, ResourceBookState::Ended, reason, by);
    let counted = |read: i64, reason| {
        let on = in_force(
            "event-a",
            read,
            START_MS + 10,
            0,
            0,
            1,
            ("run-2", "run-2"),
            NOW_MS - 100,
        );
        ended(&on, reason, Some("run-2"))
    };
    let uncounted_turns = RunBooking {
        turns: CountedTurns::Unknown,
        ..spending(Some("done"))
    };
    for (case, read, ending, reason) in [
        (
            "it failed",
            100,
            spending(None),
            ResourceBookEndReason::RunUnbooked,
        ),
        (
            "an end its package does not list",
            100,
            spending(Some("other")),
            ResourceBookEndReason::RunUnbooked,
        ),
        (
            "turns nobody can count",
            100,
            uncounted_turns,
            ResourceBookEndReason::TurnsUncounted,
        ),
        (
            "more than there was",
            20,
            spending(Some("done")),
            ResourceBookEndReason::Underflow,
        ),
    ] {
        let record = base("event-a", read, START_MS + 10);
        let mut book = book_of(&[(KEY_A, headed(read))]);
        end(&mut book, &ending, &record);
        let expected = counted(read, reason);
        assert_eq!(book.row(KEY_A), Some(&expected), "{case}");
        assert_eq!(row_state(&expected, &record), unknown, "{case}");
    }

    let record = base("event-a", 100, START_MS + 10);
    let unbooked = ResourceBookEndReason::RunUnbooked;
    for (case, reason, by, expected) in [
        (
            "a run without a terminal",
            unbooked,
            Some("run-2"),
            counted(100, unbooked),
        ),
        (
            "a start",
            ResourceBookEndReason::Restart,
            None,
            ended(&headed(100), ResourceBookEndReason::Restart, None),
        ),
        (
            "a takeover",
            ResourceBookEndReason::Takeover,
            Some("request-1"),
            ended(
                &headed(100),
                ResourceBookEndReason::Takeover,
                Some("request-1"),
            ),
        ),
        (
            "an outside input",
            ResourceBookEndReason::OutsideInput,
            Some("request-1"),
            ended(
                &headed(100),
                ResourceBookEndReason::OutsideInput,
                Some("request-1"),
            ),
        ),
    ] {
        let mut book = book_of(&[(KEY_A, headed(100))]);
        assert_eq!(
            stop_book(&mut book, reason, by),
            (true, Vec::new()),
            "{case}"
        );
        assert_eq!(book.row(KEY_A), Some(&expected), "{case}");
        assert_eq!(row_state(&expected, &record), unknown, "{case}");
    }

    let restarted = ended(&headed(100), ResourceBookEndReason::Restart, None);
    let mut book = book_of(&[(KEY_A, restarted.clone())]);
    let mut writes = run("run-3", Some("done"), Vec::new(), &[]);
    writes.trails = BTreeMap::from([(
        KEY_A.to_owned(),
        KeyTrail {
            root: TrailRoot::PreRun("event-a".to_owned()),
            changes: Vec::new(),
            last_event: "event-w".to_owned(),
        },
    )]);
    end(&mut book, &writes, &base("event-w", 90, START_MS + 10));
    let followed = ResourceBookRow {
        base_event: "event-w".to_owned(),
        ..restarted
    };
    assert_eq!(book.row(KEY_A), Some(&followed), "a write over its record");

    let keeps_others_off = ended(&headed(100), unbooked, Some("run-2"));
    assert_eq!(row_state(&keeps_others_off, &record), None);
    assert_eq!(row_state(&headed(100), &record), None);
    for (case, row, since_unix_ms, waits) in [
        ("since its reading", headed(100), START_MS + 10, true),
        ("before its reading", headed(100), START_MS + 9, false),
        (
            "one that keeps others off",
            keeps_others_off,
            START_MS + 10,
            false,
        ),
    ] {
        let found = awaits_reading(&row, &record, since_unix_ms, NOW_MS);
        assert_eq!(found, waits, "{case}");
    }
}

// Another catalog put in force while the row stood: no catalog is that of its runs from then on, not the
// one before when it comes back, and not for a run that books on it after. The row opened on the next
// reading has its own.
#[test]
fn book_b4b4b_p4_a_catalog_that_came_back_is_not_the_row_s_again() {
    let judged_by_one = |run_id: &str| RunBooking {
        catalog_hash: text("one"),
        ..run(run_id, Some("done"), vec![spent(8)], &[NOW_MS - 1])
    };
    let first = base("event-a", 1_000, START_MS + 10);
    let mut kept = Kept::default();
    kept.end(Some("content-1"), &judged_by_one("run-1"), &first);
    assert_eq!(kept.row().catalog_hash, text("one"));
    kept.proofs.catalog_changed();
    assert_eq!(kept.row().catalog_hash, None);
    kept.end(Some("content-1"), &judged_by_one("run-2"), &first);
    assert_eq!(kept.row().last_run, text("run-2"));
    assert_eq!(kept.row().catalog_hash, None, "it came back");

    let second = kept.reads("event-a", "event-r", 940);
    kept.end(Some("content-1"), &judged_by_one("run-3"), &second);
    assert_eq!(kept.row().first_run, text("run-3"));
    assert_eq!(kept.row().catalog_hash, text("one"), "a row of its own");
}

/// What ends a row, or not, before the reading that follows it: with the key's record then.
type Ends = fn(&mut Kept, &BookBase);

// A reading is compared only with a row in force on the record it replaces. Where the row stopped first (its
// run failed, one more than its packages allow, an outside input), or nothing says how the reading is
// compared, what was proved of the packages on it, its head's too, goes once another row takes its place, and
// not what was proved of others; every one of the key goes where one on the row is not known. The next
// reading that matches proves the package again. A row a reading was compared with leaves the proofs as they
// are.
#[test]
fn book_b4b4b_p5_a_row_no_reading_was_compared_with_takes_its_proofs_along() {
    let first = base("event-a", 1_000, START_MS + 10);
    let mut stands = Kept::default();
    stands.spends("other", "run-0", &first);
    let second = stands.reads("event-a", "event-b", 970);
    stands.heads(Some("head"), "run-h1", &second);
    stands.spends("step", "run-1", &second);
    let third = stands.reads("event-b", "event-c", 940);
    stands.heads(Some("head"), "run-h2", &third);
    stands.spends("step", "run-2", &third);
    let every = ["head", "other", "step"];
    assert_eq!(stands.proved(), every);

    let mut compared = stands.clone();
    let on = compared.reads("event-c", "event-d", 910);
    compared.spends("step", "run-4", &on);
    assert_eq!(compared.proved(), every, "compared");

    let ways: [(&str, Ends, Option<BookRule>, bool); 5] = [
        (
            "its run failed",
            |kept, on| {
                let failed = run("run-3", None, vec![spent(8)], &[NOW_MS - 1]);
                kept.end(Some("step"), &failed, on);
            },
            Some(BookRule::Exact),
            true,
        ),
        (
            "one more than its packages allow",
            |kept, on| {
                let past = run("run-3", Some("done"), vec![spent(1)], &[NOW_MS - 1]);
                kept.end(Some("step"), &past, on);
            },
            Some(BookRule::Exact),
            true,
        ),
        (
            "an outside input",
            |kept, _| {
                let input = ResourceBookEndReason::OutsideInput;
                stop_book(&mut kept.book, input, Some("request-1"));
            },
            Some(BookRule::Exact),
            true,
        ),
        ("a reading of no known rule", |_, _| (), None, true),
        (
            "and one nobody knows on it",
            |kept, on| {
                let unknown = run("run-3", Some("done"), vec![spent(8)], &[NOW_MS - 1]);
                kept.end(None, &unknown, on);
            },
            None,
            false,
        ),
    ];
    for (case, ends, rule, others_stay) in ways {
        let mut kept = stands.clone();
        ends(&mut kept, &third);
        let on = base("event-d", 900, READ_AT);
        let reading = reader("run-r", "event-c", "event-d", 900, rule);
        kept.end(Some("reader"), &reading, &on);
        kept.spends("step", "run-4", &on);
        let left = if others_stay {
            vec!["other"]
        } else {
            Vec::new()
        };
        assert_eq!(kept.proved(), left, "{case}");
        kept.reads("event-d", "event-e", 870);
        let again = [left, vec!["step"]].concat();
        assert_eq!(kept.proved(), again, "{case}: matched since");
    }
}

// What was proved of a package, whose next row a reading matches in a range so wide: narrower than the 30 it
// booked there, it stays; as wide as that, a price that is wrong by now would not have shown, and it goes. A
// run that booked nothing says nothing of what the package books.
#[test]
fn book_b4b4b_p6_a_match_that_would_not_show_a_wrong_price_takes_the_proof_back() {
    for (least, width, stays) in [
        (Some(30), 29, true),
        (Some(30), 30, false),
        (None, 30, true),
    ] {
        let mut proofs = BookProofs::default();
        for (run_id, least, width) in [("run-1", Some(30), 0), ("run-2", least, width)] {
            let booked = BookedRun {
                first_run: text(run_id),
                run: run_id.to_owned(),
                opened: true,
                after_head: false,
                read_back: false,
                least,
                max_runs: Some(8),
            };
            let booked = RunProof {
                booked: vec![(KEY_A.to_owned(), booked)],
                ..RunProof::default()
            };
            proofs.note(KEPT_ON, Some("package"), &booked, false);
            let row = ComparedRow {
                first_run: text(run_id),
                found: Compared::Matched { width, own: None },
            };
            let matched = RunProof {
                compared: vec![(KEY_A.to_owned(), row)],
                ..RunProof::default()
            };
            proofs.note(KEPT_ON, Some("reader"), &matched, false);
        }
        let found = proofs.proves(KEPT_ON, KEY_A, "package");
        assert_eq!(found, stays, "{least:?} in {width}");
    }
}

// ---- End to end: the catalogs, the packages and the switches. ----

/// What the reserve of [`reserved`] leaves of the pool.
const RESERVE: i64 = 50;

// `sources` with room for 1,000 in the pool and no goal.
fn wide(mut sources: CatalogSources) -> CatalogSources {
    let mut pools: Value = serde_json::from_slice(&sources.pools.bytes).expect("fixture pools");
    pools["pools"][0]["capacity"] = json!(1_000);
    sources.pools.bytes = serde_json::to_vec_pretty(&pools).expect("pool bytes");
    let mut activity: Value =
        serde_json::from_slice(&sources.activity.bytes).expect("fixture activity");
    let profiles = activity["profiles"].as_array_mut().expect("the profiles");
    for profile in profiles {
        profile["goals"] = json!([]);
    }
    sources.activity.bytes = serde_json::to_vec_pretty(&activity).expect("activity bytes");
    sources
}

// The same, whose head leaves [`RESERVE`] of the pool: each dispatch of it is told how many turns the
// pool pays for above that.
fn reserved(sources: CatalogSources) -> CatalogSources {
    let mut sources = wide(sources);
    let mut tasks: Value = serde_json::from_slice(&sources.tasks.bytes).expect("fixture tasks");
    tasks["tasks"][0]["reserves"] = json!([{"pool_id": POOL, "at_least": RESERVE}]);
    sources.tasks.bytes = serde_json::to_vec_pretty(&tasks).expect("task bytes");
    sources
}

// A package as most are: one turn a run, whose one tap may be made again, 30 booked a run, up to eight runs
// on a row.
fn takes_one_turn(package_id: &str) -> Vec<u8> {
    takes_up_to(package_id, 8)
}

// The same, up to `max_runs` runs on a row.
fn takes_up_to(package_id: &str, max_runs: u32) -> Vec<u8> {
    let mut booked = booking(&json!("run"), &["done"]);
    booked["max_runs"] = json!(max_runs);
    let mut parts = policy_package_parts(package_id, false, Some(booked));
    let tap = &mut parts.task["operations"][0];
    tap["retryable"] = json!(true);
    tap["max_attempts"] = json!(2);
    tap["retry_interval_ms"] = json!(1);
    written_policy_package(parts)
}

// One tap that changes the key by an amount the package does not know; the balance is read on the page
// after it.
fn reads_back() -> Vec<u8> {
    let mut parts = policy_package_parts("neutral.book.back", true, None);
    parts.task["resource_readings"][0]["page_id"] = json!("done");
    parts.task["resource_adjustments"] =
        json!([{"id": "by_leave", "fact_key": KEY_A, "operation_id": "leave"}]);
    written_policy_package(parts)
}

// A bench of `sources` with the instance's switches `keys` on and books in use from the start, and
// `reader` its recognition maintenance package where it has one.
fn bench_with(
    sources: &CatalogSources,
    packages: Vec<(&'static str, Vec<u8>)>,
    keys: &[&'static str],
    reader: Option<Vec<u8>>,
) -> ChainBench {
    let bench = ChainBench::with_keys(sources, packages, keys, reader);
    bench
        .host
        .begin_book_use_for_test(POLICY_NOW_UNIX_MS)
        .expect("books in use");
    bench
}

// The instruction that turns the instance's switch `key`.
fn turn(bench: &ChainBench, key: &str, on: bool) {
    let mut client = TestClient::connect(&bench.host);
    client.set_receipt_read_timeout();
    let instance = crate::failure_identity::identifier_text(&bench.instance);
    let request = client.request(RuntimeOperation::ConfigureSettings {
        expected_version: None,
        changes: vec![ConfigSettingChange {
            key: actingcommand_runtime_config::instance_key(&instance, key),
            value: Some(json!(on)),
        }],
    });
    let receipt = client.send(&request);
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
}

/// What an evaluation is given of the key's row, with the run it is marked by.
type GivenRow = (GivenBook, Option<String>);

// What an evaluation now would be given of the key's row, and what of the instance's book the identity of
// its inputs holds.
fn given(host: &RuntimeHost) -> (Option<GivenRow>, Option<String>) {
    let mut given = host
        .given_book_for_test(POLICY_INSTANCE_ALIAS)
        .expect("what is given of the book");
    (given.rows.remove(KEY_A), given.identity)
}

// The run the key's row is marked by now, if it is.
fn marked(bench: &ChainBench) -> Option<String> {
    given(&bench.host).0.and_then(|(_, covering)| covering)
}

// Notes that a reading of a run was compared with the key's row as it stands and matched, as the end of
// that run notes it; the row and the key's record stay as they are.
fn matched(bench: &ChainBench) {
    let compared = ComparedRow {
        first_run: bench.row().first_run,
        found: Compared::Matched {
            width: 0,
            own: None,
        },
    };
    let proof = RunProof {
        compared: vec![(KEY_A.to_owned(), compared)],
        ..RunProof::default()
    };
    bench
        .host
        .note_book_proof_for_test(POLICY_INSTANCE_ALIAS, "reader", &proof)
        .expect("the proofs");
}

// One run of `package`, `HEAD`'s, that books 30 of the 200 read, and a reading noted to have matched since;
// before it the row was not marked. The run.
fn one_booked(
    sources: &CatalogSources,
    package: Vec<u8>,
    keys: &[&'static str],
) -> (ChainBench, String) {
    let bench = bench_with(sources, vec![(HEAD, package)], keys, None);
    bench.read(200);
    let ran = bench.run(HEAD, 0);
    assert_eq!(bench.booked(), (ResourceBookState::InForce, 170, 1));
    assert_eq!(marked(&bench), None, "no reading matched it yet");
    matched(&bench);
    (bench, ran.run)
}

// Everything the evaluation decided: each decision's state and eligibility with its reasons whole, and
// each dispatch with the identity of the inputs it was judged by.
fn decided(evaluation: &PolicyEvaluation) -> (Vec<String>, Vec<(String, String)>) {
    let decisions = evaluation.decisions.iter().map(|decision| {
        let reasons = decision
            .reasons
            .iter()
            .map(|reason| &reason.outcome)
            .collect::<Vec<_>>();
        format!(
            "{} {:?} {:?} {:?} {reasons:?}",
            decision.task_id, decision.instance_id, decision.state, decision.eligibility
        )
    });
    let dispatched = evaluation
        .dispatch_intents
        .iter()
        .map(|intent| (intent.task_id.clone(), intent.fact_snapshot_id.clone()));
    (decisions.collect(), dispatched.collect())
}

// The second switch on alone does nothing: a row in force that says 40 would be left where the record says
// 70 is not read, and the evaluation decides what it decided before, by inputs of the same identity. With
// the first on, what is given of a proved row has the identity it had before there were marks, computed
// here as it was; the second turned on marks it and gives the same amounts under another identity, and the
// pool, unread since the run that was told its turns, is known; turned off, the row, the identity and the
// decisions are the first ones again.
#[test]
fn book_b4b4b_e1_switched_off_or_on_alone_the_inputs_are_those_of_before() {
    let sources = reserved(chain(false, &[]));
    let bench = ChainBench::with_keys(
        &sources,
        vec![(HEAD, takes_one_turn("neutral.book.alone"))],
        &[],
        None,
    );
    bench.live();
    bench.clock.advance(1_000);
    bench.evaluate();
    let before = decided(&bench.evaluate());
    assert_eq!(before.1.len(), 1, "judged by the reading: {before:#?}");
    turn(&bench, RESOURCE_BOOK_SPENDING, true);
    assert_eq!(given(&bench.host), (None, None));
    assert_eq!(decided(&bench.evaluate()), before);
    let reads = bench.host.given_book_reads_for_test().expect("the reads");
    assert_eq!(reads, 0, "no book is read");
    turn(&bench, RESOURCE_BOOK_ENABLED, true);
    let read = decided(&bench.evaluate());
    assert!(read.1.is_empty(), "held by the row: {read:#?}");
    bench.close();

    let package = takes_one_turn("neutral.book.beside");
    let (bench, ran) = one_booked(&sources, package, &[RESOURCE_BOOK_ENABLED]);
    bench.clock.advance(10 * MINUTE_MS);
    let (row, identity) = given(&bench.host);
    let (book, covering) = row.expect("the key's row");
    assert_eq!(covering, None);
    let GivenBookState::InForce {
        value,
        spendable,
        as_of_unix_ms,
    } = book.state
    else {
        panic!("a row in force: {book:?}");
    };
    let of_before = [(
        KEY_A,
        book.record_observed_at_unix_ms,
        Some((value, spendable)),
        as_of_unix_ms,
    )];
    let bytes = serde_json::to_vec(&of_before).expect("the rows' bytes");
    assert_eq!(identity, Some(format!("{:x}", Sha256::digest(bytes))));
    bench.evaluate();
    let before = decided(&bench.evaluate());
    assert!(before.1.is_empty(), "waits for a reading: {before:#?}");

    turn(&bench, RESOURCE_BOOK_SPENDING, true);
    let (row, marked_identity) = given(&bench.host);
    assert_eq!(row, Some((book, Some(ran))), "the same amounts, marked");
    assert_ne!(marked_identity, identity);
    let trusted = decided(&bench.evaluate());
    assert_eq!(trusted.1.len(), 1, "judged by the row: {trusted:#?}");

    turn(&bench, RESOURCE_BOOK_SPENDING, false);
    assert_eq!(given(&bench.host), (Some((book, None)), identity));
    assert_eq!(decided(&bench.evaluate()), before);
    bench.close();
}

// ---- End to end: an instance beside what it truly holds. ----

/// How the instance's packages say what they take: `HEAD`'s books it, a step after it does, or `HEAD`'s
/// reads the balance after. And the first in two more ways: up to five runs on a row, and of a pool that
/// comes back.
#[derive(Debug, Clone, Copy)]
enum Takes {
    Booked,
    InAChain,
    ReadBack,
    UpToFive,
    Returning,
}

/// How long one of a pool that comes back takes.
const RETURNS_MS: u64 = 360_000;

/// An instance, and what it truly holds of the key, which only a reading shows.
struct Account {
    bench: ChainBench,
    takes: &'static str,
    /// What it holds but for what came back.
    holds: Cell<i64>,
    /// What each run that takes the key truly takes, of which its package books 30.
    price: Cell<i64>,
    returns: bool,
}

impl Account {
    // One that holds `holds`, its switches `keys` on, with a recognition maintenance package that reads the
    // key; the head leaves [`RESERVE`].
    fn new(takes: Takes, keys: &[&'static str], holds: i64) -> Self {
        let (task_id, steps, packages) = match takes {
            Takes::Booked | Takes::Returning => (
                HEAD,
                Vec::new(),
                vec![(HEAD, takes_one_turn("neutral.book.takes"))],
            ),
            Takes::UpToFive => (
                HEAD,
                Vec::new(),
                vec![(HEAD, takes_up_to("neutral.book.five", 5))],
            ),
            Takes::InAChain => (
                STEP,
                vec![step(STEP, HEAD, false, TAKES)],
                vec![
                    (HEAD, navigates("neutral.chain.head")),
                    (STEP, takes_one_turn("neutral.chain.step")),
                ],
            ),
            Takes::ReadBack => (HEAD, Vec::new(), vec![(HEAD, reads_back())]),
        };
        let reader = policy_package("neutral.book.reader", true, false);
        let returns = matches!(takes, Takes::Returning);
        let mut sources = reserved(chain(false, &steps));
        if returns {
            let mut pools: Value =
                serde_json::from_slice(&sources.pools.bytes).expect("fixture pools");
            pools["pools"][0]["projection"] = json!({"amount": 1, "per_ms": RETURNS_MS});
            sources.pools.bytes = serde_json::to_vec_pretty(&pools).expect("pool bytes");
        }
        Self {
            bench: bench_with(&sources, packages, keys, Some(reader)),
            takes: task_id,
            holds: Cell::new(holds),
            price: Cell::new(30),
            returns,
        }
    }

    // What the instance truly holds now: with one more for every six minutes since the bench began, where
    // the pool comes back.
    fn there(&self) -> i64 {
        let since = self.bench.now() - POLICY_NOW_UNIX_MS;
        let back = if self.returns { since / RETURNS_MS } else { 0 };
        self.holds.get() + i64::try_from(back).expect("an amount")
    }

    // Five minutes on, one evaluation and the run of what it asks for, if anything: its task. The device
    // shows what the instance holds once the run took its part, which is never less than the reserve. The
    // run ends a little after its last frame, as every run does.
    fn looks(&self) -> Option<String> {
        let bench = &self.bench;
        bench.clock.advance(5 * MINUTE_MS);
        let evaluation = bench.evaluate();
        let intents = &evaluation.dispatch_intents;
        assert!(intents.len() <= 1, "one instance: {intents:#?}");
        let task_id = intents.first()?.task_id.clone();
        if task_id == self.takes {
            self.holds.set(self.holds.get() - self.price.get());
        }
        let holds = self.there();
        assert!(holds >= RESERVE, "{holds} left of the reserve");
        let shows = u64::try_from(holds).expect("an amount");
        let (context, request) = bench.grant(&intent_of(&evaluation, &task_id), shows);
        let (clock, token) = (Arc::clone(&bench.clock), context.lease_token());
        bench
            .host
            .run_at_leased_checkpoint_for_test(
                ContainedTaskCheckpointPoint::ExecutionEnded,
                token.instance_id(),
                token.lease_id(),
                move |_| {
                    clock.advance(5);
                },
            )
            .expect("arm the run's end");
        let receipt = bench
            .host
            .run_scheduled_contained_task(&context, &request)
            .expect("the scheduled run");
        assert!(succeeded(&receipt), "{task_id}: {receipt:?}");
        bench
            .host
            .complete_scheduled_policy_run(&context, &receipt)
            .expect("the run settles");
        Some(task_id)
    }

    // The tasks that ran over so many looks, in order.
    fn goes(&self, looks: usize) -> Vec<String> {
        (0..looks).filter_map(|_| self.looks()).collect()
    }

    // The same instance under another start of the Runtime.
    fn restarted(self) -> Self {
        Self {
            bench: self.bench.restarted(),
            ..self
        }
    }

    fn drifts(&self) -> usize {
        warnings_of(&self.bench.host, DRIFT).len()
    }
}

const READS: &str = FACT_REFRESH_TASK_ID;

// 200 there, and 50 to leave. The key is read once to begin with, and once after the first run, which
// proves what the package books; from then on the instance runs down to its reserve, four runs of 30, with
// no reading in between, and there it stops and asks for none. So it does through a chain, whose head was
// told the turns and whose step takes and books them. A package that reads the balance back is trusted
// from its first run on, no reading asked for at all. What the instance truly holds is at the reserve in
// the end and was never below it. With the second switch off each run that was told its turns waits for a
// reading of its own, as before. The reading the trust rests on expires within its hour: then the key is
// read, once.
#[test]
fn book_b4b4b_e2_a_proved_pool_is_spent_to_its_reserve_on_one_reading() {
    let took = |rounds: usize, round: &[&'static str]| {
        std::iter::repeat_n(round, rounds)
            .flatten()
            .copied()
            .collect::<Vec<_>>()
    };
    let chained: [&[&str]; 2] = [&[READS, HEAD, STEP], &[HEAD, STEP]];
    for (takes, trusted, last_read, waiting, left) in [
        (
            Takes::Booked,
            [took(2, &[READS, HEAD]), took(3, &[HEAD])].concat(),
            170,
            took(5, &[READS, HEAD]),
            RESERVE,
        ),
        (
            Takes::InAChain,
            [took(2, chained[0]), took(3, chained[1])].concat(),
            170,
            [took(4, chained[0]), took(1, &[READS, HEAD])].concat(),
            80,
        ),
        (
            Takes::ReadBack,
            [took(1, &[READS]), took(5, &[HEAD])].concat(),
            RESERVE,
            took(5, &[READS, HEAD]),
            RESERVE,
        ),
    ] {
        let account = Account::new(takes, &BOTH, 200);
        assert_eq!(account.goes(14), trusted, "{takes:?}: both switches on");
        assert_eq!(account.holds.get(), RESERVE, "{takes:?}: down to the line");
        assert_eq!(account.bench.record(), Some(last_read), "{takes:?}");
        assert_eq!(account.bench.booked().1, RESERVE, "{takes:?}: as booked");
        assert!(marked(&account.bench).is_some(), "{takes:?}");
        if matches!(takes, Takes::Booked) {
            assert_eq!(account.goes(4), [READS], "once its reading expired");
        }
        assert_eq!(account.drifts(), 0, "{takes:?}");
        account.bench.close();

        let account = Account::new(takes, &[RESOURCE_BOOK_ENABLED], 200);
        assert_eq!(account.goes(14), waiting, "{takes:?}: the first switch on");
        assert_eq!(account.holds.get(), left, "{takes:?}");
        assert_eq!(account.drifts(), 0, "{takes:?}");
        account.bench.close();
    }
}

// Trusted, down to 200 of 320; then 10 are taken outside the Runtime, which nobody is told. The next
// reading, once the one before it expired, finds 10 less than was booked: one drift, and the package is
// proved no more. No row opens on that reading, so the run after it books nothing and waits for a reading
// of its own; the next one's booking is matched, and from there the instance is trusted again.
#[test]
fn book_b4b4b_e3_a_drift_takes_the_trust_back_and_a_match_restores_it() {
    let account = Account::new(Takes::Booked, &BOTH, 320);
    let trusted = [READS, HEAD, READS, HEAD, HEAD, HEAD];
    assert_eq!(account.goes(9), trusted);
    assert_eq!((account.holds.get(), account.drifts()), (200, 0));
    assert_eq!(account.bench.proved(), 1);
    assert!(marked(&account.bench).is_some());

    account.holds.set(190);
    account.bench.clock.advance(60 * MINUTE_MS);
    assert_eq!(account.goes(1), [READS]);
    let drifts = warnings_of(&account.bench.host, DRIFT);
    let [drift] = drifts.as_slice() else {
        panic!("one drift: {drifts:?}");
    };
    assert_eq!(drift.value("drift_by"), Some(&json!(-10)));
    assert_eq!(account.bench.proved(), 0);
    assert_eq!(marked(&account.bench), None);

    let again = [HEAD, READS, HEAD, READS, HEAD, HEAD];
    assert_eq!(account.goes(9), again);
    assert_eq!((account.holds.get(), account.drifts()), (70, 1));
    assert_eq!(account.bench.proved(), 1);
    assert!(marked(&account.bench).is_some());
    account.bench.close();
}

// The way back is an instruction. The second switch turned off where the instance was trusted: the key is
// read once before anything more of it is spent, and from there each run waits for its reading; turned on
// again, what was proved meanwhile is trusted, with no reading. The first switch turned off, the second
// left on: the key booked before is read once too, and then no book is read.
#[test]
fn book_b4b4b_e4_either_switch_turned_off_reads_the_key_once() {
    let trusted = [READS, HEAD, READS, HEAD, HEAD];
    let account = Account::new(Takes::Booked, &BOTH, 320);
    assert_eq!(account.goes(7), trusted);
    assert!(marked(&account.bench).is_some());
    turn(&account.bench, RESOURCE_BOOK_SPENDING, false);
    assert_eq!(marked(&account.bench), None);
    assert_eq!(account.goes(6), [READS, HEAD, READS, HEAD]);
    turn(&account.bench, RESOURCE_BOOK_SPENDING, true);
    assert!(marked(&account.bench).is_some());
    assert_eq!(account.goes(4), [HEAD, HEAD]);
    assert_eq!((account.holds.get(), account.drifts()), (110, 0));
    account.bench.close();

    let account = Account::new(Takes::Booked, &BOTH, 320);
    assert_eq!(account.goes(7), trusted);
    turn(&account.bench, RESOURCE_BOOK_ENABLED, false);
    assert_eq!(marked(&account.bench), None);
    assert_eq!(account.goes(3), [READS, HEAD]);
    assert_eq!(given(&account.bench.host), (None, None));
    assert_eq!((account.holds.get(), account.drifts()), (200, 0));
    account.bench.close();
}

// What was proved is remembered in memory alone: after another start of the Runtime the key is read, the
// same package is not trusted, and only the reading after its next run proves it again.
#[test]
fn book_b4b4b_e5_a_start_proves_again() {
    let account = Account::new(Takes::Booked, &BOTH, 320);
    assert_eq!(account.goes(7), [READS, HEAD, READS, HEAD, HEAD]);
    assert!(marked(&account.bench).is_some());
    let account = account.restarted();
    assert_eq!(account.bench.proved(), 0);
    assert_eq!(marked(&account.bench), None);
    assert_eq!(account.goes(8), [READS, HEAD, READS, HEAD, HEAD]);
    assert!(marked(&account.bench).is_some());
    assert_eq!((account.holds.get(), account.drifts()), (140, 0));
    account.bench.close();
}

// A pool that comes back, one every six minutes: 195 there and 50 to leave. From the reading that proved the
// package on, four runs of 30 go on by the row alone, no reading in between, the last of them paid for by
// what came back since. The row holds that, and never more than there is.
#[test]
fn book_b4b4b_e7_a_proved_pool_that_comes_back_is_spent_to_its_reserve() {
    let account = Account::new(Takes::Returning, &BOTH, 195);
    let trusted = [READS, HEAD, READS, HEAD, HEAD, HEAD, HEAD];
    assert_eq!(account.goes(14), trusted);
    let row = account.bench.row();
    assert_eq!(
        (row.state, row.base_value, row.regenerated, row.value),
        (ResourceBookState::InForce, 168, 3, 51)
    );
    assert_eq!(account.there(), 56);
    assert!(marked(&account.bench).is_some());
    assert_eq!(account.goes(4), [READS], "once its reading expired");
    assert_eq!(account.drifts(), 0);
    account.bench.close();
}

// A package that books 30 up to five runs on a row, proved, and then each run takes 50, which its content
// does not say. The fifth run is the last that goes on by the row: the key is read while the row stands,
// 100 below what it holds, well before the reading expired. One drift, and the package is proved no more. From
// there each run waits for its reading. That is what is kept: the key read at the row's last run, and the
// trust gone with the drift. That the instance stays above its reserve all along ([`Account::looks`]) is of
// the amounts chosen here: with less above it, five runs of 20 too much would go below.
#[test]
fn book_b4b4b_e8_a_price_that_rose_is_found_at_the_row_s_last_run() {
    let account = Account::new(Takes::UpToFive, &BOTH, 480);
    assert_eq!(account.goes(4), [READS, HEAD, READS]);
    assert_eq!(account.bench.proved(), 1);

    account.price.set(50);
    assert_eq!(account.goes(9), [HEAD; 5]);
    assert_eq!(account.bench.booked(), (ResourceBookState::InForce, 300, 5));
    assert_eq!(account.holds.get(), 200);
    assert_eq!(marked(&account.bench), None, "its last run");
    assert_eq!(account.goes(2), [READS]);
    let drifts = warnings_of(&account.bench.host, DRIFT);
    let [drift] = drifts.as_slice() else {
        panic!("one drift: {drifts:?}");
    };
    assert_eq!(drift.value("drift_by"), Some(&json!(-100)));
    assert_eq!(account.bench.proved(), 0);

    let waiting = [HEAD, READS, HEAD, READS, HEAD, READS];
    assert_eq!(account.goes(9), waiting);
    assert_eq!((account.holds.get(), account.drifts()), (RESERVE, 2));
    assert_eq!(account.bench.proved(), 0);
    assert!(account.goes(3).is_empty(), "at its reserve");
    account.bench.close();
}

// ---- End to end: what marks no row though everything else holds. ----

// A chain's row, its step proved. A head of a package no reading matched leaves the row to its steps: it
// is not marked, until a reading matches. The same head with a select step, proved as it is: not marked,
// and no reading that matches changes that.
#[test]
fn book_b4b4b_n1_a_head_not_proved_or_a_select_step_keeps_the_mark_away() {
    let bench = bench_with(
        &wide(chain(false, &[step(STEP, HEAD, false, TAKES)])),
        vec![
            (HEAD, navigates("neutral.chain.head")),
            (STEP, spends("neutral.chain.step")),
        ],
        &BOTH,
        None,
    );
    bench.read(200);
    bench.run(HEAD, 0);
    assert_eq!(bench.booked(), (ResourceBookState::InForce, 200, 0));
    assert_eq!(given(&bench.host).0, None, "a row of no run says nothing");
    let ran = bench.run(STEP, 0).run;
    assert_eq!(bench.booked(), (ResourceBookState::InForce, 170, 1));
    assert_eq!(marked(&bench), None);
    matched(&bench);
    assert_eq!(marked(&bench).as_ref(), Some(&ran));

    let (_, catalog_hash) = kept_of(&bench);
    let heads = |chooses: bool| {
        let handed = HandedOn {
            first_run: Some(ran.clone()),
            opened: false,
        };
        let proof = RunProof {
            handed_on: vec![(KEY_A.to_owned(), handed)],
            chooses,
            catalog_hash: catalog_hash.clone(),
            ..RunProof::default()
        };
        bench
            .host
            .note_book_proof_for_test(POLICY_INSTANCE_ALIAS, "another head", &proof)
            .expect("the proofs");
    };
    heads(false);
    assert_eq!(marked(&bench), None, "not proved");
    matched(&bench);
    assert_eq!(marked(&bench).as_ref(), Some(&ran));
    heads(true);
    assert_eq!(marked(&bench), None, "a select step");
    matched(&bench);
    assert_eq!(marked(&bench), None);
    bench.close();
}

// A run that read the balance back opens a row that is marked at once, nothing proved. The step after it
// books on that row: it needs a proof of its own.
#[test]
fn book_b4b4b_n2_a_package_that_books_on_a_row_read_back_needs_its_own_proof() {
    let bench = bench_with(
        &wide(chain(false, &[step(STEP, HEAD, false, TAKES)])),
        vec![(HEAD, reads_back()), (STEP, spends("neutral.book.after"))],
        &BOTH,
        None,
    );
    bench.read(200);
    let back = bench.run(HEAD, 170).run;
    assert_eq!(bench.booked(), (ResourceBookState::InForce, 170, 1));
    assert_eq!(bench.proved(), 0);
    assert_eq!(marked(&bench), Some(back));
    let ran = bench.run(STEP, 0).run;
    assert_eq!(bench.booked(), (ResourceBookState::InForce, 140, 2));
    assert_eq!(marked(&bench), None);
    matched(&bench);
    assert_eq!(marked(&bench), Some(ran));
    bench.close();
}

// A proved package whose next run ends well and confirms nothing: it was let through by an amount or a
// page that is not what it was taken for. The row, as it was but for one more run, is not marked until a
// run changes the key again.
#[test]
fn book_b4b4b_n3_a_last_run_that_changed_nothing_keeps_the_mark_away() {
    let booked = booking(&json!({"operation_id": "leave"}), &["done", "stopped"]);
    let mut parts = policy_package_parts("neutral.book.counts", false, Some(booked));
    may_stop(&mut parts);
    let sources = wide(chain(false, &[]));
    let (bench, first) = one_booked(&sources, written_policy_package(parts), &BOTH);
    assert_eq!(marked(&bench), Some(first));
    for (then, booked, is_marked) in [(STOP, (170, 2), false), (DONE, (140, 3), true)] {
        bench.clock.advance(5 * MINUTE_MS);
        shows_after(&bench, 1, then);
        let ran = bench.run(HEAD, 0).run;
        let (value, runs) = booked;
        assert_eq!(bench.booked(), (ResourceBookState::InForce, value, runs));
        assert_eq!(marked(&bench), is_marked.then_some(ran), "{booked:?}");
    }
    bench.close();
}

// The same catalog activated again changes nothing. Another one put in force: the row stands as it was and
// is not marked, nor once the first one is back.
#[test]
fn book_b4b4b_n4_another_catalog_in_force_keeps_the_mark_away() {
    let sources = wide(chain(false, &[]));
    let (bench, ran) = one_booked(&sources, spends("neutral.book.catalog"), &BOTH);
    let first = bench
        .host
        .activate_policy_catalog(&sources)
        .expect("the same catalog");
    assert_eq!(marked(&bench), Some(ran));

    let mut second = sources;
    for source in [
        &mut second.tasks,
        &mut second.pools,
        &mut second.activity,
        &mut second.timeline,
    ] {
        let mut document: Value = serde_json::from_slice(&source.bytes).expect("fixture document");
        document["catalog"]["catalog_version"] = json!(2);
        source.bytes = serde_json::to_vec_pretty(&document).expect("fixture bytes");
    }
    bench
        .host
        .activate_policy_catalog(&second)
        .expect("another catalog");
    assert_eq!(marked(&bench), None);
    bench
        .host
        .rollback_policy_catalog(first.catalog_hash())
        .expect("back to the first");
    assert_eq!(marked(&bench), None, "the first is back");
    assert_eq!(bench.booked(), (ResourceBookState::InForce, 170, 1));
    bench.close();
}

// A pool that comes back up to a capacity a fact holds. A capacity read since the row was last set leaves
// it unmarked, and so does the same one read again: how much came back before it is not known. The next run
// books on the row under that capacity, and it is marked.
#[test]
fn book_b4b4b_n5_a_capacity_that_moved_since_keeps_the_mark_away() {
    const CAPACITY: &str = "resource.neutral_capacity";
    let mut sources = wide(chain(false, &[]));
    let mut pools: Value = serde_json::from_slice(&sources.pools.bytes).expect("fixture pools");
    pools["pools"][0]["projection"] = json!({"amount": 1, "per_ms": 360_000});
    pools["pools"][0]["capacity"] = json!({"type": "fact", "fact_key": CAPACITY, "offset": 0});
    sources.pools.bytes = serde_json::to_vec_pretty(&pools).expect("pool bytes");
    let bench = bench_with(
        &sources,
        vec![(HEAD, spends("neutral.book.capacity"))],
        &BOTH,
        None,
    );
    let capacity = |value: i64| {
        bench.clock.advance(1_000);
        bench
            .host
            .publish_fact(policy_reading(CAPACITY, value, bench.now()))
            .expect("a reading of the capacity");
        bench.clock.advance(1_000);
    };
    capacity(1_000);
    bench.read(200);
    let first = bench.run(HEAD, 0).run;
    matched(&bench);
    assert_eq!(marked(&bench), Some(first));

    capacity(1_200);
    assert_eq!(marked(&bench), None);
    capacity(1_200);
    assert_eq!(marked(&bench), None, "the same again");
    bench.clock.advance(5 * MINUTE_MS);
    let second = bench.run(HEAD, 0).run;
    let (state, _, runs) = bench.booked();
    assert_eq!((state, runs), (ResourceBookState::InForce, 2));
    assert_eq!(marked(&bench), Some(second));
    bench.close();
}

// A row on a reading that never expires would stand for ever: it is not marked. The one on the next
// reading, which does, is.
#[test]
fn book_b4b4b_n6_a_reading_that_never_expires_keeps_the_mark_away() {
    let bench = bench_with(
        &wide(chain(false, &[])),
        vec![(HEAD, spends("neutral.book.expiry"))],
        &BOTH,
        None,
    );
    let endless = FactRecord {
        expires_at_unix_ms: None,
        ttl_policy: None,
        ..policy_reading(KEY_A, 200, bench.now())
    };
    bench
        .host
        .publish_fact(endless)
        .expect("a reading without an end");
    bench.run(HEAD, 0);
    matched(&bench);
    assert_eq!(bench.booked(), (ResourceBookState::InForce, 170, 1));
    assert_eq!(bench.proved(), 1);
    assert_eq!(marked(&bench), None);

    bench.clock.advance(5 * MINUTE_MS);
    bench.read(170);
    let ran = bench.run(HEAD, 0).run;
    assert_eq!(bench.booked(), (ResourceBookState::InForce, 140, 1));
    assert_eq!(marked(&bench), Some(ran));
    bench.close();
}

// The run that `task_id`'s next dispatch is, on `bench`, loses its lease as its execution ends: what an
// evaluation would be given of the key's row while the run holds its lease, and once the lease is gone, the
// run still going on.
fn seen_as_its_lease_goes(bench: &ChainBench, task_id: &str) -> Vec<Option<GivenRow>> {
    let (context, request) = bench.admit(task_id, 0);
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let (host, clock, sees) = (
        Arc::clone(&bench.host),
        Arc::clone(&bench.clock),
        Arc::clone(&seen),
    );
    let token = context.lease_token();
    bench
        .host
        .run_at_leased_checkpoint_for_test(
            ContainedTaskCheckpointPoint::ExecutionEnded,
            token.instance_id(),
            token.lease_id(),
            move |_| {
                let held = given(&host).0;
                clock.advance(60 * MINUTE_MS);
                host.expire_due_leases_for_test()
                    .expect("a sweep past the run's bound");
                let gone = given(&host).0;
                *sees.lock().expect("what was seen") = vec![held, gone];
            },
        )
        .expect("arm the lease's end");
    bench
        .host
        .run_scheduled_contained_task(&context, &request)
        .expect_err("the run lost its lease");
    let seen = seen.lock().expect("what was seen");
    seen.clone()
}

// A marked row, and a run that goes on. While it holds its lease the row stays marked by the run before it.
// Its lease gone, the run may have changed the key and no row says so yet: the row is not marked. Its own
// end then ends the row.
#[test]
fn book_b4b4b_n7_a_run_that_goes_on_without_its_lease_keeps_the_mark_away() {
    let sources = wide(chain(false, &[]));
    let (bench, first) = one_booked(&sources, spends("neutral.book.lease"), &BOTH);
    bench.clock.advance(5 * MINUTE_MS);
    let marks = seen_as_its_lease_goes(&bench, HEAD)
        .into_iter()
        .map(|row| row.and_then(|(_, covering)| covering))
        .collect::<Vec<_>>();
    assert_eq!(marks, [Some(first), None]);
    assert_eq!(bench.row().state, ResourceBookState::Ended);
    assert_eq!(marked(&bench), None);
    bench.close();
}

// 70 is booked on the reading by a run the proofs know nothing of; the next run's booking is matched. Who
// changed the key while the row stood is not known, so the row is not marked. One on the next reading is.
#[test]
fn book_b4b4b_n8_a_row_whose_first_runs_were_not_seen_is_not_marked() {
    let bench = bench_with(
        &wide(chain(false, &[])),
        vec![(HEAD, spends("neutral.book.unseen"))],
        &BOTH,
        None,
    );
    bench.live();
    assert_eq!(marked(&bench), None, "nothing is kept of it");
    bench.run(HEAD, 0);
    assert_eq!(bench.booked(), (ResourceBookState::InForce, 40, 2));
    matched(&bench);
    assert_eq!(bench.proved(), 1);
    assert_eq!(marked(&bench), None);

    bench.clock.advance(5 * MINUTE_MS);
    bench.read(100);
    let ran = bench.run(HEAD, 0).run;
    assert_eq!(bench.booked(), (ResourceBookState::InForce, 70, 1));
    assert_eq!(marked(&bench), Some(ran));
    bench.close();
}

// Trusted, and then a reading of the key no run took: nothing is compared with the row it takes the record
// of. The next run's row, on that reading, is not marked though the package was proved: it waits for a
// reading of its own, which proves it again.
#[test]
fn book_b4b4b_n10_a_row_no_reading_was_compared_with_leaves_nothing_proved() {
    let account = Account::new(Takes::Booked, &BOTH, 320);
    assert_eq!(account.goes(5), [READS, HEAD, READS, HEAD]);
    assert!(marked(&account.bench).is_some());
    account.bench.clock.advance(1_000);
    account.bench.read(account.holds.get());
    assert_eq!(marked(&account.bench), None);
    assert_eq!(account.bench.proved(), 1, "no other row in its place yet");

    assert_eq!(account.goes(2), [HEAD]);
    assert_eq!(account.bench.booked(), (ResourceBookState::InForce, 230, 1));
    assert_eq!(account.bench.proved(), 0);
    assert_eq!(marked(&account.bench), None);
    assert_eq!(account.goes(5), [READS, HEAD, HEAD]);
    assert!(marked(&account.bench).is_some());
    assert_eq!((account.holds.get(), account.drifts()), (170, 0));
    account.bench.close();
}

// The head of a chain opened the row, and the step that takes the key loses its lease, or fails with a
// terminal. While the step holds its lease the row says nothing, as before. Once the lease is gone, and
// once the step ended either way, the key is not known: the reading before the step is not taken for what
// there is. The row ended is the step's, nothing booked.
#[test]
fn book_b4b4b_n9_a_row_of_no_run_whose_step_did_not_end_well_waits_for_a_reading() {
    let stops = |row: &Option<GivenRow>| {
        let row = row.as_ref();
        row.is_some_and(|(book, _)| matches!(book.state, GivenBookState::Stopped { .. }))
    };
    let mut parts = policy_package_parts(
        "neutral.chain.fails",
        false,
        Some(booking(&json!("run"), &["done"])),
    );
    as_graph(&mut parts);
    for (case, package, loses_its_lease) in [
        ("its lease gone", spends("neutral.chain.step"), true),
        ("failed", written_policy_package(parts), false),
    ] {
        let bench = bench_with(
            &wide(chain(false, &[step(STEP, HEAD, false, TAKES)])),
            vec![(HEAD, navigates("neutral.chain.head")), (STEP, package)],
            &BOTH,
            None,
        );
        bench.read(200);
        bench.run(HEAD, 0);
        let opened = bench.row();
        assert_eq!((opened.state, opened.runs), (ResourceBookState::InForce, 0));
        if loses_its_lease {
            let seen = seen_as_its_lease_goes(&bench, STEP);
            let [held, gone] = seen.as_slice() else {
                panic!("{case}: two looks: {seen:?}");
            };
            assert_eq!(held, &None, "{case}");
            assert!(stops(gone), "{case}: {gone:?}");
        } else {
            bench.fail(STEP);
        }
        let row = bench.row();
        let step = row.last_run.clone().unwrap_or_default();
        let taken = ResourceBookRow {
            runs: 1,
            first_run: Some(step.clone()),
            last_run: Some(step.clone()),
            ..opened
        };
        assert_eq!(row, unbooked(&taken, &step), "{case}");
        let left = given(&bench.host).0;
        assert!(stops(&left), "{case}: {left:?}");
        bench.close();
    }
}
