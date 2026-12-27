// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 BOOK-RB (the coordinator's rulings of 12-27 on B4b, supplement I;
// `contracts/resource-readings.md`, "Bookings", *Read back*), on the benches of `gate_522_book_b3` and
// `gate_522_book_chain`: a package that takes an amount it does not know shows the balance after, and
// its run's end opens the key's row on that reading.
//
// - The plan of the run's end: the row (p1); none on a reading a press came after, confirmed or not (p2,
//   the condition the slice merges by: a row on it would hold too much); a reading that did not come
//   (p3); a run that pressed nothing (p4); what is as without the rule (p5); which reading is compared
//   with the row before (p6); what the key regenerated since the reading (p7).
// - End to end, through the host's own path of a scheduled run on a manual Runtime clock: the evaluator
//   takes the run as covered by its row once it is marked (e1); run after run, from the first on an
//   instance with no book, with no drift (e2); a press after the reading that no page confirmed, or a
//   wait that ran out (e3); the switch off (e4); a run that ended while an activity still went on, one
//   it met there (e5) or its own (e6). And a mark that agrees over frames on the page an adjusted or
//   booked operation arrives on (h1), one whose amount is read there too (h2).
//
// The keys, the runs and the events are made up. Nothing sleeps and nothing here reads a clock but the
// manual one, which the fake device's frames carry too.

use super::*;
use crate::resource_booking::{CountedTurns, ReadBack, read_back_keys};
use actingcommand_contract::ResourceAdjustmentDeclaration;

// ---- The plan of the run's end. ----

// What a run noted of the key: each of its presses by how many frames it had handed over before, each
// reading by its frame's place and instant.
fn noted(presses: &[usize], readings: &[(usize, u64)]) -> ReadBack {
    let mut noted = ReadBack::default();
    for handed_over in presses {
        noted.press(*handed_over);
    }
    for (place, at) in readings {
        noted.read(*place, *at);
    }
    noted
}

// The dispatch `run-2` of a task whose catalog entry changes `resource.neutral_a`, which made turns its
// package cannot count and leaves the key to its own reading: `event-own`, 500 at `READ_AT`, which
// replaced `event-a`; `noted` what it noted.
fn leaving(noted: ReadBack) -> RunBooking {
    let keys = BTreeSet::from([KEY_A.to_owned()]);
    RunBooking {
        adjusts: keys.clone(),
        catalog: keys,
        turns: CountedTurns::Unknown,
        read_back: BTreeMap::from([(KEY_A.to_owned(), noted)]),
        ..reader("run-2", "event-a", "event-own", 500, Some(BookRule::Exact))
    }
}

// The key's record once that run published its reading.
fn own_record() -> BookBase {
    base("event-own", 500, READ_AT)
}

// The row of `run` on that reading: nothing booked, one run when it is given one.
fn on_own_reading(run: Option<&str>) -> ResourceBookRow {
    let runs = u32::from(run.is_some());
    let named = run.unwrap_or_default();
    in_force(
        "event-own",
        500,
        READ_AT,
        0,
        0,
        runs,
        (named, named),
        NOW_MS,
    )
}

// The row a run that may have changed the key after its reading leaves on it, as before this rule.
fn kept() -> ResourceBookRow {
    stopped(
        &on_own_reading(None),
        ResourceBookState::Ended,
        ResourceBookEndReason::RunUnbooked,
        Some("run-2"),
    )
}

// A row in force on `event-a`, a reading of `read`, 30 of it booked.
fn stood(read: i64) -> ResourceBook {
    let row = in_force(
        "event-a",
        read,
        START_MS + 10,
        0,
        30,
        1,
        ("run-1", "run-1"),
        NOW_MS - 100,
    );
    book_of(&[(KEY_A, row)])
}

