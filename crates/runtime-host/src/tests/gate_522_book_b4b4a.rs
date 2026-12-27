// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 BOOK-B4b-4a (`contracts/resource-readings.md`, "Bookings", *Stopping* and *Not confirmed*,
// and "Reconciliation", *Proved*), on the benches of `gate_522_book_b3` and `gate_522_book_chain`: two
// ends that left a row in force though its key may have changed, and what the proofs keep of a row.
//
// - The plan: which presses no page confirmed (p1); the row of a run that went on from one (p2), and
//   which reading is still compared with the row before (p3).
// - What is kept: a chain's head beside the runs that booked (k1), measured by the smallest change on
//   the row (k2); a row read back told apart from the same row of a run that confirmed nothing (k3); the
//   last run and whether it changed anything (k4); a select step and the catalog (k5).
// - End to end, through the host's own path of a scheduled run on a manual Runtime clock, with the
//   instance's switch on and off: a run whose lease is gone (e1), a failure that writes no terminal (e2),
//   a terminal the ledger refused (e3), a panic (e4), a run whose package never began (e5) and one that
//   has its terminal (e6); a tap made twice (e7), a round of `again` (e8), an ending page (e9); what a
//   chain (e10) and the two ways to the same row (e11) leave in the memory.
//
// The keys, the runs and the events are made up. Nothing sleeps and nothing here reads a clock but the
// manual one, which the fake device's frames carry too.

use super::*;
use crate::book_proof::{BookProofs, RowContents};
use crate::host::ContainedTaskCheckpointPoint;
use crate::resource_booking::{
    BookedRun, Compared, ComparedRow, CountedTurns, ReadBack, RunPresses,
};
use actingcommand_contract::{ResourceAdjustmentDeclaration, ResourceBookingDeclaration};
use actingcommand_execution_kernel::ContainedTaskTrace;
use actingcommand_policy::GivenBookState;

// Workflow #522 BOOK-B4b-4b: which rows stand for the runs before them, on this module's bench.
#[path = "gate_522_book_b4b4b.rs"]
mod gate_522_book_b4b4b;

// ---- The plan of the run's end. ----

// A booking of a loss of 30 of `resource.neutral_a` `per`.
fn spent_per(per: Value) -> ResourceBookingDeclaration {
    serde_json::from_value(json!({
        "id": "spent", "fact_key": KEY_A, "direction": "consume", "amount": 30, "per": per,
        "on_outcomes": ["done"], "max_runs": 8
    }))
    .expect("booking")
}

// What `note` notes of a run's presses.
fn noted(note: fn(&mut RunPresses)) -> RunPresses {
    let mut presses = RunPresses::new();
    note(&mut presses);
    presses
}

// The keys a press no page confirmed may have changed, each with the frame before the first such press: a
// key booked by `buy`, one booked per run, and one adjusted by the amount `sweep` shows. A press goes on
// unconfirmed when its step is tried again, or when the run goes on without the confirmation it should
// have been told; a round of `again` leaves none of them known. The last press of a run, which an ending
// page may have answered, is none, and a key left to its own reading never is.
#[test]
fn book_b4b4a_p1_a_press_no_page_confirmed_is_told_from_one_that_was() {
    let by_buy = spent_per(json!({"operation_id": "buy"}));
    let by_run = spent_per(json!("run"));
    let changed = |amount: Option<Value>| {
        let mut adjustment = json!({"id": "changed", "fact_key": KEY_C, "operation_id": "sweep"});
        if let Some(amount) = amount {
            adjustment["amount"] = amount;
        }
        serde_json::from_value::<ResourceAdjustmentDeclaration>(adjustment).expect("adjustment")
    };
    let by_amount = changed(Some(
        json!({"target_id": "count/gain", "direction": "gain"}),
    ));
    let left_to_its_reading = changed(None);
    for (case, presses, per_buy, per_run, shown) in [
        (
            "each confirmed",
            noted(|run| {
                run.start(0, "buy", true);
                run.press(10);
                run.confirm("buy");
                run.start(1, "leave", false);
                run.press(20);
            }),
            None,
            None,
            None,
        ),
        (
            "tried again after its press",
            noted(|run| {
                run.start(0, "buy", true);
                run.press(10);
                run.start(0, "buy", true);
                run.press(20);
                run.confirm("buy");
            }),
            Some(10),
            Some(10),
            None,
        ),
        (
            "tried again before any press",
            noted(|run| {
                run.start(0, "buy", true);
                run.start(0, "buy", true);
                run.press(20);
                run.confirm("buy");
            }),
            None,
            None,
            None,
        ),
        (
            "another operation tried again",
            noted(|run| {
                run.start(0, "open", false);
                run.press(10);
                run.start(0, "open", false);
                run.press(20);
                run.start(1, "buy", true);
                run.press(30);
                run.confirm("buy");
            }),
            None,
            Some(10),
            None,
        ),
        (
            "gone on from without its confirmation",
            noted(|run| {
                run.start(0, "buy", true);
                run.press(10);
                run.start(1, "leave", false);
            }),
            Some(10),
            Some(10),
            None,
        ),
        (
            "an amount shown, tried again",
            noted(|run| {
                run.start(0, "open", false);
                run.press(10);
                run.start(1, "sweep", true);
                run.press(20);
                run.start(1, "sweep", true);
                run.press(30);
                run.confirm("sweep");
            }),
            None,
            Some(20),
            Some(20),
        ),
        (
            "the press the run ended on",
            noted(|run| {
                run.start(0, "buy", true);
                run.press(10);
            }),
            None,
            None,
            None,
        ),
        (
            "gone round again, each step confirmed",
            noted(|run| {
                run.start(0, "open", false);
                run.press(10);
                run.start(1, "buy", true);
                run.press(20);
                run.confirm("buy");
                run.go_again();
                run.start(2, "open", false);
                run.press(30);
            }),
            Some(10),
            Some(10),
            Some(10),
        ),
    ] {
        let earliest = |bookings: &[ResourceBookingDeclaration],
                        adjustments: &[ResourceAdjustmentDeclaration]| {
            let keys = presses.uncounted_keys(bookings, adjustments);
            keys.into_values().next()
        };
        assert_eq!(
            earliest(std::slice::from_ref(&by_buy), &[]),
            per_buy,
            "{case}: booked by `buy`"
        );
        assert_eq!(
            earliest(std::slice::from_ref(&by_run), &[]),
            per_run,
            "{case}: booked per run"
        );
        assert_eq!(
            earliest(&[], std::slice::from_ref(&by_amount)),
            shown,
            "{case}: adjusted"
        );
        assert_eq!(
            earliest(&[], std::slice::from_ref(&left_to_its_reading)),
            None,
            "{case}: left to its reading"
        );
    }
}

