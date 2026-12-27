// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 BOOK-B4b-1 (the coordinator's rulings of 12-26 on B4b; `contracts/resource-readings.md`,
// "Bookings" and "Reconciliation"): what makes a book good enough to spend by later, on the booking
// side alone. Nothing here changes what an evaluation, an admission or a view reads.
//
// - The plan of a run's end: which bookings count the turns of a run told to make several, and
//   `turns_uncounted` where one does not; which packages a real reading proves for a key and which it
//   takes back.
// - End to end: a run told three turns that sets them on one page is never booked as one, while a
//   loop's rounds are booked each, and only by a booking of its operations; a catalog put in force
//   while a run goes on hides no key of the run's task; a direct run's own readings prove its package,
//   take it back and prove it again, and a start knows none. Fix round 1: a run whose select goes by a
//   variable is never booked, told one turn as it was; a write of the book the store refused proves
//   nothing and still takes back.
//
// The keys, the runs and the events are made up. Nothing sleeps and nothing here reads a clock: the
// Runtime clock is a manual one.

use super::gate_411_b8::selections;
use super::gate_506_loop::{
    POLICY_GAME, POLICY_PROCEDURE, POLICY_SERVER, POLICY_TASK, listed_read, policy_catalog,
};
use super::gate_522_book_b2::{
    KEY_A, NOW_MS, START_MS, admitted_key_a_run, base, book_of, event_text, in_force,
    key_a_catalog, key_a_manifest, policy_package, policy_reading, run, spent, stopped,
    stored_book, succeeded, warnings_of, write_rows,
};
use super::gate_522_book_b3::{READ_AT, ReadBench, key_a_catalog_with, reader};
use super::*;
use crate::book_proof::BookProofs;
use crate::host::ContainedTaskCheckpointPoint;
use crate::resource_booking::{
    BookBase, BookRule, CountedTurns, RunBooking, RunPlan, book_run, told_one_turn,
};
use actingcommand_contract::{
    ResourceBook, ResourceBookEndReason, ResourceBookRow, ResourceBookState,
    ResourceBookingDeclaration,
};
use actingcommand_execution_kernel::{PackageTurns, TurnUse};
use actingcommand_policy::{PolicyCode, PolicyEvaluation};
use serde_json::{Value, json};

const UNWRITTEN: &str = "resource_book_unwritten";

// ---- The plan of a run's end. ----

// A booking of a loss of 30 of `resource.neutral_a` a run.
fn spent_per_run() -> ResourceBookingDeclaration {
    serde_json::from_value(json!({
        "id": "spent", "fact_key": KEY_A, "direction": "consume", "amount": 30, "per": "run",
        "on_outcomes": ["done"], "max_runs": 8
    }))
    .expect("booking")
}

// A row in force on the reading `event-a` of 500, after one run that lost 30 of it.
fn live() -> ResourceBookRow {
    in_force(
        "event-a",
        500,
        START_MS + 10,
        0,
        30,
        1,
        ("run-1", "run-1"),
        NOW_MS - 100,
    )
}

// `package`, told to make one turn or several, as a run's end counts it.
fn counted(package: TurnUse, told_elsewhere: bool, one_turn: bool) -> CountedTurns {
    CountedTurns::of(
        &PackageTurns {
            turns: package,
            told_elsewhere,
            repeats: false,
        },
        one_turn,
    )
}

// The same of a package that caps one of its operations by a constant above 1, nothing told elsewhere.
fn repeating(package: TurnUse, one_turn: bool) -> CountedTurns {
    CountedTurns::of(
        &PackageTurns {
            turns: package,
            told_elsewhere: false,
            repeats: true,
        },
        one_turn,
    )
}

fn one_by_one(operation: &str) -> TurnUse {
    TurnUse::OneByOne {
        operations: BTreeSet::from([operation.to_owned()]),
    }
}