// A run told five turns that confirmed once and read the balance after: a row in force on that reading,
// the run its first and last, nothing gained or lost, on an instance with no row and in the place of one
// that held 870: nothing tells the 370 it took from a wrong booking, so nothing drifts.
#[test]
fn book_rb_p1_a_key_read_after_its_last_change_opens_its_row() {
    for (case, mut book) in [
        ("no row before", ResourceBook::default()),
        ("a row in force", stood(900)),
    ] {
        let plan = end(
            &mut book,
            &leaving(noted(&[0], &[(0, READ_AT)])),
            &own_record(),
        );
        let written = plan.write.unwrap_or_else(|| panic!("{case}: a write"));
        assert_eq!(written.write, Some(ResourceBookWrite::Booked), "{case}");
        assert!(written.drifts.is_empty(), "{case}: {:?}", written.drifts);
        let expected = on_own_reading(Some("run-2"));
        assert_eq!(book, book_of(&[(KEY_A, expected)]), "{case}");
        assert!(plan.proof.compared.is_empty(), "{case}");
        let [(_, booked)] = plan.proof.booked.as_slice() else {
            panic!("{case}: one key: {:?}", plan.proof);
        };
        assert_eq!((booked.opened, booked.least), (true, None), "{case}");
    }
}

// The condition the slice merges by. A press after the frame that gave the reading, or one that cannot
// be told from it, opens none: the reading may hold what that press took. The row that keeps it from
// another run is what a run left there before. The first frame handed over after the last press opens
// one, a reading between two presses beside it or not.
#[test]
fn book_rb_p2_a_reading_before_the_last_press_opens_none() {
    let earlier = READ_AT - 5;
    for (case, presses, readings, opens) in [
        ("between two presses", vec![0, 1], vec![(0, READ_AT)], false),
        ("before the only press", vec![1], vec![(0, READ_AT)], false),
        (
            "two frames of one instant, the press between them",
            vec![1],
            vec![(0, READ_AT), (1, READ_AT)],
            false,
        ),
        ("a reading not noted", vec![0], Vec::new(), false),
        (
            "the first frame after",
            vec![0, 1],
            vec![(1, READ_AT)],
            true,
        ),
        (
            "one between and one after",
            vec![0, 1],
            vec![(0, earlier), (1, READ_AT)],
            true,
        ),
    ] {
        let mut book = stood(530);
        end(
            &mut book,
            &leaving(noted(&presses, &readings)),
            &own_record(),
        );
        let expected = if opens {
            on_own_reading(Some("run-2"))
        } else {
            kept()
        };
        assert_eq!(book.row(KEY_A), Some(&expected), "{case}");
    }
}

// The page did not give the balance: the run's adjustment dropped the key's record and published none.
// No row opens, and one on the dropped record stays there, on a record the store no longer holds.
#[test]
fn book_rb_p3_a_missed_reading_leaves_the_key_unknown() {
    let mut missed = leaving(noted(&[0], &[]));
    missed.trails.clear();
    missed.readings.clear();
    for before in [ResourceBook::default(), stood(530)] {
        let mut book = before.clone();
        let plan = book_run(&mut book, &missed, &BTreeMap::new(), NOW_MS, false);
        assert_eq!(plan, RunPlan::default());
        assert_eq!(book, before);
    }
}

// A run that pressed nothing for the key moved no balance: its reading opens the row too, and is compared
// with the row before as any reading is: 500 where 500 was booked matches, where 530 was it drifts.
#[test]
fn book_rb_p4_no_press_at_all_keeps_the_reading() {
    let quiet = || leaving(noted(&[], &[(0, READ_AT)]));
    for (case, mut book, compared) in [
        ("no row before", ResourceBook::default(), 0),
        ("as booked", stood(530), 1),
    ] {
        let plan = end(&mut book, &quiet(), &own_record());
        let expected = on_own_reading(Some("run-2"));
        assert_eq!(book.row(KEY_A), Some(&expected), "{case}");
        assert_eq!(plan.proof.compared.len(), compared, "{case}");
    }
    let mut book = stood(560);
    let plan = end(&mut book, &quiet(), &own_record());
    let written = plan.write.expect("a drift");
    assert_eq!(drifts_by(&written), vec![-30]);
    let ended = book.row(KEY_A).and_then(|row| row.end.as_ref());
    assert_eq!(
        ended.map(|end| end.reason),
        Some(ResourceBookEndReason::Drift)
    );
}