// `run`, which went on from a press no page confirmed that may have changed `resource.neutral_a`, the
// last frame before it captured at `after_unix_ms`.
fn went_on(run: RunBooking, after_unix_ms: u64) -> RunBooking {
    RunBooking {
        unconfirmed: BTreeMap::from([(KEY_A.to_owned(), after_unix_ms)]),
        ..run
    }
}

// The row `row` as the run `by`, whose changes of it cannot be counted, ends it, its sums kept.
fn uncounted(row: &ResourceBookRow, by: &str) -> ResourceBookRow {
    stopped(
        row,
        ResourceBookState::Ended,
        ResourceBookEndReason::TurnsUncounted,
        Some(by),
    )
}

// 70 of the 100 of `event-a`, in force after one run.
fn stood() -> ResourceBookRow {
    in_force(
        "event-a",
        100,
        START_MS + 10,
        0,
        30,
        1,
        ("run-1", "run-1"),
        NOW_MS - 100,
    )
}

// A run that succeeds on a listed outcome, having gone on from such a press, ends the row it would have
// booked on (`turns_uncounted`): one runs had booked on as it was, a new one or one a chain's head opened
// as its own, so that the key is not known whichever row it was; nothing is told as booked. One that
// failed, or ended as its package does not list, says what it said before. A press that may have
// changed another key leaves this one booked, and a run that failed at its entry touches nothing.
#[test]
fn book_b4b4a_p2_a_run_that_went_on_from_one_ends_the_row_uncounted() {
    let record = base("event-a", 100, START_MS + 10);
    let opened = in_force(
        "event-a",
        100,
        START_MS + 10,
        0,
        0,
        0,
        ("", ""),
        NOW_MS - 100,
    );
    let own = in_force(
        "event-a",
        100,
        START_MS + 10,
        0,
        30,
        1,
        ("run-2", "run-2"),
        NOW_MS,
    );
    let spending =
        |outcome_key: Option<&str>| run("run-2", outcome_key, vec![spent(8)], &[NOW_MS - 1]);
    for (case, before, outcome_key, expected) in [
        (
            "runs booked on it",
            Some(stood()),
            Some("done"),
            uncounted(&stood(), "run-2"),
        ),
        ("no row", None, Some("done"), uncounted(&own, "run-2")),
        (
            "a chain's head opened it",
            Some(opened),
            Some("done"),
            uncounted(&own, "run-2"),
        ),
        (
            "it failed",
            Some(stood()),
            None,
            unbooked(&stood(), "run-2"),
        ),
        (
            "an end its package does not list",
            Some(stood()),
            Some("other"),
            unbooked(&stood(), "run-2"),
        ),
    ] {
        let mut book = before.map_or_else(ResourceBook::default, |row| book_of(&[(KEY_A, row)]));
        let ending = went_on(spending(outcome_key), NOW_MS - 2);
        let plan = end(&mut book, &ending, &record);
        assert_eq!(book.row(KEY_A), Some(&expected), "{case}");
        assert!(plan.proof.booked.is_empty(), "{case}: {:?}", plan.proof);
        let told = row_state(&expected, &record);
        assert!(
            matches!(told, Some(GivenBookState::Stopped { .. })),
            "{case}: {told:?}"
        );
    }

    let another = RunBooking {
        unconfirmed: BTreeMap::from([(KEY_C.to_owned(), NOW_MS - 2)]),
        ..spending(Some("done"))
    };
    let mut book = book_of(&[(KEY_A, stood())]);
    end(&mut book, &another, &record);
    let booked = in_force(
        "event-a",
        100,
        START_MS + 10,
        0,
        60,
        2,
        ("run-1", "run-2"),
        NOW_MS,
    );
    assert_eq!(book.row(KEY_A), Some(&booked), "another key's press");

    let at_entry = RunBooking {
        at_entry: true,
        ..went_on(spending(None), NOW_MS - 2)
    };
    let mut book = book_of(&[(KEY_A, stood())]);
    assert_eq!(end(&mut book, &at_entry, &record), RunPlan::default());
    assert_eq!(book.row(KEY_A), Some(&stood()), "at its entry");
}

// The run's own reading of the key is compared with the 70 booked before it where no unconfirmed press
// came before its frame: it matches, or drifts by 10. After such a press it holds nobody knows what: it is
// not compared, so the same 60 drifts from nothing. The row the run would have opened on it ends as its
// own, with what it confirmed after.
#[test]
fn book_b4b4a_p3_only_a_reading_before_that_press_is_compared() {
    for (read, pressed_after, compared, drifts) in [
        (70, READ_AT, 1, Vec::new()),
        (60, READ_AT, 1, vec![-10]),
        (60, READ_AT - 1, 0, Vec::new()),
    ] {
        let case = format!("{read}, pressed after {pressed_after}");
        let mut ending = went_on(
            reader("run-2", "event-a", "event-own", read, Some(BookRule::Exact)),
            pressed_after,
        );
        ending.bookings = vec![spent(8)];
        ending.confirmations = vec![(READ_AT + 1, "confirm".to_owned())];
        let mut book = book_of(&[(KEY_A, stood())]);
        let plan = end(&mut book, &ending, &base("event-own", read, READ_AT));
        assert_eq!(plan.proof.compared.len(), compared, "{case}");
        let written = plan.write.unwrap_or_else(|| panic!("{case}: a write"));
        assert_eq!(drifts_by(&written), drifts, "{case}");
        if drifts.is_empty() {
            let on_reading = in_force(
                "event-own",
                read,
                READ_AT,
                0,
                30,
                1,
                ("run-2", "run-2"),
                NOW_MS,
            );
            let expected = uncounted(&on_reading, "run-2");
            assert_eq!(book.row(KEY_A), Some(&expected), "{case}");
        }
    }
}