// Question 5's table, a run that confirmed `confirm` three times and spends by a booking counted on it
// (90) or by one of the run (30). A package that takes no number, and one told to make one turn that
// takes it from nowhere else, books both. Told several, one that makes them one after another books
// what `confirm` counts where `confirm` is an operation each turn finishes, and nothing else; one that
// sets them on one page books nothing. One whose number is told elsewhere is read as told several.
// Fix round 1: one that may do an operation again, up to a constant cap, books what is counted on an
// operation, whichever it is, and never a booking of the run. What is not booked ends the row
// `turns_uncounted`, its sums kept; a failure ends it as before, and without a row nothing is written
// and none opens. The run's own reading before it turned anything is kept from opening a row, and says
// so too.
#[test]
fn book_b4b1_p1_a_run_told_its_turns_books_only_what_counts_them() {
    let run_cap = |cap: i64| vec![("run_cap".to_owned(), ContractFactValue::Integer(cap))];
    let bounded = |told: bool| vec![("spend_bounded".to_owned(), ContractFactValue::Boolean(told))];
    for (case, schedule, one) in [
        ("told nothing", Vec::new(), true),
        ("one", run_cap(1), true),
        ("three", run_cap(3), false),
        ("none", run_cap(0), false),
        ("bounded", bounded(true), true),
        ("nothing bounds it", bounded(false), false),
    ] {
        assert_eq!(told_one_turn(&schedule), one, "{case}");
    }

    let bases = [(KEY_A, base("event-a", 500, START_MS + 10))];
    let confirmed = [NOW_MS - 30, NOW_MS - 20, NOW_MS - 10];
    let by_confirm = || one_by_one("confirm");
    for (case, turns, per_turn, per_run) in [
        (
            "no number, told several",
            counted(TurnUse::OneRun, false, false),
            true,
            true,
        ),
        (
            "one by one, told one",
            counted(by_confirm(), false, true),
            true,
            true,
        ),
        (
            "one by one, told several",
            counted(by_confirm(), false, false),
            true,
            false,
        ),
        (
            "one by one of another operation",
            counted(one_by_one("other"), false, false),
            false,
            false,
        ),
        (
            "one by one, a number told elsewhere",
            counted(by_confirm(), true, true),
            true,
            false,
        ),
        (
            "on one page, told one",
            counted(TurnUse::OnOnePage, false, true),
            true,
            true,
        ),
        (
            "on one page, told several",
            counted(TurnUse::OnOnePage, false, false),
            false,
            false,
        ),
        (
            "on one page, a number told elsewhere",
            counted(TurnUse::OnOnePage, true, true),
            false,
            false,
        ),
        (
            "a constant cap, told one",
            repeating(TurnUse::OneRun, true),
            true,
            false,
        ),
        (
            "a constant cap, told several",
            repeating(TurnUse::OneRun, false),
            true,
            false,
        ),
        (
            "a constant cap beside another operation's, told one",
            repeating(one_by_one("other"), true),
            true,
            false,
        ),
    ] {
        for (booking, books, losses) in [(spent(8), per_turn, 120), (spent_per_run(), per_run, 60)]
        {
            let mut ending = run("run-2", Some("done"), vec![booking], &confirmed);
            ending.turns = turns.clone();
            let mut book = book_of(&[(KEY_A, live())]);
            let planned = plan_of(&mut book, &ending, &bases);
            assert!(planned.write.is_some(), "{case}, {losses}");
            let expected = if books {
                in_force(
                    "event-a",
                    500,
                    START_MS + 10,
                    0,
                    losses,
                    2,
                    ("run-1", "run-2"),
                    NOW_MS,
                )
            } else {
                stopped(
                    &live(),
                    ResourceBookState::Ended,
                    ResourceBookEndReason::TurnsUncounted,
                    Some("run-2"),
                )
            };
            assert_eq!(book.row(KEY_A), Some(&expected), "{case}, {losses}");
        }
    }

    let uncounted = |outcome: Option<&str>| {
        let mut ending = run("run-2", outcome, vec![spent(8)], &confirmed);
        ending.turns = CountedTurns::Unknown;
        ending
    };
    let mut book = book_of(&[(KEY_A, live())]);
    plan_of(&mut book, &uncounted(None), &bases);
    assert_eq!(
        book.row(KEY_A).and_then(|row| row.end.clone()),
        stopped(
            &live(),
            ResourceBookState::Ended,
            ResourceBookEndReason::RunUnbooked,
            Some("run-2")
        )
        .end,
        "a failure"
    );
    let mut book = ResourceBook::default();
    assert_eq!(
        plan_of(&mut book, &uncounted(Some("done")), &bases),
        RunPlan::default()
    );
    assert!(book.is_empty(), "no row opens");

    let mut own = reader("run-2", "event-0", "event-own", 500, None);
    own.bookings = vec![spent(8)];
    own.confirmations = vec![(READ_AT + 5, "confirm".to_owned())];
    own.turns = CountedTurns::Unknown;
    plan_of(&mut book, &own, &[(KEY_A, base("event-own", 500, READ_AT))]);
    assert_eq!(
        book.row(KEY_A),
        Some(&stopped(
            &in_force("event-own", 500, READ_AT, 0, 0, 0, ("", ""), NOW_MS),
            ResourceBookState::Ended,
            ResourceBookEndReason::TurnsUncounted,
            Some("run-2")
        )),
        "the run's own reading"
    );
}

// A run's end on `book` with `bases`, at `NOW_MS`, whole.
fn plan_of(book: &mut ResourceBook, run: &RunBooking, bases: &[(&str, BookBase)]) -> RunPlan {
    let bases = bases
        .iter()
        .map(|(fact_key, base)| ((*fact_key).to_owned(), base.clone()))
        .collect();
    book_run(book, run, &bases, NOW_MS, false)
}

const ALIAS: &str = "neutral.instance";

/// One instance's book and which packages' bookings are proved on it, a run's end at a time.
#[derive(Default)]
struct Ends {
    book: ResourceBook,
    proofs: BookProofs,
}

impl Ends {
    // The end of `run`, of the package content `content`, the key's record then `event`, a reading of
    // `value` at `at`; `refused` when the store refuses its write.
    fn end(&mut self, content: &str, run: &RunBooking, on: (&str, i64, u64), refused: bool) {
        let (event, value, at) = on;
        let mut book = self.book.clone();
        let plan = plan_of(&mut book, run, &[(KEY_A, base(event, value, at))]);
        if !refused {
            self.book = book;
        }
        self.proofs.note(ALIAS, Some(content), &plan.proof, refused);
    }