// Which keys a package leaves to its reading: none it reads an amount of anywhere, none it books, and
// none at all beside an external step. The end of a run that leaves none, of one that did not succeed,
// ended `busy`, was submitted from outside or wrote the key after its reading, and of one whose reading
// was cleared or followed by something else that moved, is what it was: its reading opens no row.
#[test]
fn book_rb_p5_an_amount_a_booking_or_an_external_step_is_as_before() {
    let changed = json!({"id": "changed", "fact_key": KEY_A, "operation_id": "sweep"});
    let apart = json!({"id": "apart", "fact_key": KEY_C, "operation_id": "sweep"});
    let shown = json!({"id": "shown", "fact_key": KEY_A, "operation_id": "claim",
                       "amount": {"target_id": "count/gain", "direction": "gain"}});
    for (case, adjustments, bookings, external, left) in [
        (
            "left to its reading",
            json!([changed, apart]),
            Vec::new(),
            false,
            vec![KEY_A, KEY_C],
        ),
        (
            "an amount of it",
            json!([changed, shown, apart]),
            Vec::new(),
            false,
            vec![KEY_C],
        ),
        (
            "a booking of it",
            json!([changed, apart]),
            vec![spent(8)],
            false,
            vec![KEY_C],
        ),
        (
            "an external step",
            json!([changed, apart]),
            Vec::new(),
            true,
            Vec::new(),
        ),
    ] {
        let adjustments = serde_json::from_value::<Vec<ResourceAdjustmentDeclaration>>(adjustments)
            .expect("adjustments");
        let found = read_back_keys(&adjustments, &bookings, external);
        let keys = left.into_iter().map(str::to_owned).collect::<BTreeSet<_>>();
        let expected = (!keys.is_empty())
            .then(|| ("sweep".to_owned(), keys))
            .into_iter()
            .collect::<BTreeMap<_, _>>();
        assert_eq!(found, expected, "{case}");
    }

    let but = |change: fn(&mut RunBooking)| {
        let mut ending = leaving(noted(&[0], &[(0, READ_AT)]));
        change(&mut ending);
        ending
    };
    for (case, ending) in [
        ("it leaves none", but(|run| run.read_back.clear())),
        ("it failed", but(|run| run.outcome_key = None)),
        ("it ended busy", but(|run| run.busy = true)),
        ("submitted from outside", but(|run| run.any_key = true)),
        (
            "cleared since",
            but(|run| run.cleared = BTreeMap::from([(KEY_A.to_owned(), READ_AT)])),
        ),
        (
            "something moved since",
            but(|run| run.own_quiet_since_unix_ms = READ_AT),
        ),
        (
            "it wrote the key after",
            but(|run| {
                let trail = run.trails.get_mut(KEY_A).expect("the key's trail");
                trail.changes.push(BookChange {
                    at_unix_ms: READ_AT + 1,
                    direction: ResourceAdjustmentDirection::Consume,
                    amount: 5,
                });
            }),
        ),
    ] {
        let mut book = ResourceBook::default();
        end(&mut book, &ending, &own_record());
        assert_eq!(book.row(KEY_A), Some(&kept()), "{case}");
    }
}

// A run that read the balance before its first press and again after its last: the first reading holds
// nothing of the run, so it is compared with the 870 booked (matched, or a drift of 10 told), and the
// row opens on the last either way.
#[test]
fn book_rb_p6_only_a_reading_before_the_first_press_is_compared() {
    let earlier = READ_AT - 5;
    for (first, drifts) in [(870, Vec::new()), (860, vec![-10])] {
        let mut twice = leaving(noted(&[1], &[(0, earlier), (1, READ_AT)]));
        let reading = twice.readings.get_mut(KEY_A).expect("the first reading");
        reading.event = "event-first".to_owned();
        reading.value = Some(first);
        reading.observed_at_unix_ms = earlier;
        reading.superseded = true;
        let mut book = stood(900);
        let plan = end(&mut book, &twice, &own_record());
        assert_eq!(plan.proof.compared.len(), 1, "{first}");
        let written = plan.write.expect("a write");
        assert_eq!(drifts_by(&written), drifts, "{first}");
        let expected = on_own_reading(Some("run-2"));
        assert_eq!(book.row(KEY_A), Some(&expected), "{first}");
    }
}

// A key that regenerates 3 every 4 ms, read two and a half periods before the run's end: the row holds the
// reading and what the two whole periods brought back, nothing of the half, and no more than the capacity:
// 4 of the 6 where it is that near, none where the key was full.
#[test]
fn book_rb_p7_the_row_holds_the_whole_periods_since_the_reading() {
    for (capacity, regenerated) in [(1_000, 6), (504, 4), (500, 0)] {
        let mut ending = leaving(noted(&[0], &[(0, READ_AT)]));
        ending.began_unix_ms = READ_AT - 5;
        let rule = BookRule::Regenerating {
            amount: 3,
            per_ms: NonZeroU64::new(4).expect("a period"),
            capacity,
            capacity_since_unix_ms: 0,
        };
        ending.rules = BTreeMap::from([(KEY_A.to_owned(), rule)]);
        let mut book = ResourceBook::default();
        end(&mut book, &ending, &own_record());
        let expected = ResourceBookRow {
            regenerated,
            value: 500 + regenerated,
            ..on_own_reading(Some("run-2"))
        };
        assert_eq!(book.row(KEY_A), Some(&expected), "{capacity}");
    }
}