// ---- What is kept beside the book. ----

const KEPT_ON: &str = "neutral.instance";

/// One instance's book and what is kept beside it, one run's end after another.
#[derive(Clone, Default)]
struct Kept {
    book: ResourceBook,
    proofs: BookProofs,
}

impl Kept {
    // The end of `run`, of the package content `content` (none: not known), the key's record then `on`.
    fn end(&mut self, content: Option<&str>, run: &RunBooking, on: &BookBase) {
        let plan = end(&mut self.book, run, on);
        self.proofs.note(KEPT_ON, content, &plan.proof, false);
    }

    // The head `run_id` of a chain, of `content`, hands the key on.
    fn heads(&mut self, content: Option<&str>, run_id: &str, on: &BookBase) {
        let passing = head(run(run_id, Some("done"), Vec::new(), &[]), true);
        self.end(content, &passing, on);
    }

    // The run `run_id` of `content` spends 30 of it.
    fn spends(&mut self, content: &str, run_id: &str, on: &BookBase) {
        let spending = run(run_id, Some("done"), vec![spent(8)], &[NOW_MS - 1]);
        self.end(Some(content), &spending, on);
    }

    // A recognition maintenance package's run reads `value` as `event` in place of `replaced`: the key's
    // record from then on.
    fn reads(&mut self, replaced: &str, event: &str, value: i64) -> BookBase {
        let on = base(event, value, READ_AT);
        let run_id = format!("run-of-{event}");
        let reading = reader(&run_id, replaced, event, value, Some(BookRule::Exact));
        self.end(Some("reader"), &reading, &on);
        on
    }

    fn row(&self) -> &RowContents {
        self.proofs.row(KEPT_ON, KEY_A).expect("a row is kept")
    }

    fn proved(&self) -> Vec<String> {
        self.proofs.proved(KEPT_ON, KEY_A)
    }
}

fn text(content: &str) -> Option<String> {
    Some(content.to_owned())
}

// The content of a chain's head is kept from the row it opened on: on the row no run booked on yet, then
// with the step that booked on it, and beside another head that left it. A reading that matches proves
// them with the step. A head whose package changed is another content: the proofs of its step and of the
// head before do not cover it until a reading matches a row it ran on, and a drift there takes back its
// step's, whose content is on the row, and not the earlier head's. Where a head's content is not known, or no
// run booked on the row a head opened, a drift takes every one back.
#[test]
fn book_b4b4a_k1_a_changed_head_is_not_covered_by_the_proofs_before_it() {
    let first = base("event-a", 100, START_MS + 10);
    let mut kept = Kept::default();
    kept.heads(Some("head-1"), "run-h1", &first);
    let opened = RowContents {
        heads: BTreeSet::from([text("head-1")]),
        ..RowContents::default()
    };
    assert_eq!(kept.row(), &opened, "no run booked on it yet");
    kept.spends("step", "run-s1", &first);
    kept.heads(Some("head-0"), "run-h0", &first);
    let row = kept.row();
    assert_eq!(row.first_run, text("run-s1"));
    assert_eq!(row.contents, BTreeMap::from([(text("step"), Some(30))]));
    assert_eq!(row.heads, BTreeSet::from([text("head-0"), text("head-1")]));
    assert!(kept.proved().is_empty(), "not read");
    let second = kept.reads("event-a", "event-r", 70);
    let before = ["head-0", "head-1", "step"];
    assert_eq!(kept.proved(), before);

    for (read, proved) in [
        (40, vec!["head-0", "head-1", "head-2", "step"]),
        (10, vec!["head-0", "head-1"]),
    ] {
        let mut next = kept.clone();
        next.heads(Some("head-2"), "run-h2", &second);
        next.spends("step", "run-s2", &second);
        assert_eq!(next.proved(), before, "the changed head is not");
        next.reads("event-r", "event-s", read);
        assert_eq!(next.proved(), proved, "{read}");
    }

    let mut unknown = kept.clone();
    unknown.heads(None, "run-h3", &second);
    unknown.spends("step", "run-s3", &second);
    let mut matched = unknown.clone();
    matched.reads("event-r", "event-s", 40);
    assert_eq!(matched.proved(), before, "one not known is never proved");
    unknown.reads("event-r", "event-s", 10);
    assert!(unknown.proved().is_empty(), "nor told from the others");

    kept.heads(Some("head-1"), "run-h4", &second);
    kept.reads("event-r", "event-s", 60);
    assert!(kept.proved().is_empty(), "the head took it, or anyone");
}