    // A run of `content` on the record `on` that spends 30 `times` times.
    fn spends(&mut self, content: &str, run_id: &str, on: (&str, i64, u64), times: usize) {
        let spending = run(
            run_id,
            Some("done"),
            vec![spent(8)],
            &vec![NOW_MS - 1; times],
        );
        self.end(content, &spending, on, false);
    }

    // A recognition maintenance package's run that reads `value` as `event` in place of `replaced`,
    // compared by `rule`, not at all without one.
    fn reads(&mut self, replaced: &str, event: &str, value: i64, rule: Option<BookRule>) {
        let reading = reader(&format!("run-of-{event}"), replaced, event, value, rule);
        self.end("content-reader", &reading, (event, value, READ_AT), false);
    }

    fn proved(&self) -> Vec<String> {
        self.proofs.proved(ALIAS, KEY_A)
    }
}

// Question 4. A package's bookings of a key are proved on an instance once a real reading matched a
// row it booked a change on, and only then: not when nothing was compared, when the reading drifted,
// or for a run on the row that booked none. Another content proves itself by its own bookings. A
// drift takes back the packages on the row, and every one where this memory did not see who booked on
// it, but not one that booked on no such row. A run's own changes before its reading prove its own
// package, and nothing is compared, so nothing proved, when it cannot count them. A write the store
// refused proves nothing and still takes back. A new memory, as a start's, knows none.
#[test]
fn book_b4b1_p3_only_a_matched_reading_proves_a_package() {
    let exact = Some(BookRule::Exact);
    let first = ("event-a", 100, START_MS + 10);
    for (case, value, rule, times) in [
        ("not compared", 70, None, 1),
        ("drifted", 60, exact, 1),
        ("no change booked", 100, exact, 0),
    ] {
        let mut ends = Ends::default();
        ends.spends("content-1", "run-1", first, times);
        ends.reads("event-a", "event-r", value, rule);
        assert!(ends.proved().is_empty(), "{case}");
    }

    let mut ends = Ends::default();
    ends.spends("content-1", "run-1", first, 1);
    ends.spends("content-0", "run-2", first, 0);
    assert!(ends.proved().is_empty(), "booked and not read");
    ends.reads("event-a", "event-r", 70, exact);
    assert_eq!(ends.proved(), ["content-1"], "matched");
    assert!(ends.proofs.proves(ALIAS, KEY_A, "content-1"));
    assert!(!ends.proofs.proves("neutral.other", KEY_A, "content-1"));
    assert!(!ends.proofs.proves(ALIAS, "resource.neutral_c", "content-1"));

    ends.spends("content-2", "run-3", ("event-r", 70, READ_AT), 1);
    assert_eq!(ends.proved(), ["content-1"], "another content, not read");
    ends.reads("event-r", "event-s", 40, exact);
    assert_eq!(ends.proved(), ["content-1", "content-2"]);
    ends.spends("content-2", "run-4", ("event-s", 40, READ_AT), 1);
    ends.reads("event-s", "event-t", 8, exact);
    assert_eq!(ends.proved(), ["content-1"], "taken back from the row's");

    // A row this memory saw no run book on.
    ends.book = book_of(&[(
        KEY_A,
        in_force(
            "event-u",
            100,
            START_MS + 10,
            0,
            30,
            1,
            ("run-9", "run-9"),
            NOW_MS - 100,
        ),
    )]);
    ends.reads("event-u", "event-v", 60, exact);
    assert!(ends.proved().is_empty(), "every one taken back");

    // The run's own change of 30 before its reading, with the 30 the row holds.
    let own = |turns: CountedTurns| {
        let mut own = reader("run-2", "event-a", "event-own", 40, exact);
        own.bookings = vec![spent(8)];
        own.confirmations = vec![(READ_AT - 5, "confirm".to_owned())];
        own.turns = turns;
        own
    };
    for (turns, proved) in [
        (CountedTurns::Every, vec!["content-1", "content-2"]),
        (CountedTurns::Unknown, Vec::new()),
    ] {
        let mut ends = Ends::default();
        ends.spends("content-1", "run-1", first, 1);
        ends.end(
            "content-2",
            &own(turns.clone()),
            ("event-own", 40, READ_AT),
            false,
        );
        assert_eq!(ends.proved(), proved, "{turns:?}");
    }

    let mut ends = Ends::default();
    ends.spends("content-1", "run-1", first, 1);
    let matching = reader("run-2", "event-a", "event-r", 70, exact);
    ends.end("content-reader", &matching, ("event-r", 70, READ_AT), true);
    assert!(ends.proved().is_empty(), "a match whose write was refused");
    ends.end("content-reader", &matching, ("event-r", 70, READ_AT), false);
    assert_eq!(ends.proved(), ["content-1"]);
    let drifting = reader("run-3", "event-a", "event-r", 60, exact);
    ends.end("content-reader", &drifting, ("event-r", 60, READ_AT), true);
    assert!(ends.proved().is_empty(), "a drift whose write was refused");
    assert!(BookProofs::default().proved(ALIAS, KEY_A).is_empty());
}

// ---- End to end. ----

/// What the fake device shows after a number of inputs: the pixels it changes of its own frame.
type Screens = fn(usize) -> Vec<(usize, [u8; 3])>;