// ---- End to end. ----

// The parts of a package that reads `resource.neutral_a` on `page` and leaves it to that reading: each of
// `operations` changes it by an amount the package does not know.
fn leaves(package_id: &str, page: &str, operations: &[&str]) -> PolicyPackageParts {
    let mut parts = policy_package_parts(package_id, true, None);
    parts.task["resource_readings"][0]["page_id"] = json!(page);
    let changes = operations
        .iter()
        .map(|operation| {
            json!({"id": format!("by_{operation}"), "fact_key": KEY_A, "operation_id": operation})
        })
        .collect::<Vec<_>>();
    parts.task["resource_adjustments"] = json!(changes);
    parts
}

// One tap from `home` to `done`, which changes the key; the balance is read on `done`.
fn presses_once() -> Vec<u8> {
    written_policy_package(leaves("neutral.book.once", "done", &["leave"]))
}

// Two taps, `first` from `home` to `menu`, where the balance is read, and `second` from there to `done`,
// or to the ending page `stop`, on which a run ends well and confirms nothing. Those of `operations`
// change the key.
fn presses_twice(operations: &[&str]) -> Vec<u8> {
    let tap = |id: &str, from: &str, to: &str| {
        json!({"id": id, "from": from, "to": to,
               "click": {"kind": "point", "x": 1, "y": 0},
               "unguarded_trusted_coordinate": true,
               "expect_after": {"page_id": to, "timeout_ms": 1_000}})
    };
    let mut parts = leaves("neutral.book.twice", "menu", operations);
    parts.control["max_steps"] = json!(2);
    parts.task["max_steps"] = json!(2);
    parts.task["operations"] = json!([tap("first", "home", "menu"), tap("second", "menu", "done")]);
    parts.task["scheduling_outcome"] = json!({"mappings": [
        {"outcome_key": "done", "effect": "no_designated_effect", "terminal_pages": ["done"]},
        {"outcome_key": "stopped", "effect": "no_designated_effect", "terminal_pages": ["stop"]}
    ]});
    parts.targets.push(colour("page/menu", 0, [0, 0, 255]));
    parts.targets.push(colour("page/stop", 0, [0, 255, 0]));
    parts.pages.extend(["menu", "stop"]);
    written_policy_package(parts)
}

// A page graph that waits on `home`, where the balance is read as it arrives, for `done`, a wait that
// stands for the change; the device never shows `done`, so the run ends well on `home` once it ran out.
fn waits() -> Vec<u8> {
    let mut parts = leaves("neutral.book.waits", "home", &["rest"]);
    parts.control["execution_mode"] = json!("navigable_route");
    parts.control["max_steps"] = json!(2);
    let task = parts.task.as_object_mut().expect("a task");
    task.remove("max_steps");
    parts.task["operations"] = json!([{
        "id": "rest", "from": "home",
        "wait": {"max_ms": 3_000, "on_timeout": "still_busy"},
        "expect_after": {"page_id": "done", "timeout_ms": 1_000, "interval_ms": 500}
    }]);
    parts.task["scheduling_outcome"] = json!({"mappings": [
        {"outcome_key": "done", "effect": "no_designated_effect", "terminal_pages": ["done"]},
        {"outcome_key": "still_busy", "effect": "no_designated_effect", "busy": true,
         "terminal_pages": ["home"]}
    ]});
    written_policy_package(parts)
}