// A head booked nothing to measure a range by: the smallest change any run booked on the row stands for it.
// A match in a range as wide as that change proves neither, one a value narrower both, and one on a row
// whose runs changed nothing none. A head that left a row this memory did not see from its first run on
// holds a content of nobody's: a drift takes back every one. A write the store refused opened no row, so
// nothing is kept of it.
#[test]
fn book_b4b4a_k2_a_head_is_measured_by_the_smallest_change_on_its_row() {
    let compared = |found: Compared| RunProof {
        compared: vec![(
            KEY_A.to_owned(),
            ComparedRow {
                first_run: text("run-s1"),
                found,
            },
        )],
        ..RunProof::default()
    };
    let handed = |first_run: Option<String>, opened: bool| RunProof {
        handed_on: vec![(KEY_A.to_owned(), HandedOn { first_run, opened })],
        ..RunProof::default()
    };
    for (least, width, proved) in [
        (Some(30), 29, vec!["head", "step"]),
        (Some(30), 30, Vec::new()),
        (None, 0, Vec::new()),
    ] {
        let mut proofs = BookProofs::default();
        proofs.note(KEPT_ON, Some("head"), &handed(None, true), false);
        let booked = RunProof {
            booked: vec![(
                KEY_A.to_owned(),
                BookedRun {
                    first_run: text("run-s1"),
                    run: "run-s1".to_owned(),
                    opened: true,
                    after_head: true,
                    read_back: false,
                    least,
                    max_runs: Some(8),
                },
            )],
            ..RunProof::default()
        };
        proofs.note(KEPT_ON, Some("step"), &booked, false);
        let matched = compared(Compared::Matched { width, own: None });
        proofs.note(KEPT_ON, Some("reader"), &matched, false);
        assert_eq!(proofs.proved(KEPT_ON, KEY_A), proved, "{least:?}, {width}");
    }

    let mut kept = Kept::default();
    let first = base("event-a", 100, START_MS + 10);
    kept.spends("other", "run-1", &first);
    kept.reads("event-a", "event-r", 70);
    assert_eq!(kept.proved(), ["other"]);
    let unseen = handed(text("run-s1"), false);
    kept.proofs.note(KEPT_ON, Some("head"), &unseen, false);
    assert_eq!(kept.row().contents, BTreeMap::from([(None, None)]));
    let drifted = compared(Compared::Drifted);
    kept.proofs.note(KEPT_ON, Some("reader"), &drifted, false);
    assert!(kept.proved().is_empty(), "whoever was on it");

    let mut refused = BookProofs::default();
    refused.note(KEPT_ON, Some("head"), &handed(None, true), true);
    assert_eq!(refused.row(KEPT_ON, KEY_A), None);
}

// Two runs leave the very same row: one that took an unknown amount and read the balance after, and one
// that books the key, read it on its way and confirmed nothing, whose base may be of before what it took.
// Which it was is said at the run's end and kept: the content that read it back, and none for the other.
// A run that books on the first row after it is kept beside it, and does not take its place.
#[test]
fn book_b4b4a_k3_a_row_read_back_is_told_from_one_that_confirmed_nothing() {
    let on = base("event-own", 500, READ_AT);
    let reads = || reader("run-2", "event-a", "event-own", 500, Some(BookRule::Exact));
    let keys = BTreeSet::from([KEY_A.to_owned()]);
    let mut after_its_press = ReadBack::default();
    after_its_press.press(0);
    after_its_press.read(0, READ_AT);
    let read_back = RunBooking {
        adjusts: keys.clone(),
        catalog: keys,
        turns: CountedTurns::Unknown,
        read_back: BTreeMap::from([(KEY_A.to_owned(), after_its_press)]),
        ..reads()
    };
    let confirmed_nothing = RunBooking {
        bookings: vec![spent(8)],
        ..reads()
    };
    let (mut back, mut counted) = (Kept::default(), Kept::default());
    back.end(Some("content-1"), &read_back, &on);
    counted.end(Some("content-1"), &confirmed_nothing, &on);
    assert_eq!(back.book, counted.book, "one and the same row");
    assert!(back.book.row(KEY_A).is_some());
    let expected = RowContents {
        first_run: text("run-2"),
        last_run: text("run-2"),
        contents: BTreeMap::from([(text("content-1"), None)]),
        max_runs: Some(8),
        ..RowContents::default()
    };
    assert_eq!(counted.row(), &expected);
    let expected = RowContents {
        read_back: text("content-1"),
        max_runs: None,
        ..expected
    };
    assert_eq!(back.row(), &expected);

    back.spends("content-2", "run-3", &on);
    let row = back.row();
    assert_eq!(
        row.read_back,
        text("content-1"),
        "still the one that opened it"
    );
    assert_eq!(
        row.contents,
        BTreeMap::from([(text("content-1"), None), (text("content-2"), Some(30))])
    );
    assert_eq!((&row.last_run, row.last_changed), (&text("run-3"), true));
}

// The latest run that booked on the row, and whether it booked a change: one that counted and confirmed
// nothing is the last too, and says so.
#[test]
fn book_b4b4a_k4_a_last_run_that_changed_nothing_is_remembered() {
    let first = base("event-a", 100, START_MS + 10);
    let mut kept = Kept::default();
    for (run_id, confirmed_at, changed) in [
        ("run-1", vec![NOW_MS - 1], true),
        ("run-2", Vec::new(), false),
        ("run-3", vec![NOW_MS - 1], true),
    ] {
        let counted = run(run_id, Some("done"), vec![spent(8)], &confirmed_at);
        kept.end(Some("content-1"), &counted, &first);
        let row = kept.row();
        assert_eq!(row.first_run, text("run-1"), "{run_id}");
        assert_eq!(row.last_run, text(run_id));
        assert_eq!(row.last_changed, changed, "{run_id}");
    }
}

// A package with a select step on the row, a chain's head too, is remembered from then on. The catalog is
// the one in force at the end of every run on it, and none once two differ or one is not known. A row
// opened on the next reading starts anew.
#[test]
fn book_b4b4a_k5_a_select_step_and_the_catalog_are_kept_with_the_row() {
    let told = |booking: RunBooking, chooses: bool, catalog: Option<&str>| RunBooking {
        chooses,
        catalog_hash: catalog.map(str::to_owned),
        ..booking
    };
    let spending = |run_id: &str| run(run_id, Some("done"), vec![spent(8)], &[NOW_MS - 1]);
    let first = base("event-a", 1_000, START_MS + 10);
    let mut kept = Kept::default();
    for (run_id, chooses, catalog, any_chose, one_catalog) in [
        ("run-1", false, Some("one"), false, Some("one")),
        ("run-2", true, Some("one"), true, Some("one")),
        ("run-3", false, Some("two"), true, None),
        ("run-4", false, Some("one"), true, None),
    ] {
        let ending = told(spending(run_id), chooses, catalog);
        kept.end(Some("content-1"), &ending, &first);
        let row = kept.row();
        assert_eq!(row.chooses, any_chose, "{run_id}");
        assert_eq!(row.catalog_hash.as_deref(), one_catalog, "{run_id}");
    }

    let second = kept.reads("event-a", "event-r", 880);
    let mut headed = kept.clone();
    kept.end(
        Some("content-1"),
        &told(spending("run-5"), false, Some("two")),
        &second,
    );
    let row = kept.row();
    assert_eq!(
        (row.chooses, row.catalog_hash.as_deref()),
        (false, Some("two")),
        "a row of its own"
    );
    kept.end(
        Some("content-1"),
        &told(spending("run-6"), false, None),
        &second,
    );
    assert_eq!(kept.row().catalog_hash, None, "one not known");

    let passing = head(run("run-h1", Some("done"), Vec::new(), &[]), true);
    headed.end(Some("head-1"), &told(passing, true, Some("two")), &second);
    headed.end(
        Some("content-1"),
        &told(spending("run-5"), false, Some("two")),
        &second,
    );
    let row = headed.row();
    assert_eq!(
        (row.chooses, row.catalog_hash.as_deref()),
        (true, Some("two")),
        "its head chose"
    );
}