// A `linear_steps` package of the policy instance's game over `shop` (red), `reward` (blue) and `done`
// (white), its `operations` from `shop` to `done`, with `linear_loop` as its loop where given, that
// spends 10 of `resource.neutral_a` `per` on `done`.
fn told_package(operations: Value, linear_loop: Option<Value>, per: Value) -> Vec<u8> {
    package_of(operations, linear_loop, per, None)
}

// [`told_package`], and with `chooses` the policy of its select step over the layout `times`, the
// variable it may read, `times`, a name, `x1` or by default `x6`.
fn package_of(
    operations: Value,
    linear_loop: Option<Value>,
    per: Value,
    chooses: Option<Value>,
) -> Vec<u8> {
    let space = json!({"width": 2, "height": 1});
    let max_steps = operations.as_array().map_or(0, Vec::len);
    let mut control = json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": "neutral.book.told",
        "execution_mode": "linear_steps",
        "game": POLICY_GAME,
        "server": POLICY_SERVER,
        "resolution": space,
        "entry_task_id": "task",
        "capture_interval_ms": 1,
        "step_timeout_ms": 2_000,
        "timeout_ms": 20_000,
        "max_steps": max_steps
    });
    let mut task = json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": POLICY_GAME,
        "server_scope": [POLICY_SERVER],
        "coordinate_space": space,
        "entry_page": "shop",
        "target_page": "done",
        "max_steps": max_steps,
        "operations": operations,
        "scheduling_outcome": {"mappings": [
            {"outcome_key": "done", "effect": "no_designated_effect", "terminal_pages": ["done"]}
        ]},
        "resource_bookings": [
            {"id": "spent", "fact_key": KEY_A, "direction": "consume", "amount": 10, "per": per,
             "on_outcomes": ["done"], "max_runs": 8}
        ]
    });
    if let Some(declared) = linear_loop {
        task["loop"] = declared;
    }
    let color = |id: &str, x: u32, expected: [u8; 3]| {
        json!({"type": "color", "id": id,
               "region": {"x": x, "y": 0, "width": 1, "height": 1}, "expected": expected})
    };
    let mut pack = json!({
        "schema_version": "0.7",
        "game": POLICY_GAME,
        "server": POLICY_SERVER,
        "coordinate_space": space,
        "defaults": {"color_max_distance": 0.0},
        "targets": [
            color("page/shop", 0, [255, 0, 0]),
            color("page/reward", 0, [0, 0, 255]),
            color("page/done", 0, [255, 255, 255]),
            color("mark/can_buy", 1, [0, 255, 0]),
            color("mark/none", 1, [0, 0, 255])
        ]
    });
    let page = |id: &str| {
        json!({"id": format!("{POLICY_GAME}/{id}"), "required": [format!("page/{id}")],
               "optional": [], "forbidden": []})
    };
    let pages = json!({
        "schema_version": "0.3",
        "pages": [page("shop"), page("reward"), page("done")]
    });
    if chooses.is_some() {
        control["variables"] = json!([
            {"name": "times", "type": "choice", "title": {"en": "Times"},
             "options": [{"value": "x1", "title": {"en": "Once"}},
                         {"value": "x6", "title": {"en": "Six times"}}],
             "default": "x6"}
        ]);
        task["candidate_layouts"] = json!([times_layout()]);
        pack["candidate_layouts"] = json!([times_layout()]);
    }
    let policy = chooses.map(|policy| {
        (
            "resources/operations/task/policies/select.json".to_owned(),
            policy,
        )
    });
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, value) in [
        ("control.json".to_owned(), control),
        (
            "resources/manifest.json".to_owned(),
            json!({"schema_version": "0.3", "entry_task_id": "task"}),
        ),
        ("resources/operations/task/task.json".to_owned(), task),
        (
            format!("resources/recognition/{POLICY_GAME}.{POLICY_SERVER}.pack.json"),
            pack,
        ),
        (
            format!("resources/recognition/{POLICY_GAME}.{POLICY_SERVER}.pages.json"),
            pages,
        ),
    ]
    .into_iter()
    .chain(policy)
    {
        zip.start_file(name, options).expect("package entry");
        zip.write_all(&serde_json::to_vec(&value).expect("package JSON"))
            .expect("package content");
    }
    zip.finish().expect("finish package").into_inner()
}

// A trusted tap `id` at the second pixel, from `from` to `to`.
fn tap(id: &str, from: &str, to: &str) -> Value {
    json!({"id": id, "from": from, "to": to,
           "click": {"kind": "point", "x": 1, "y": 0},
           "unguarded_trusted_coordinate": true,
           "expect_after": {"page_id": to, "timeout_ms": 1_000}})
}

// Two choices on `shop` as fixed slots, how many at once: the first pixel, whose `one` passes, and the
// second, whose does not.
fn times_layout() -> Value {
    let slot = |x: u32, target: &str| {
        json!({"rect": {"x": x, "y": 0, "width": 1, "height": 1},
               "click": {"x": x, "y": 0, "width": 1, "height": 1},
               "targets": {"one": target}})
    };
    json!({
        "id": "times", "page_id": format!("{POLICY_GAME}/shop"), "kind": "fixed_slots",
        "features": [{"name": "one", "value": "passed"}],
        "slots": [slot(0, "mark/can_buy"), slot(1, "mark/none")]
    })
}