// A page graph over `home`, `menu` and `done` whose tap `start` changes the key and whose wait `rest`
// says nothing of it: the tap first, from `home`, when the run `starts` what it waits for, else the wait.
// The balance is read on the page the wait waits on; when its time runs out the run ends well there, on
// an outcome marked `busy`.
fn still_going_on(starts: bool) -> Vec<u8> {
    let waits_on = if starts { "menu" } else { "home" };
    let mut parts = leaves("neutral.book.busy", waits_on, &["start"]);
    parts.control["execution_mode"] = json!("navigable_route");
    parts.control["max_steps"] = json!(3);
    let task = parts.task.as_object_mut().expect("a task");
    task.remove("max_steps");
    let start = |from: &str, to: &str| {
        json!({"id": "start", "from": from, "to": to,
               "click": {"kind": "point", "x": 1, "y": 0},
               "unguarded_trusted_coordinate": true, "retryable": false})
    };
    let rest = |from: &str, to: &str| {
        json!({"id": "rest", "from": from,
               "wait": {"max_ms": 3_000, "on_timeout": "still_busy"},
               "expect_after": {"page_id": to, "timeout_ms": 1_000, "interval_ms": 500}})
    };
    parts.task["operations"] = if starts {
        json!([start("home", "menu"), rest("menu", "done")])
    } else {
        json!([rest("home", "menu"), start("menu", "done")])
    };
    parts.task["scheduling_outcome"] = json!({"mappings": [
        {"outcome_key": "done", "effect": "no_designated_effect", "terminal_pages": ["done"]},
        {"outcome_key": "still_busy", "effect": "no_designated_effect", "busy": true,
         "terminal_pages": [waits_on]}
    ]});
    parts.targets.push(colour("page/menu", 0, [0, 0, 255]));
    parts.pages.push("menu");
    written_policy_package(parts)
}

// The bench of `chain` with one task, `HEAD`, whose catalog entry changes the key and which runs
// `package`; the instance's switch `on` or not, no book in use yet.
fn bench_of(sources: &CatalogSources, package: Vec<u8>, on: bool) -> ChainBench {
    ChainBench::switched(sources, vec![(HEAD, package)], on)
}

// From now on the bench's device shows `menu` (blue) after a run's first input and `last` after its
// second.
fn shows_after_two(bench: &ChainBench, last: [u8; 3]) {
    let (seen, clock) = (Arc::clone(&bench.inputs), Arc::clone(&bench.clock));
    *bench.state.pixel_script.lock().expect("pixel script") = Some(Arc::new(
        move |_capture: usize, count: usize| -> Vec<(usize, [u8; 3])> {
            clock.advance(1);
            let own = count.saturating_sub(seen.load(Ordering::Acquire));
            let first = match own {
                0 => [255, 0, 0],
                1 => [0, 0, 255],
                _ => last,
            };
            vec![(0, first)]
        },
    ));
}

// The key's row as `run` opens it on its own reading of `read`, the key's record now.
fn opened_by(bench: &ChainBench, run: &Ran, read: i64) -> ResourceBookRow {
    let row = bench.row();
    in_force(
        &latest_of_a(&bench.host),
        read,
        row.base_observed_at_unix_ms,
        0,
        0,
        1,
        (run.run.as_str(), run.run.as_str()),
        row.as_of_unix_ms,
    )
}

// The key's row as `run` leaves it on its own reading of `read`, the key's record now, when it may have
// changed the key after it: ended, no run booked on it, so that no other run opens one there.
fn kept_by(bench: &ChainBench, run: &Ran, read: i64) -> ResourceBookRow {
    let row = bench.row();
    let unopened = in_force(
        &latest_of_a(&bench.host),
        read,
        row.base_observed_at_unix_ms,
        0,
        0,
        0,
        ("", ""),
        row.as_of_unix_ms,
    );
    unbooked(&unopened, &run.run)
}

fn no_book(bench: &ChainBench) -> bool {
    bench
        .host
        .resource_book_for_test(POLICY_INSTANCE_ALIAS)
        .expect("the stored book")
        .is_none()
}

// The evaluator's own judgement (BOOK-B4b-3, `covered`): a run told a gap on the pool that read the
// balance on its way leaves the pool unread, its own reading not counted, while the row it opened there is
// not marked as covering it; marked, the pool holds what it read and no reading is asked for.
#[test]
fn book_rb_e1_the_scheduler_asks_for_no_reading_after_it() {
    let sources = chain(true, &[]);
    let bench = bench_of(&sources, presses_once(), true);
    bench.read(100);
    let ran = bench.run(HEAD, 45);
    let row = bench.row();
    assert_eq!(row, opened_by(&bench, &ran, 45));
    let record = base(&row.base_event, 45, row.base_observed_at_unix_ms);
    // The manual clock stands still from the run's last frame to its settlement; a run ends after it.
    let ran = Ran {
        ended: ran.ended + 5,
        ..ran
    };
    bench.clock.advance(1_000);
    let runs = [(HEAD, &ran)];
    let unmarked = bench.holding(&sources, &record, &runs, false);
    assert_eq!(unmarked, NeedHolding::Unread);
    let marked = bench.holding(&sources, &record, &runs, true);
    assert!(
        matches!(marked, NeedHolding::Known { held: 45, .. }),
        "{marked:?}"
    );
    bench.close();
}