// ---- End to end: an end without a terminal. ----

const RECORD_REFUSED: &str = "run_record_write_injected_failure";
const TERMINAL_REFUSED: &str = "scheduling_terminal_append_injected_failure";
const WARNING_REFUSED: &str = "run_breach_warning_injected_refusal";

// The key's row of `bench` ([`ChainBench::live`]), and beside it 5 left of 7 of another key, which no run
// of these tests touches: both in force.
fn two_rows(bench: &ChainBench) -> (ResourceBookRow, ResourceBookRow) {
    let live = bench.live();
    let other = in_force(
        "event-c",
        7,
        live.base_observed_at_unix_ms,
        0,
        2,
        1,
        ("run-1", "run-1"),
        live.as_of_unix_ms,
    );
    write_rows(
        &bench.host,
        POLICY_INSTANCE_ALIAS,
        "run-0",
        &[(KEY_C, other.clone())],
    );
    (live, other)
}

// Both rows as the store holds them now.
fn both(host: &RuntimeHost) -> (ResourceBookRow, ResourceBookRow) {
    let book = stored_book(host, POLICY_INSTANCE_ALIAS);
    let row = |fact_key: &str| {
        let row = book.row(fact_key).cloned();
        row.unwrap_or_else(|| panic!("the row of {fact_key}"))
    };
    (row(KEY_A), row(KEY_C))
}

// Whether every row based on a reading observed by some instant is doubted, in memory alone.
fn doubted(host: &RuntimeHost) -> bool {
    host.book_doubt_for_test(POLICY_INSTANCE_ALIAS)
        .expect("what is noted beside the book")
        .contains("unwritten_unix_ms: Some(")
}

/// A dispatch of `HEAD` that ended without a terminal ([`unended`]), both rows as they were before it.
struct Unended {
    bench: ChainBench,
    before: (ResourceBookRow, ResourceBookRow),
    run: String,
    run_id: RunId,
    failed: RuntimeHostError,
}

// On an instance whose switch is `on` or not, a dispatch of `HEAD`, whose package spends 30 a run, that
// fails as `arm` brought about before it ran, and leaves no terminal in the ledger.
fn unended(on: bool, arm: impl FnOnce(&ChainBench, &PolicyRunContext)) -> Unended {
    let bench = ChainBench::switched(
        &chain(false, &[]),
        vec![(HEAD, spends("neutral.book.unended"))],
        on,
    );
    let before = two_rows(&bench);
    let (context, request) = bench.admit(HEAD, 0);
    arm(&bench, &context);
    let failed = bench
        .host
        .run_scheduled_contained_task(&context, &request)
        .expect_err("the run fails");
    let ended = Unended {
        run: ChainBench::text(&context),
        run_id: context.run_id(),
        bench,
        before,
        failed,
    };
    for event_type in [
        EventType::TaskCompleted,
        EventType::TaskFailed,
        EventType::TaskCancelled,
    ] {
        assert_eq!(ended.recorded(event_type), 0, "no terminal: {event_type:?}");
    }
    ended
}

impl Unended {
    // How many records of `event_type` the ledger holds of the run.
    fn recorded(&self, event_type: EventType) -> usize {
        self.bench
            .host
            .query_persisted_events_for_test(EventQuery {
                run_id: Some(self.run_id),
                event_type: Some(event_type),
                ..EventQuery::default()
            })
            .expect("the run's records")
            .len()
    }

    // Both rows ended by the run where the switch is on; else both as they were, and doubted.
    fn assert_ended(&self, on: bool) {
        let (live, other) = &self.before;
        let expected = if on {
            (unbooked(live, &self.run), unbooked(other, &self.run))
        } else {
            self.before.clone()
        };
        assert_eq!(both(&self.bench.host), expected, "switched on: {on}");
        self.assert_doubted(!on);
    }

    fn assert_doubted(&self, expected: bool) {
        assert_eq!(doubted(&self.bench.host), expected);
        let unwritten = warnings_of(&self.bench.host, UNWRITTEN);
        assert!(unwritten.is_empty(), "{unwritten:?}");
    }

    // The run failed with `code`, a failure that stops the whole Runtime, and the host closes.
    //
    // Who stops it depends on the failure. The ledger's own is handed back as it is, before anything of the
    // run is settled (`record_scheduled_policy_failure`), and the run's caller stops the Runtime on it:
    // here that is the test. Any other is latched where the run ends ([`Self::latched_with`]).
    fn stopped_with(self, code: &str) {
        assert_eq!(self.failed.code(), code);
        assert!(
            self.failed.is_fatal() && self.failed.halts_runtime(),
            "{:?}",
            self.failed
        );
        if let Err(error) = self.bench.closed() {
            assert_eq!(error.code(), code);
        }
    }

    // [`Self::stopped_with`], and the host latched it.
    fn latched_with(self, code: &str) {
        let latched = self.bench.host.fatal_error().expect("runtime health");
        assert_eq!(latched.as_ref().map(|error| error.code()), Some(code));
        self.stopped_with(code);
    }
}