// A policy over [`times_layout`] that reads `facts` and takes the one choice `predicate` holds for.
fn times_policy(facts: Value, predicate: Value) -> Value {
    json!({
        "schema_version": "actingcommand.selection-policy.v1",
        "policy_id": "times",
        "applies_to": {
            "candidate_layout_id": "times",
            "outcome_keys": {"selected": "times_selected", "empty": "times_empty",
                             "insufficient": "times_insufficient",
                             "ambiguous": "times_ambiguous", "unknown": "times_unknown"}
        },
        "fields": [{"name": "one", "value_type": {"type": "boolean"}}],
        "facts": facts,
        "gates": [{"gate_id": "times", "predicate": predicate,
                   "on_unknown": {"kind": "abort_evaluation"}}],
        "scoring": [],
        "selection": {"mode": "exactly_one", "required_count": 1},
        "tie_break": [{"kind": "candidate_id", "direction": "lowest_first"}]
    })
}

// Whether a choice of [`times_layout`] is the first (`one`) or the second.
fn is_one(one: bool) -> Value {
    json!({"kind": "boolean_equals", "value": {"source": "field", "field": "one"}, "expected": one})
}

// The host on the policy instance whose catalog task, which produces the pool read from
// `resource.neutral_a` (`key_a_catalog`), runs the package at `package` on the device `state`. The key
// was read at 100 and one run booked a loss of 30 since: with that row.
fn key_a_host(
    root: &TempDir,
    package: &Path,
    instance: InstanceId,
    state: &Arc<FakeState>,
) -> (RuntimeHost, ResourceBookRow) {
    let host = RuntimeHost::start(
        config(root)
            .with_runtime_clock(Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0)))
            .with_procedure_manifest(key_a_manifest(package)),
        Arc::new(
            FakeProvider::one(POLICY_INSTANCE_ALIAS, instance, Arc::clone(state))
                .fixture_simulation(),
        ),
    )
    .expect("runtime host");
    host.activate_policy_catalog(&key_a_catalog())
        .expect("the fixture catalog");
    let event = host
        .publish_fact(policy_reading(KEY_A, 100, POLICY_NOW_UNIX_MS))
        .expect("the reading of a");
    let live = in_force(
        &event_text(&event),
        100,
        POLICY_NOW_UNIX_MS,
        0,
        30,
        1,
        ("run-1", "run-1"),
        POLICY_NOW_UNIX_MS,
    );
    write_rows(
        &host,
        POLICY_INSTANCE_ALIAS,
        "run-1",
        &[(KEY_A, live.clone())],
    );
    (host, live)
}

// One run of `package` as the scheduler runs it, its dispatch told `run_cap` 3 by its evaluation
// (`gate_506_loop`'s capped task and its pool's list), the device showing what `screens` gives after
// each number of inputs. `resource.neutral_a` was read at 100 before, 10 of it booked by one run: its
// row before the run and after it, and the device's inputs.
fn run_told_three(package: &[u8], screens: Screens) -> (ResourceBookRow, ResourceBookRow, usize) {
    let root = TempDir::new().expect("tempdir");
    let path = root.path().join("told.zip");
    fs::write(&path, package).expect("write the package");
    let state = Arc::new(FakeState::default());
    *state.pixel_script.lock().expect("pixel script") =
        Some(Arc::new(move |_: usize, inputs: usize| screens(inputs)));
    let manifest = ProcedureManifest::new([ProcedureBinding::new(
        POLICY_PROCEDURE,
        "operation.observe",
        vec!["after_observation".to_owned()],
    )
    .expect("procedure binding")
    .with_package_path(path.to_string_lossy())])
    .expect("procedure manifest");
    let host = RuntimeHost::start(
        config(&root)
            .with_runtime_clock(Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0)))
            .with_procedure_manifest(manifest),
        Arc::new(
            FakeProvider::one(POLICY_INSTANCE_ALIAS, instance_id(), Arc::clone(&state))
                .fixture_simulation(),
        ),
    )
    .expect("runtime host");
    host.activate_policy_catalog(&policy_catalog(true))
        .expect("activate the catalog");
    let event = host
        .publish_fact(policy_reading(KEY_A, 100, POLICY_NOW_UNIX_MS))
        .expect("the reading of a");
    let before = in_force(
        &event_text(&event),
        100,
        POLICY_NOW_UNIX_MS,
        0,
        10,
        1,
        ("run-1", "run-1"),
        POLICY_NOW_UNIX_MS,
    );
    write_rows(
        &host,
        POLICY_INSTANCE_ALIAS,
        "run-1",
        &[(KEY_A, before.clone())],
    );

    let mut facts = policy_facts();
    facts.outcomes.clear();
    let mut resources = policy_resources();
    resources.pools.clear();
    let sampled = || {
        host.capacity_sampler_for_test().expect("capacity owner")().expect("capacity sample");
    };
    let evaluate = || -> PolicyEvaluation {
        host.evaluate_policy_cycle_with_test_inputs(
            &facts,
            &resources,
            EvaluationTime {
                unix_ms: POLICY_NOW_UNIX_MS,
                monotonic_ms: POLICY_NOW_UNIX_MS,
            },
            7,
            PolicyTrigger::Recovery,
        )
        .expect("evaluate the policy")
        .evaluation
        .expect("a full evaluation")
    };
    sampled();
    evaluate();
    host.publish_list_reading_for_test(listed_read())
        .expect("the pool's list");
    sampled();
    let evaluation = evaluate();
    let intent = evaluation
        .dispatch_intents
        .iter()
        .find(|intent| intent.task_id == POLICY_TASK)
        .unwrap_or_else(|| panic!("a dispatch of {POLICY_TASK}: {evaluation:#?}"))
        .clone();
    let chain = evaluation
        .reason_chains
        .iter()
        .find(|chain| chain.id == intent.reason_chain_id)
        .expect("the intent's reason chain")
        .clone();
    let told = chain
        .reasons
        .iter()
        .find(|reason| reason.outcome.is(PolicyCode::PolicyDispatchParameters))
        .and_then(|reason| reason.outcome.value("run_cap"));
    assert_eq!(told, Some(&json!(3)), "told three turns: {chain:?}");
    sampled();
    record_policy_approval(&host, &intent);
    let request = ContainedTaskRequest::new(path.to_string_lossy().into_owned())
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
    let after = stored_book(&host, POLICY_INSTANCE_ALIAS)
        .row(KEY_A)
        .cloned()
        .expect("the row of a");
    assert!(warnings_of(&host, UNWRITTEN).is_empty());
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
    (before, after, state.input_count.load(Ordering::Acquire))
}