// Two runs of a package that takes what it does not say, on an instance whose books were not in use: the
// first brings them into use and opens the row on its own reading (60), the second opens the next on its
// own (20). The 40 it took is no drift of the row before, and no package is proved by it.
#[test]
fn book_rb_e2_run_after_run_the_balance_read_is_the_row() {
    let bench = bench_of(&chain(false, &[]), presses_once(), true);
    bench.read(100);
    let in_use = || bench.host.book_use_since_for_test().expect("the books");
    assert_eq!(in_use(), None);
    for shows in [60_u32, 20] {
        bench.clock.advance(5 * MINUTE_MS);
        let ran = bench.run(HEAD, shows.into());
        assert_eq!(bench.row(), opened_by(&bench, &ran, shows.into()));
        assert_eq!(bench.record(), Some(i64::from(shows)));
    }
    assert!(in_use().is_some());
    assert!(warnings_of(&bench.host, DRIFT).is_empty());
    assert_eq!(bench.proved(), 0);
    bench.close();
}

// The condition the slice merges by, through the host's own traces: 70 of the 100 read is booked in
// force, and a run reads the balance on `menu`, after its first press. A second press that changes the
// key opens no row there: not when it ended on a page that confirms nothing, though the run ended well
// with its one confirmation before the reading, and not when it was confirmed, which drops the key's
// record. Where the second changes nothing, the row opens. Nor does a reading taken before a wait that
// stands for the change and ran out, on a run that made no input at all.
#[test]
fn book_rb_e3_a_press_after_the_reading_opens_none_though_no_page_confirmed_it() {
    enum Left {
        Opened,
        Kept,
        Dropped,
    }
    let (stop, done) = ([0, 255, 0], [255, 255, 255]);
    let both = ["first", "second"];
    for (case, package, last, shows, left) in [
        ("not confirmed", presses_twice(&both), stop, 45, Left::Kept),
        ("confirmed", presses_twice(&both), done, 45, Left::Dropped),
        (
            "another's press",
            presses_twice(&["first"]),
            done,
            45,
            Left::Opened,
        ),
        ("a wait that ran out", waits(), done, 70, Left::Kept),
    ] {
        let bench = bench_of(&chain(false, &[]), package, true);
        shows_after_two(&bench, last);
        let live = bench.live();
        let ran = bench.run(HEAD, shows);
        let read = i64::try_from(shows).expect("a small number");
        let (row, record) = (bench.row(), bench.record());
        match left {
            Left::Opened => {
                assert_eq!(row, opened_by(&bench, &ran, read), "{case}");
                assert_eq!(record, Some(read), "{case}");
            }
            Left::Kept => {
                assert_eq!(row, kept_by(&bench, &ran, read), "{case}");
                assert_eq!(record, Some(read), "{case}");
            }
            Left::Dropped => {
                assert_eq!(row, live, "{case}: on a record that is gone");
                assert_eq!(record, None, "{case}");
            }
        }
        assert!(warnings_of(&bench.host, DRIFT).is_empty(), "{case}");
        bench.close();
    }
}