// The run's lease is gone when its end begins: the Runtime clock passed its deadline and the grace after
// it, and the sweep took the lease. The run writes no terminal, and every row in force of its instance
// ends by it, that of a key it never touches too. With the switch off the stored book is as it was, and what
// it holds is doubted.
#[test]
fn book_b4b4a_e1_a_run_whose_lease_is_gone_ends_every_row() {
    for on in [true, false] {
        let ended = unended(on, |bench, context| {
            let (host, clock) = (Arc::clone(&bench.host), Arc::clone(&bench.clock));
            let token = context.lease_token();
            bench
                .host
                .run_at_leased_checkpoint_for_test(
                    ContainedTaskCheckpointPoint::ExecutionEnded,
                    token.instance_id(),
                    token.lease_id(),
                    move |_| {
                        clock.advance(60 * MINUTE_MS);
                        host.expire_due_leases_for_test()
                            .expect("a sweep past the run's bound");
                    },
                )
                .expect("arm the lease's end");
        });
        let gone = [
            RuntimeErrorCode::LeaseMissing.as_str(),
            RuntimeErrorCode::LeaseMismatch.as_str(),
        ];
        assert!(gone.contains(&ended.failed.code()), "{:?}", ended.failed);
        ended.assert_ended(on);
        ended.bench.close();
    }
}

// A failure that writes no terminal while the run holds its lease (the ledger refused the record of the
// step it had just pressed): the rows ended before the lease did, so that the run after it on the instance
// is judged by rows that had.
#[test]
fn book_b4b4a_e2_a_failure_without_a_terminal_ends_every_row_before_its_lease() {
    for on in [true, false] {
        let seen = Arc::new(std::sync::Mutex::new(None));
        let at_lease_end = Arc::clone(&seen);
        let ended = unended(on, move |bench, context| {
            bench
                .host
                .fail_next_record_write_for_test(EventType::TaskStepFinished)
                .expect("arm the refused record");
            let (host, token) = (Arc::clone(&bench.host), context.lease_token());
            bench
                .host
                .run_at_leased_checkpoint_for_test(
                    ContainedTaskCheckpointPoint::FailedRunLeaseEnd,
                    token.instance_id(),
                    token.lease_id(),
                    move |_| {
                        *at_lease_end.lock().expect("the rows seen") = Some(both(&host));
                    },
                )
                .expect("arm the look at the lease's end");
        });
        let steps = [EventType::TaskStepStarted, EventType::TaskStepFinished];
        assert_eq!(
            steps.map(|event_type| ended.recorded(event_type)),
            [1, 0],
            "the step it pressed for has no end"
        );
        ended.assert_ended(on);
        let seen = seen.lock().expect("the rows seen").take();
        assert_eq!(
            seen,
            Some(both(&ended.bench.host)),
            "as they were when the lease ended"
        );
        ended.stopped_with(RECORD_REFUSED);
    }
}

// The run succeeded and its book was written, and then the ledger refused its terminal: the 30 it booked
// stay on the row, which ends by it, as the other key's does. With the switch off the row stays booked, as
// before, and is doubted.
#[test]
fn book_b4b4a_e3_a_refused_terminal_ends_the_rows_the_run_had_just_booked() {
    for on in [true, false] {
        let ended = unended(on, |bench, _| {
            bench
                .host
                .fail_next_scheduling_terminal_append_for_test()
                .expect("arm the refused terminal");
        });
        let (live, other) = &ended.before;
        let (row, beside) = both(&ended.bench.host);
        let booked = in_force(
            &live.base_event,
            100,
            live.base_observed_at_unix_ms,
            0,
            60,
            2,
            ("run-1", ended.run.as_str()),
            row.as_of_unix_ms,
        );
        if on {
            assert_eq!(row, unbooked(&booked, &ended.run));
            assert_eq!(beside, unbooked(other, &ended.run));
        } else {
            assert_eq!((&row, &beside), (&booked, other));
        }
        ended.assert_doubted(!on);
        ended.latched_with(TERMINAL_REFUSED);
    }
}

// A panic leaves the run's execution: nothing is written while it unwinds, and the rows are doubted. (The
// guard is dropped so while the run goes on; its own end then books as ever.)
#[test]
fn book_b4b4a_e4_a_panic_leaves_the_rows_doubted() {
    let bench = ChainBench::switched(
        &chain(false, &[]),
        vec![(HEAD, spends("neutral.book.unwound"))],
        true,
    );
    let before = two_rows(&bench);
    let (context, request) = bench.admit(HEAD, 0);
    assert!(!doubted(&bench.host));
    let seen = Arc::new(std::sync::Mutex::new(None));
    let (host, unwound) = (Arc::clone(&bench.host), Arc::clone(&seen));
    let token = context.lease_token();
    bench
        .host
        .run_at_leased_checkpoint_for_test(
            ContainedTaskCheckpointPoint::ExecutionEnded,
            token.instance_id(),
            token.lease_id(),
            move |run| {
                host.unwind_book_guard_for_test(run.request_id())
                    .expect("the guard of the run's book");
                *unwound.lock().expect("what was seen") = Some((both(&host), doubted(&host)));
            },
        )
        .expect("arm the panic");
    let receipt = bench
        .host
        .run_scheduled_contained_task(&context, &request)
        .expect("the scheduled run");
    bench
        .host
        .complete_scheduled_policy_run(&context, &receipt)
        .expect("the run settles");
    let seen = seen.lock().expect("what was seen").take();
    assert_eq!(seen, Some((before, true)));
    assert_eq!(bench.booked(), (ResourceBookState::InForce, 40, 2));
    bench.close();
}

// A run that ends without a terminal before its own package began changed nothing: the ledger refused what
// it told before its kernel's first request. Both rows stay in force, and nothing is doubted.
#[test]
fn book_b4b4a_e5_a_run_whose_package_never_began_ends_no_row() {
    let ended = unended(true, |bench, _| {
        bench
            .host
            .refuse_next_breach_warning_for_test()
            .expect("arm the refused warning");
        bench
            .host
            .before_run_kernel_for_test(POLICY_INSTANCE_ALIAS, |run| {
                let refused = run.record(ContainedTaskTrace::CaptureCompleted {
                    width: 2,
                    height: 1,
                });
                assert!(refused.is_err(), "a capture's end with no frame");
            })
            .expect("the run object hook");
    });
    // A package's admission, the first record of its run, is a `task.requested`.
    assert_eq!(
        ended.recorded(EventType::TaskRequested),
        0,
        "its package never began"
    );
    assert_eq!(both(&ended.bench.host), ended.before);
    ended.assert_doubted(false);
    ended.stopped_with(WARNING_REFUSED);
}