// The device of the package that sets its turns on `reward`: `open`, two presses, `confirm`.
fn on_one_page(inputs: usize) -> Vec<(usize, [u8; 3])> {
    match inputs {
        0 => Vec::new(),
        1..=3 => vec![(0, [0, 0, 255])],
        _ => vec![(0, [255, 255, 255])],
    }
}

// The device of the package that loops three rounds, `buy` then `close`, and leaves.
fn round_after_round(inputs: usize) -> Vec<(usize, [u8; 3])> {
    match inputs {
        7.. => vec![(0, [255, 255, 255])],
        _ if inputs % 2 == 1 => vec![(0, [0, 0, 255])],
        _ => Vec::new(),
    }
}

// Through the host's own path of a scheduled run told `run_cap` 3. A package that presses "+" twice on
// one page and confirms once spent three turns: its booking of the confirmation is never one turn, and
// the row ends `turns_uncounted` by the run, its sums as they were. A loop's three rounds are booked
// each by a booking of `buy` (30), and a booking of the run ends the row the same way.
#[test]
fn book_b4b1_e1_turns_set_on_one_page_are_never_booked_as_one() {
    let mut plus = tap("plus", "reward", "reward");
    plus["presses"] = json!({"fact_key": "session.dispatch.schedule.run_cap", "minus": 1});
    let page = json!([
        tap("open", "shop", "reward"),
        plus,
        tap("confirm", "reward", "done")
    ]);
    let rounds = json!([
        tap("buy", "shop", "reward"),
        tap("close", "reward", "shop"),
        tap("leave", "shop", "done")
    ]);
    let looped = json!({"first": "buy", "last": "close", "rounds": {"at_most": 4},
                        "round_ms": 1_000, "continue": {"present": "mark/can_buy"}});
    let confirmed = json!({"operation_id": "confirm"});
    let bought = json!({"operation_id": "buy"});

    let packages: [(&str, Vec<u8>, Screens, usize); 2] = [
        (
            "on one page",
            told_package(page, None, confirmed),
            on_one_page,
            4,
        ),
        (
            "a loop, booked a run",
            told_package(rounds.clone(), Some(looped.clone()), json!("run")),
            round_after_round,
            7,
        ),
    ];
    for (case, package, screens, taps) in packages {
        let (before, after, inputs) = run_told_three(&package, screens);
        assert_eq!(inputs, taps, "{case}: three turns");
        let by = after
            .end
            .as_ref()
            .and_then(|end| end.by.clone())
            .unwrap_or_else(|| panic!("{case}: the run that ended the row: {after:?}"));
        assert!(by.starts_with("run_"), "{case}: {by}");
        assert_eq!(
            after,
            stopped(
                &before,
                ResourceBookState::Ended,
                ResourceBookEndReason::TurnsUncounted,
                Some(by.as_str())
            ),
            "{case}"
        );
    }

    let (_, after, inputs) = run_told_three(
        &told_package(rounds, Some(looped), bought),
        round_after_round,
    );
    assert_eq!(inputs, 7);
    assert_eq!(
        (after.state, after.losses, after.value, after.runs),
        (ResourceBookState::InForce, 40, 60, 2),
        "each round booked"
    );
}