// With the instance's switch off a run of such a package leaves what it left before the rule: no book is
// brought into use and none made on an instance that has none, and where another package's row is in
// force (70), its reading of 45 drifts from it by 25, told once, the row ended on it with its sums kept.
// Beside it, the same steps with the switch on.
#[test]
fn book_rb_e4_with_the_switch_off_a_run_leaves_what_it_left_before() {
    for on in [false, true] {
        let bench = bench_of(&chain(false, &[]), presses_once(), on);
        bench.read(100);
        let ran = bench.run(HEAD, 45);
        let since = bench.host.book_use_since_for_test().expect("the books");
        assert_eq!((since.is_none(), no_book(&bench)), (!on, !on), "{on}");
        assert_eq!(bench.record(), Some(45), "{on}");
        if on {
            assert_eq!(bench.row(), opened_by(&bench, &ran, 45));
        }
        bench.close();

        let bench = bench_of(&chain(false, &[]), presses_once(), on);
        let live = bench.live();
        let ran = bench.run(HEAD, 45);
        let row = bench.row();
        let drifts = warnings_of(&bench.host, DRIFT);
        if on {
            assert_eq!(row, opened_by(&bench, &ran, 45));
            assert!(drifts.is_empty(), "{drifts:?}");
        } else {
            let on_reading = ResourceBookRow {
                base_event: latest_of_a(&bench.host),
                ..live
            };
            let drifted = stopped(
                &on_reading,
                ResourceBookState::Ended,
                ResourceBookEndReason::Drift,
                Some(ran.run.as_str()),
            );
            assert_eq!(row, drifted);
            let [drift] = drifts.as_slice() else {
                panic!("one drift: {drifts:?}");
            };
            assert_eq!(drift.value("drift_by"), Some(&json!(-25)));
        }
        bench.close();
    }
}

// Where 70 is booked in force, a run of `still_going_on(starts)` reads `shows` on the page it waits on,
// waits its time out and ends well, on an outcome marked `busy`: the activity there may take more of the
// key. No row opens on its reading, nor does the row before drift.
fn opens_none_when_busy(starts: bool, shows: u32) {
    let bench = bench_of(&chain(false, &[]), still_going_on(starts), true);
    shows_after_two(&bench, [255, 255, 255]);
    bench.live();
    let ran = bench.run(HEAD, shows.into());
    assert_eq!(bench.row(), kept_by(&bench, &ran, shows.into()));
    assert_eq!(bench.record(), Some(i64::from(shows)));
    assert!(warnings_of(&bench.host, DRIFT).is_empty());
    bench.close();
}

// The activity of an earlier run still goes on where the run comes in: it reads the 70 there and presses
// nothing at all. That it pressed nothing does not say that the balance stands still.
#[test]
fn book_rb_e5_a_run_that_met_an_activity_still_going_on_opens_none() {
    opens_none_when_busy(false, 70);
}

// The run starts the activity itself with its one press and reads 45 on the activity's own page, after
// that press and before the activity is over.
#[test]
fn book_rb_e6_a_run_that_leaves_its_own_activity_going_on_opens_none() {
    opens_none_when_busy(true, 45);
}

// `leave` arrives on `done`, whose mark of the key reads three frames that must agree: the kernel takes
// the last two after the frame the step arrived on, and then tells the host of the step's confirmation on
// that frame. An adjustment of the key read after `leave` is confirmed there and the reading published; a
// booking counted on `leave` is counted there, its loss in the reading already. As a page graph and as
// linear steps. Before, the adjustment failed the run (`contained_task_resource_reading_frame_mismatch`)
// and the booking lost the run's book (`resource_book_unwritten`).
#[test]
fn book_rb_h1_a_mark_that_agrees_over_frames_and_the_step_that_arrived_on_it() {
    let agrees = |graph: bool, books: bool| {
        let package_id = "neutral.book.agrees";
        let mut parts = if books {
            let spent = json!({"id": "spent", "fact_key": KEY_A, "direction": "consume", "amount": 30,
                               "per": {"operation_id": "leave"}, "on_outcomes": ["done"],
                               "max_runs": 8});
            policy_package_parts(package_id, true, Some(spent))
        } else {
            leaves(package_id, "done", &["leave"])
        };
        let mark = &mut parts.task["resource_readings"][0];
        mark["page_id"] = json!("done");
        mark["agreement"] = json!({"frames": 3, "interval_ms": 1});
        if graph {
            as_graph(&mut parts);
        }
        written_policy_package(parts)
    };
    for (graph, books) in [(false, false), (false, true), (true, false), (true, true)] {
        let case = format!("a page graph: {graph}, booked: {books}");
        let bench = ReadBench::new(&key_a_catalog_with(json!({"kind": "none"})));
        let package = bench.root.path().join("agrees.zip");
        fs::write(&package, agrees(graph, books)).expect("write the package");
        let (receipt, _) = bench.run(&package, 45);
        assert!(succeeded(&receipt), "{case}: {receipt:?}");
        assert_eq!(bench.reading_of_a(), Some(45), "{case}");
        assert!(warnings_of(&bench.host, UNWRITTEN).is_empty(), "{case}");
        if books {
            let row = bench.row();
            assert_eq!(
                (row.state, row.value, row.losses, row.runs),
                (ResourceBookState::InForce, 45, 0, 1),
                "{case}"
            );
        }
        assert!(bench.host.fatal_error().expect("runtime health").is_none());
        bench.host.close().expect("close the host");
    }
}