// A run that failed with its terminal ends the row of its own key alone, as before: its book was written
// beside that terminal.
#[test]
fn book_b4b4a_e6_a_failed_run_with_its_terminal_ends_its_own_keys_alone() {
    let bench = ChainBench::switched(
        &chain(false, &[]),
        vec![(HEAD, acts("neutral.book.fails", false))],
        true,
    );
    let (live, other) = two_rows(&bench);
    let run = bench.fail(HEAD);
    assert_eq!(both(&bench.host), (unbooked(&live, &run), other));
    assert!(!doubted(&bench.host));
    bench.close();
}

// ---- End to end: a press no page confirmed. ----

const HOME: [u8; 3] = [255, 0, 0];
const DONE: [u8; 3] = [255, 255, 255];
const STOP: [u8; 3] = [0, 255, 0];

// A booking of a loss of 30 of `resource.neutral_a` `per`, on the outcomes `on`.
fn booking(per: &Value, on: &[&str]) -> Value {
    json!({"id": "spent", "fact_key": KEY_A, "direction": "consume", "amount": 30, "per": per,
           "on_outcomes": on, "max_runs": 8})
}

// From now on the bench's device shows `home` until a run's own input number `at`, then `then`.
fn shows_after(bench: &ChainBench, at: usize, then: [u8; 3]) {
    let (seen, clock) = (Arc::clone(&bench.inputs), Arc::clone(&bench.clock));
    *bench.state.pixel_script.lock().expect("pixel script") = Some(Arc::new(
        move |_capture: usize, count: usize| -> Vec<(usize, [u8; 3])> {
            clock.advance(1);
            let own = count.saturating_sub(seen.load(Ordering::Acquire));
            vec![(0, if own < at { HOME } else { then })]
        },
    ));
}

/// What a run left of the row it began on ([`one_run`]).
struct Left {
    /// The row as it was before the run.
    live: ResourceBookRow,
    run: String,
    row: ResourceBookRow,
    doubted: bool,
}

// One dispatch of `HEAD`, which runs `package` and succeeds, on an instance whose switch is `on` or not and
// where 70 of the 100 read is booked in force; the device shows `then` once the run's input number `at`
// came, `home` before.
fn one_run(package: Vec<u8>, on: bool, at: usize, then: [u8; 3]) -> Left {
    let bench = ChainBench::switched(&chain(false, &[]), vec![(HEAD, package)], on);
    shows_after(&bench, at, then);
    let live = bench.live();
    let taps = bench.state.input_count.load(Ordering::Acquire);
    let ran = bench.run(HEAD, 0);
    let made = bench.state.input_count.load(Ordering::Acquire) - taps;
    assert_eq!(made, at, "the taps the run made");
    let left = Left {
        live,
        run: ran.run,
        row: bench.row(),
        doubted: doubted(&bench.host),
    };
    bench.close();
    left
}

impl Left {
    // The run booked 30 on the row, as every run did before.
    fn assert_booked(&self, doubted: bool, case: &str) {
        let booked = in_force(
            &self.live.base_event,
            100,
            self.live.base_observed_at_unix_ms,
            0,
            60,
            2,
            ("run-1", self.run.as_str()),
            self.row.as_of_unix_ms,
        );
        assert_eq!(self.row, booked, "{case}");
        assert_eq!(self.doubted, doubted, "{case}");
    }

    // The run ended the row, its turns not counted.
    fn assert_uncounted(&self, case: &str) {
        assert_eq!(self.row, uncounted(&self.live, &self.run), "{case}");
        assert!(!self.doubted, "{case}");
    }
}

// The step's one tap may be made twice, as linear steps and as a page graph. Taken at once it is booked.
// Where the page did not come and the step taps again, and only then confirms, how often the 30 was taken is
// not known: the row ends `turns_uncounted` by the run, its sums kept, whether the key is booked per
// confirmation or per run. With the switch off the book is written as before, one confirmation booked, and
// what it holds is doubted.
#[test]
fn book_b4b4a_e7_a_tap_made_twice_for_one_confirmation_is_not_counted() {
    let confirmed = json!({"operation_id": "leave"});
    for (graph, per) in [
        (false, &confirmed),
        (false, &json!("run")),
        (true, &confirmed),
    ] {
        let package = || {
            let booked = booking(per, &["done"]);
            let mut parts = policy_package_parts("neutral.book.twice", false, Some(booked));
            if graph {
                as_graph(&mut parts);
            }
            let tap = &mut parts.task["operations"][0];
            tap["retryable"] = json!(true);
            tap["max_attempts"] = json!(2);
            tap["retry_interval_ms"] = json!(1);
            tap["expect_after"] = json!({"page_id": "done", "timeout_ms": 100});
            written_policy_package(parts)
        };
        let case = format!("a page graph: {graph}, {per}");
        one_run(package(), true, 1, DONE).assert_booked(false, &case);
        one_run(package(), true, 2, DONE).assert_uncounted(&case);
        one_run(package(), false, 2, DONE).assert_booked(true, &case);
    }
}

// The same tap as the block of an `again` of two rounds: the first round comes back to `home`, the second
// arrives. The run's one turn does not say what the round that did not take had taken.
#[test]
fn book_b4b4a_e8_a_round_that_did_not_take_is_not_counted() {
    let package = || {
        let booked = booking(&json!("run"), &["done"]);
        let mut parts = policy_package_parts("neutral.book.again", false, Some(booked));
        parts.task["operations"][0]["expect_after"]["timeout_ms"] = json!(100);
        parts.task["again"] =
            json!({"first": "leave", "last": "leave", "at_most": 2, "settle_ms": 0});
        written_policy_package(parts)
    };
    one_run(package(), true, 1, DONE).assert_booked(false, "the first round took");
    one_run(package(), true, 2, DONE).assert_uncounted("the second did");
    one_run(package(), false, 2, DONE).assert_booked(true, "switched off");
}