// Fix round 1, through the host's own path of a scheduled run its dispatch tells one turn (no
// `run_cap`): `pick` chooses how many at once on `shop`, and `confirm` confirms them once, which the
// package books at 10. Where `pick` goes by the package's variable `times`, a name whose value here is
// `x6`, how many `confirm` stands for is not known: nothing is booked and the row ends
// `turns_uncounted` by the run, its sums kept. Where its policy writes the same choice down, every run
// confirms the same and is booked.
#[test]
fn book_b4b1_e3_a_run_that_chooses_by_a_variable_is_never_booked_as_one() {
    let times = "session.dispatch.parameter.times";
    let chosen = |value: &str, one: bool| {
        json!({"kind": "all", "of": [
            {"kind": "string_in", "value": {"source": "fact", "fact_key": times},
             "allowed": [value]},
            is_one(one)
        ]})
    };
    let by_variable = times_policy(
        json!([{"fact_key": times,
                "value_type": {"type": "enum_string", "allowed": ["x1", "x6"]},
                "max_age_ms": 60_000, "minimum_confidence_milli": 900}]),
        json!({"kind": "any", "of": [chosen("x1", true), chosen("x6", false)]}),
    );
    let written_down = times_policy(json!([]), is_one(false));
    let operations = json!([
        {"id": "pick", "from": "shop", "to": "reward",
         "expect_after": {"page_id": "reward", "timeout_ms": 1_000},
         "guard": {"page_id": "shop", "target_id": "page/shop",
                   "expected_rect": {"x": 0, "y": 0, "width": 1, "height": 1},
                   "color_probe": "page/shop"},
         "select": {"layout_id": "times", "policy": {"path": "policies/select.json"}}},
        tap("confirm", "reward", "done")
    ]);

    for (case, policy, booked) in [
        ("by the variable", by_variable, false),
        ("written down", written_down, true),
    ] {
        let root = TempDir::new().expect("tempdir");
        let package = root.path().join("times.zip");
        let confirmed = json!({"operation_id": "confirm"});
        fs::write(
            &package,
            package_of(operations.clone(), None, confirmed, Some(policy)),
        )
        .expect("write the package");
        let state = Arc::new(FakeState::default());
        *state.pixel_script.lock().expect("pixel script") = Some(Arc::new(
            |_capture: usize, inputs: usize| -> Vec<(usize, [u8; 3])> {
                match inputs {
                    0 => Vec::new(),
                    1 => vec![(0, [0, 0, 255])],
                    _ => vec![(0, [255, 255, 255])],
                }
            },
        ));
        let (host, before) = key_a_host(&root, &package, instance_id(), &state);
        let (context, request) = admitted_key_a_run(&host, &package);
        let receipt = host
            .run_scheduled_contained_task(&context, &request)
            .expect("the scheduled run");
        assert_eq!(
            receipt.state(),
            RuntimeReceiptState::Completed,
            "{case}: {receipt:?}"
        );
        let picks = selections(
            &host,
            EventQuery {
                run_id: Some(context.run_id()),
                ..EventQuery::default()
            },
        );
        host.complete_scheduled_policy_run(&context, &receipt)
            .expect("the run settles");
        let [pick] = picks.as_slice() else {
            panic!("{case}: one select record: {picks:?}");
        };
        assert_eq!(pick.selected, ["times#01"], "{case}: the second");
        assert_eq!(state.input_count.load(Ordering::Acquire), 2, "{case}");

        let after = stored_book(&host, POLICY_INSTANCE_ALIAS)
            .row(KEY_A)
            .cloned()
            .expect("the row of a");
        if booked {
            assert_eq!(
                (after.state, after.losses, after.value, after.runs),
                (ResourceBookState::InForce, 40, 60, 2),
                "{case}"
            );
            // Workflow #522 BOOK-B4b-4a: booked, and that its package chooses is kept with the row.
            let kept = host
                .book_row_contents_for_test(POLICY_INSTANCE_ALIAS, KEY_A)
                .expect("the proofs");
            assert!(
                kept.as_ref().is_some_and(|row| row.chooses),
                "{case}: {kept:?}"
            );
        } else {
            let by = after.end.as_ref().and_then(|end| end.by.clone());
            assert!(
                by.as_ref().is_some_and(|by| by.starts_with("run_")),
                "{case}: {after:?}"
            );
            assert_eq!(
                after,
                stopped(
                    &before,
                    ResourceBookState::Ended,
                    ResourceBookEndReason::TurnsUncounted,
                    by.as_deref()
                ),
                "{case}"
            );
        }
        assert!(warnings_of(&host, UNWRITTEN).is_empty(), "{case}");
        assert!(host.fatal_error().expect("runtime health").is_none());
        host.close().expect("close the host");
    }
}