// The same page, whose mark of `resource.neutral_a` takes three frames, and an adjustment of
// `resource.neutral_c` that reads the amount shown there: 45 on the first frame of `done`, one more on
// each frame after it. The 10 the key held gain what the frame `leave` arrived on showed, though two more
// were taken before the step was confirmed, and the record is of that frame: its instant and its name are
// those of the mark's reading. As a page graph and as linear steps.
#[test]
fn book_rb_h2_an_amount_is_read_on_the_frame_its_step_arrived_on() {
    let frame_of = |record: &FactRecord| {
        let frame = record.source_snapshot_id.split('/').nth(1);
        frame.expect("the record names a frame").to_owned()
    };
    for graph in [false, true] {
        let case = format!("a page graph: {graph}");
        let mut parts = leaves("neutral.book.amount", "done", &[]);
        parts.task["resource_readings"][0]["agreement"] = json!({"frames": 3, "interval_ms": 1});
        parts.task["resource_adjustments"] = json!([{
            "id": "shown", "fact_key": KEY_C, "operation_id": "leave",
            "amount": {"target_id": "count/c", "direction": "gain"}
        }]);
        let mut amount = parts.targets.last().cloned().expect("the mark's target");
        amount["id"] = json!("count/c");
        amount["region"]["x"] = json!(1);
        parts.targets.push(amount);
        if graph {
            as_graph(&mut parts);
        }
        let bench = ReadBench::new(&key_a_catalog_with(json!({"kind": "none"})));
        let package = bench.root.path().join("amount.zip");
        fs::write(&package, written_policy_package(parts)).expect("write the package");
        bench
            .host
            .publish_fact(policy_reading(KEY_C, 10, POLICY_NOW_UNIX_MS))
            .expect("a reading of c");
        bench.at(POLICY_NOW_UNIX_MS + 1_000);
        // The instant of each frame of `done`, in order; its second pixel is as red as many came before.
        let taken = Arc::new(std::sync::Mutex::new(Vec::<u64>::new()));
        let (before, clock) = (Arc::clone(&bench.base), Arc::clone(&bench.clock));
        let of_done = Arc::clone(&taken);
        *bench.state.pixel_script.lock().expect("pixel script") = Some(Arc::new(
            move |_capture: usize, count: usize| -> Vec<(usize, [u8; 3])> {
                clock.advance(1);
                if count <= before.load(Ordering::Acquire) {
                    return vec![(0, [255, 0, 0])];
                }
                let mut taken = of_done.lock().expect("the frames of done");
                let earlier = u8::try_from(taken.len()).expect("a few frames");
                taken.push(clock.sample().expect("the manual clock").unix_ms);
                vec![(0, [255, 255, 255]), (1, [earlier, 255, 0])]
            },
        ));

        let (receipt, _) = bench.run(&package, 45);
        assert!(succeeded(&receipt), "{case}: {receipt:?}");
        let records = bench
            .host
            .instance_fact_snapshot(InstanceFactContext {
                instance_id: POLICY_INSTANCE_ALIAS.to_owned(),
                server_id: SCHEDULED_SERVER.to_owned(),
                game_id: SCHEDULED_GAME.to_owned(),
            })
            .expect("instance facts")
            .records;
        let record = |key: &str| {
            let found = records.iter().find(|record| record.key == key);
            found.unwrap_or_else(|| panic!("{case}: a record of {key}"))
        };
        let (read, gained) = (record(KEY_A), record(KEY_C));
        let taken = taken.lock().expect("the frames of done").clone();
        assert!(taken.len() >= 3, "{case}: {taken:?}");
        assert_eq!(gained.observed_at_unix_ms, taken[0], "{case}: {taken:?}");
        assert_eq!(
            gained.content,
            FactContent::Inline {
                value: ContractFactValue::Integer(10 + 45),
            },
            "{case}"
        );
        assert_eq!(read.observed_at_unix_ms, taken[0], "{case}: {taken:?}");
        assert_eq!(frame_of(gained), frame_of(read), "{case}");
        assert!(bench.host.fatal_error().expect("runtime health").is_none());
        bench.host.close().expect("close the host");
    }
}