// Makes a run of `parts` end well on the page `stop` too, on the outcome `stopped`: an ending page, which
// confirms no operation.
fn may_stop(parts: &mut PolicyPackageParts) {
    parts.task["scheduling_outcome"] = json!({"mappings": [
        {"outcome_key": "done", "effect": "no_designated_effect", "terminal_pages": ["done"]},
        {"outcome_key": "stopped", "effect": "no_designated_effect", "terminal_pages": ["stop"]}
    ]});
    parts.targets.push(colour("page/stop", 0, STOP));
    parts.pages.push("stop");
}

// The run's one tap lands on an ending page. That is no press gone on from: the run books what its package
// says of that end in `on_outcomes`, 30 where it lists it, and where it does not the row ends as of a run
// that booked nothing (`run_unbooked`), as before.
#[test]
fn book_b4b4a_e9_a_press_that_lands_on_an_ending_page_counts_as_its_package_says() {
    for (listed, books) in [(vec!["done", "stopped"], true), (vec!["done"], false)] {
        let booked = booking(&json!("run"), &listed);
        let mut parts = policy_package_parts("neutral.book.ending", false, Some(booked));
        may_stop(&mut parts);
        let left = one_run(written_policy_package(parts), true, 1, STOP);
        if books {
            left.assert_booked(false, "listed");
        } else {
            assert_eq!(left.row, unbooked(&left.live, &left.run), "not listed");
            assert!(!left.doubted);
        }
    }
}

// ---- End to end: what is kept. ----

// What the host keeps of the key's row, and the hash of the catalog in force.
fn kept_of(bench: &ChainBench) -> (RowContents, Option<String>) {
    let row = bench
        .host
        .book_row_contents_for_test(POLICY_INSTANCE_ALIAS, KEY_A)
        .expect("the proofs")
        .expect("a row is kept");
    let catalog = bench
        .host
        .active_policy_catalog()
        .expect("the catalog in force")
        .map(|generation| generation.catalog_hash().to_owned());
    (row, catalog)
}

// One round of a chain: its head's content is kept from the row it opened on, and is another than that of
// its step, which booked 30; no package of it has a select step, and both ends were judged by the one catalog
// in force.
#[test]
fn book_b4b4a_e10_a_chains_head_is_kept_with_the_row_its_step_books_on() {
    let bench = ChainBench::new(
        &chain(false, &[step(STEP, HEAD, false, TAKES)]),
        vec![
            (HEAD, navigates("neutral.chain.head")),
            (STEP, spends("neutral.chain.step")),
        ],
    );
    bench.read(100);
    bench.run(HEAD, 0);
    let (opened, catalog) = kept_of(&bench);
    assert!(catalog.is_some());
    let head = opened.heads.iter().flatten().next().cloned();
    assert!(head.is_some(), "its content is known: {opened:?}");
    let expected = RowContents {
        heads: BTreeSet::from([head.clone()]),
        catalog_hash: catalog.clone(),
        ..RowContents::default()
    };
    assert_eq!(opened, expected);

    let ran = bench.run(STEP, 0);
    let (row, _) = kept_of(&bench);
    let content = row.contents.keys().flatten().next().cloned();
    assert!(content.is_some(), "its content is known: {row:?}");
    assert_ne!(content, head);
    let expected = RowContents {
        first_run: Some(ran.run.clone()),
        last_run: Some(ran.run),
        last_changed: true,
        contents: BTreeMap::from([(content, Some(30))]),
        max_runs: Some(8),
        ..expected
    };
    assert_eq!(row, expected);
    bench.close();
}

// Two runs that read 45 on their way leave the same row, nothing booked on it: one reads after its one tap,
// which takes what its package does not know; the other reads before it, books 30 per confirmation, and
// lands on an ending page it lists, which confirms nothing. Only the first is kept as read back.
#[test]
fn book_b4b4a_e11_the_host_tells_a_row_read_back_from_one_that_confirmed_nothing() {
    for reads_back in [true, false] {
        let mut parts = if reads_back {
            let mut parts = policy_package_parts("neutral.book.reads_back", true, None);
            parts.task["resource_readings"][0]["page_id"] = json!("done");
            parts.task["resource_adjustments"] =
                json!([{"id": "by_leave", "fact_key": KEY_A, "operation_id": "leave"}]);
            parts
        } else {
            let booked = booking(&json!({"operation_id": "leave"}), &["done", "stopped"]);
            policy_package_parts("neutral.book.counts", true, Some(booked))
        };
        may_stop(&mut parts);
        let package = written_policy_package(parts);
        let bench = ChainBench::switched(&chain(false, &[]), vec![(HEAD, package)], true);
        shows_after(&bench, 1, if reads_back { DONE } else { STOP });
        bench.read(100);
        let ran = bench.run(HEAD, 45);
        let row = bench.row();
        let expected = in_force(
            &latest_of_a(&bench.host),
            45,
            row.base_observed_at_unix_ms,
            0,
            0,
            1,
            (ran.run.as_str(), ran.run.as_str()),
            row.as_of_unix_ms,
        );
        assert_eq!(row, expected, "read back: {reads_back}");

        let (kept, catalog) = kept_of(&bench);
        let content = kept.contents.keys().flatten().next().cloned();
        assert!(content.is_some(), "its content is known: {kept:?}");
        let expected = RowContents {
            first_run: Some(ran.run.clone()),
            last_run: Some(ran.run),
            contents: BTreeMap::from([(content.clone(), None)]),
            read_back: content.filter(|_| reads_back),
            max_runs: (!reads_back).then_some(8),
            catalog_hash: catalog,
            ..RowContents::default()
        };
        assert_eq!(kept, expected, "read back: {reads_back}");
        bench.close();
    }
}