// A catalog that no longer holds the run's task is put in force while the run goes on, just before its
// terminal: the key the task produces, by the catalog the dispatch was judged by, still ends its row
// (`run_unbooked`, by the run), the package booking nothing.
#[test]
fn book_b4b1_p2_a_run_whose_task_left_the_catalog_stops_its_keys() {
    let root = TempDir::new().expect("tempdir");
    let package = root.path().join("scheduled.zip");
    fs::write(
        &package,
        policy_package("neutral.booking.swapped", false, false),
    )
    .expect("write the package");
    let state = Arc::new(FakeState::default());
    *state.pixel_script.lock().expect("pixel script") = Some(Arc::new(
        |_capture: usize, inputs: usize| -> Vec<(usize, [u8; 3])> {
            let home = inputs == 0;
            vec![(0, if home { [255, 0, 0] } else { [255, 255, 255] })]
        },
    ));
    let instance = instance_id();
    let (host, live) = key_a_host(&root, &package, instance, &state);
    let host = Arc::new(host);
    let (context, request) = admitted_key_a_run(&host, &package);

    let mut next = key_a_catalog();
    for source in [
        &mut next.tasks,
        &mut next.pools,
        &mut next.activity,
        &mut next.timeline,
    ] {
        let mut document: Value = serde_json::from_slice(&source.bytes).expect("fixture document");
        document["catalog"]["catalog_version"] = json!(2);
        if let Some(tasks) = document.get_mut("tasks") {
            tasks[0]["id"] = json!("fixture.observe-next");
        }
        source.bytes = serde_json::to_vec_pretty(&document).expect("fixture bytes");
    }
    let swapping = Arc::clone(&host);
    let swapped = host
        .run_at_leased_checkpoint_for_test(
            ContainedTaskCheckpointPoint::BeforeTerminalAppend,
            instance,
            context.lease_token().lease_id(),
            move |_| {
                swapping
                    .activate_policy_catalog(&next)
                    .expect("another catalog while the run goes on");
            },
        )
        .expect("arm the change of the catalog");
    let receipt = host
        .run_scheduled_contained_task(&context, &request)
        .expect("the scheduled run");
    assert_eq!(swapped.consumed(), 1, "the catalog changed under the run");
    host.complete_scheduled_policy_run(&context, &receipt)
        .expect("the run settles");

    let row = stored_book(&host, POLICY_INSTANCE_ALIAS)
        .row(KEY_A)
        .cloned()
        .expect("the row of a");
    let by = row.end.as_ref().and_then(|end| end.by.clone());
    assert!(
        by.as_ref().is_some_and(|by| by.starts_with("run_")),
        "{row:?}"
    );
    assert_eq!(
        row,
        stopped(
            &live,
            ResourceBookState::Ended,
            ResourceBookEndReason::RunUnbooked,
            by.as_deref()
        )
    );
    assert!(warnings_of(&host, UNWRITTEN).is_empty());
    assert!(host.fatal_error().expect("runtime health").is_none());
    let Ok(host) = Arc::try_unwrap(host) else {
        panic!("the host is still shared")
    };
    host.close().expect("close the host");
}

// Direct runs of a package that reads `resource.neutral_a` and gains 5 of it a run, on the policy
// instance: its bookings are proved by its next reading that matches (105 where 105 is booked), and
// not before; a reading that drifts (90 where 110 is booked) takes that back; and the next that matches
// proves them again, the same content. Another start of the Runtime knows none.
#[test]
fn book_b4b1_e2_a_package_is_proved_by_its_own_readings_until_one_drifts() {
    let bench = ReadBench::new(&key_a_catalog_with(json!({"kind": "none"})));
    let both = bench.package("both", true, true);
    bench.at(POLICY_NOW_UNIX_MS + 1_000);
    let proved = |host: &RuntimeHost| {
        host.proved_book_contents_for_test(POLICY_INSTANCE_ALIAS, KEY_A)
            .expect("the proofs")
    };
    let mut contents = Vec::new();
    for (shows, known) in [(100, 0), (105, 1), (90, 0), (50, 0), (55, 1)] {
        let (receipt, _) = bench.run(&both, shows);
        assert!(succeeded(&receipt), "{shows}: {receipt:?}");
        let found = proved(&bench.host);
        assert_eq!(found.len(), known, "{shows}: {found:?}");
        contents.extend(found);
    }
    assert_eq!(contents[0], contents[1], "one content");
    assert_eq!(bench.drifts(None).len(), 1);

    let ReadBench {
        root,
        clock,
        state,
        instance,
        host,
        ..
    } = bench;
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the first host");
    let host = RuntimeHost::start(
        config(&root).with_runtime_clock(clock),
        Arc::new(FakeProvider::one(POLICY_INSTANCE_ALIAS, instance, state)),
    )
    .expect("another start");
    assert!(proved(&host).is_empty(), "a start knows none");
    host.close().expect("close the host");
}

// Fix round 1, the same runs through the host, the store refusing the book's write of two of them. A
// reading that matches (105 where 105 is booked) proves nothing when its run's write is refused, and
// the stored book stays as it was. The next (200) replaces another record than the row rests on, so
// it is compared with nothing and opens a row; the one after (205) matches and proves the package. A
// reading that drifts (90 where 210 is booked) takes that back though its run's write is refused and
// the stored row still stands in force; the drift is told all the same.
#[test]
fn book_b4b1_e4_a_refused_write_proves_nothing_and_still_takes_back() {
    let bench = ReadBench::new(&key_a_catalog_with(json!({"kind": "none"})));
    let both = bench.package("both", true, true);
    bench.at(POLICY_NOW_UNIX_MS + 1_000);
    for (shows, refused, known) in [
        (100, false, 0),
        (105, true, 0),
        (200, false, 0),
        (205, false, 1),
        (90, true, 0),
    ] {
        let stands = refused.then(|| bench.row());
        if refused {
            bench
                .host
                .refuse_book_write_for_test()
                .expect("refuse the next write");
        }
        let (receipt, _) = bench.run(&both, shows);
        assert!(succeeded(&receipt), "{shows}: {receipt:?}");
        let proved = bench
            .host
            .proved_book_contents_for_test(POLICY_INSTANCE_ALIAS, KEY_A)
            .expect("the proofs");
        assert_eq!(proved.len(), known, "{shows}: {proved:?}");
        if let Some(stands) = stands {
            assert_eq!(stands.state, ResourceBookState::InForce, "{shows}");
            assert_eq!(bench.row(), stands, "{shows}: nothing written");
        }
    }
    assert_eq!(warnings_of(&bench.host, UNWRITTEN).len(), 2);
    assert_eq!(bench.drifts(None).len(), 1);
    assert!(bench.host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}
