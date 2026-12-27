// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 BOOK-B4b, the chain's head (the coordinator's rulings of 12-26 on B4b, supplements E and
// F; `contracts/resource-readings.md`, "Bookings", *In a chain*), beside the bench of
// `gate_522_book_b3`: the head of a chain declares in the catalog what the whole chain takes, only goes
// to the page, and a step after it takes and books it.
//
// - p1, the plan of the head's end: it neither books nor stops the key's row, and opens one for the
//   step after it where a run that books the key could; p2, which packages may be such a head.
// - End to end, through the host's own path of a scheduled run on a manual Runtime clock: one reading,
//   and the chain's step is booked on it round after round (e1); the evaluator takes the head as
//   covered by the row the step left (e2); a head that took some of the key unsaid is found by the
//   next reading, which takes back what was proved (e3); which chains leave the row as it is, and
//   which stop it as before (e4); and a head that did more than go to the page, or may have, stops it
//   whatever its step books (e5), and its own reading opens none (e6).
//
// The keys, the runs and the events are made up. Nothing sleeps and nothing here reads a clock but the
// manual one, which the fake device's frames carry too.

use super::super::gate_384_d2s4::intent_of;
use super::super::gate_522_book_b2::{
    PolicyPackageParts, policy_package_booking, policy_package_parts, written_policy_package,
};
use super::*;
use crate::resource_booking::{
    BookBase, HandedOn, RunPlan, RunProof, always_one_turn, book_run, row_state,
};
use actingcommand_contract::outcome::Record;
use actingcommand_execution_kernel::{PackageTurns, TurnUse};
use actingcommand_policy::{
    GivenBook, GivenBooks, GivenPoolReadings, HandedRuns, NeedHolding, NeedsProjection, PolicyCode,
    PolicyEvaluation, SCHEDULING_SCHEMA_VERSION_V2, TaskRuntimeSnapshot, TaskTerminalState,
};
use std::cell::Cell;

// Workflow #522 BOOK-RB: a run that leaves a key to its own later reading, on this module's bench.
#[path = "gate_522_book_read_back.rs"]
mod gate_522_book_read_back;
// Workflow #522 BOOK-B4b-4a: ends that left a row standing though its key may have changed, and what the
// proofs keep of a row, on this module's bench.
#[path = "gate_522_book_b4b4a.rs"]
mod gate_522_book_b4b4a;

const HEAD: &str = "fixture.observe";
const STEP: &str = "fixture.step";
const OTHER: &str = "fixture.other";
const POOL: &str = "fixture-pool-a";
const MINUTE_MS: u64 = 60_000;

// ---- The plan of the head's end. ----

// `run`, a dispatch of a task whose catalog entry consumes `resource.neutral_a`, which its package does
// not book; `hands_on`: it only hands the key on to the steps after it.
fn head(run: RunBooking, hands_on: bool) -> RunBooking {
    let keys = BTreeSet::from([KEY_A.to_owned()]);
    RunBooking {
        hands_on: if hands_on {
            keys.clone()
        } else {
            BTreeSet::new()
        },
        catalog: keys,
        ..run
    }
}

// The end of `run` on `book` at `NOW_MS`, the key's record then `record`.
fn end(book: &mut ResourceBook, run: &RunBooking, record: &BookBase) -> RunPlan {
    let bases = BTreeMap::from([(KEY_A.to_owned(), record.clone())]);
    book_run(book, run, &bases, NOW_MS, false)
}

// A head that hands the key on leaves the row in force as it is, where the same run that does not ends
// it. With no row on the key's reading it opens one of no run, and the step after it, before which the
// head itself moved since the reading, is the first to book on it; without that row the step opens
// none. It opens none on a reading that expired, that something moved after or a reset cleared, on a
// record that is no reading, or where a row stopped. Its own reading of the key is not kept from the
// step either: the row opens on it, where the same run that does not hand it on leaves an ended one.
#[test]
fn book_chain_p1_the_head_neither_books_nor_stops_the_key_it_hands_on() {
    let plain = || run("run-head", Some("done"), Vec::new(), &[]);
    let record = base("event-a", 100, START_MS + 10);
    let live = in_force(
        "event-a",
        100,
        START_MS + 10,
        0,
        30,
        1,
        ("run-1", "run-1"),
        NOW_MS - 100,
    );
    let ended = |row: &ResourceBookRow, by: &str| {
        stopped(
            row,
            ResourceBookState::Ended,
            ResourceBookEndReason::RunUnbooked,
            Some(by),
        )
    };
    // Workflow #522 BOOK-B4b-4a: what it left or opened is told beside the plan, nothing booked.
    let left = |first_run: Option<&str>, opened: bool| RunPlan {
        proof: RunProof {
            handed_on: vec![(
                KEY_A.to_owned(),
                HandedOn {
                    first_run: first_run.map(str::to_owned),
                    opened,
                },
            )],
            ..RunProof::default()
        },
        ..RunPlan::default()
    };
    let mut book = book_of(&[(KEY_A, live.clone())]);
    assert_eq!(
        end(&mut book, &head(plain(), true), &record),
        left(Some("run-1"), false)
    );
    assert_eq!(book.row(KEY_A), Some(&live), "as it was");
    end(&mut book, &head(plain(), false), &record);
    assert_eq!(
        book.row(KEY_A),
        Some(&ended(&live, "run-head")),
        "as before"
    );

    let empty = in_force("event-a", 100, START_MS + 10, 0, 0, 0, ("", ""), NOW_MS);
    let mut book = ResourceBook::default();
    let opened = end(&mut book, &head(plain(), true), &record);
    assert_eq!(opened.proof, left(None, true).proof, "nothing booked");
    assert_eq!(
        opened.write.and_then(|written| written.write),
        Some(ResourceBookWrite::Opened)
    );
    assert_eq!(book, book_of(&[(KEY_A, empty)]));

    let step = RunBooking {
        quiet_since_unix_ms: START_MS + 20,
        ..run("run-step", Some("done"), vec![spent(8)], &[NOW_MS - 1])
    };
    let booked = end(&mut book, &step, &record);
    assert_eq!(
        book.row(KEY_A),
        Some(&in_force(
            "event-a",
            100,
            START_MS + 10,
            0,
            30,
            1,
            ("run-step", "run-step"),
            NOW_MS,
        ))
    );
    let [(_, first)] = booked.proof.booked.as_slice() else {
        panic!("one key booked: {:?}", booked.proof);
    };
    assert_eq!(
        (first.opened, first.after_head, first.least),
        (true, true, Some(30)),
        "the first on it: {first:?}"
    );
    assert_eq!(
        end(&mut ResourceBook::default(), &step, &record),
        RunPlan::default(),
        "the step alone opens none"
    );

    for (case, head_run, on, row) in [
        (
            "expired",
            head(plain(), true),
            BookBase {
                expires_at_unix_ms: Some(NOW_MS),
                ..record.clone()
            },
            None,
        ),
        (
            "moved since",
            RunBooking {
                quiet_since_unix_ms: START_MS + 10,
                ..head(plain(), true)
            },
            record.clone(),
            None,
        ),
        (
            "cleared since",
            RunBooking {
                cleared: BTreeMap::from([(KEY_A.to_owned(), START_MS + 10)]),
                ..head(plain(), true)
            },
            record.clone(),
            None,
        ),
        (
            "no reading",
            head(plain(), true),
            BookBase {
                reading: false,
                ..record.clone()
            },
            None,
        ),
        (
            "a row stopped there",
            head(plain(), true),
            record.clone(),
            Some(ended(&live, "run-2")),
        ),
    ] {
        let mut book = row.map_or_else(ResourceBook::default, |row| book_of(&[(KEY_A, row)]));
        let before = book.clone();
        assert_eq!(end(&mut book, &head_run, &on), RunPlan::default(), "{case}");
        assert_eq!(book, before, "{case}");
    }

    let fresh = in_force("event-own", 500, READ_AT, 0, 0, 0, ("", ""), NOW_MS);
    for (hands_on, expected) in [(true, fresh.clone()), (false, ended(&fresh, "run-head"))] {
        let reads = reader("run-head", "event-0", "event-own", 500, None);
        let mut book = ResourceBook::default();
        end(
            &mut book,
            &head(reads, hands_on),
            &base("event-own", 500, READ_AT),
        );
        assert_eq!(book.row(KEY_A), Some(&expected), "hands on: {hands_on}");
    }
}

// Only a package each of whose runs is one turn, with nothing it may do again, may be a head that hands
// a key on: of one that repeats an operation up to a cap, goes round, sets its turns on one page or
// goes by another value, that it books nothing does not say that it takes nothing.
#[test]
fn book_chain_p2_only_a_package_of_one_turn_may_hand_a_key_on() {
    let rounds = TurnUse::OneByOne {
        operations: BTreeSet::from(["buy".to_owned()]),
    };
    for (case, turns, told_elsewhere, repeats, may) in [
        ("one turn", TurnUse::OneRun, false, false, true),
        ("again up to a cap", TurnUse::OneRun, false, true, false),
        ("round after round", rounds, false, false, false),
        ("on one page", TurnUse::OnOnePage, false, false, false),
        ("by another value", TurnUse::OnOnePage, true, false, false),
    ] {
        let package = PackageTurns {
            turns,
            told_elsewhere,
            repeats,
        };
        assert_eq!(always_one_turn(&package), may, "{case}");
    }
}

// ---- End to end. ----

/// A step of a test's chain: the task it follows, whether its catalog entry declares what the chain
/// takes again, and which way its package books the key, if it does ([`TAKES`], [`GIVES`]).
#[derive(Clone, Copy)]
struct Step {
    id: &'static str,
    follows: &'static str,
    declares: bool,
    books: Option<&'static str>,
}

const TAKES: Option<&str> = Some("consume");
const GIVES: Option<&str> = Some("gain");

const fn step(
    id: &'static str,
    follows: &'static str,
    declares: bool,
    books: Option<&'static str>,
) -> Step {
    Step {
        id,
        follows,
        declares,
        books,
    }
}

// The procedure of the task `task_id`.
fn procedure_of(task_id: &str) -> String {
    task_id.replace("fixture.", "procedure.")
}

// The fixture catalog declared `actingcommand.scheduling.v2`: the head, due but for its cooldown of
// eight minutes, declares the 30 its chain takes (or, `gains`, the 5 it gives) of the pool read from
// `resource.neutral_a`, which does not regenerate; each step is due once the task it follows succeeded
// since its own last run. Nothing is counted or paced.
fn chain(gains: bool, steps: &[Step]) -> CatalogSources {
    let mut sources = key_a_catalog_with(json!({"kind": "none"}));
    for source in [
        &mut sources.tasks,
        &mut sources.pools,
        &mut sources.activity,
        &mut sources.timeline,
    ] {
        let mut document: Value = serde_json::from_slice(&source.bytes).expect("fixture document");
        document["schema_version"] = json!(SCHEDULING_SCHEMA_VERSION_V2);
        if let Some(events) = document.get_mut("events").and_then(Value::as_array_mut) {
            for event in events {
                event["validity"] = json!({"from_unix_ms": 0, "until_unix_ms": null});
            }
        }
        if let Some(profiles) = document.get_mut("profiles").and_then(Value::as_array_mut) {
            for profile in profiles {
                profile["windows"] = json!([{
                    "weekdays": [1, 2, 3, 4, 5, 6, 7],
                    "utc_offset_minutes": 0,
                    "start_minute_of_day": 0,
                    "end_minute_of_day": 0
                }]);
                profile["minimum_interval_ms"] = json!(1);
                profile["maximum_interval_ms"] = json!(1);
                let profile = profile.as_object_mut().expect("a profile");
                for quota in ["daily_budget", "max_window_iterations", "session_max_ms"] {
                    profile.remove(quota);
                }
            }
        }
        source.bytes = serde_json::to_vec_pretty(&document).expect("V2 fixture bytes");
    }
    let effect = |direction: &str, amount: u64| {
        json!([{
            "pool_id": POOL,
            "direction": direction,
            "amount": amount,
            "observation_source": "scan_verified",
            "confidence_milli": 1000
        }])
    };
    let (consumes, produces) = if gains {
        (json!([]), effect("produce", 5))
    } else {
        (effect("consume", 30), json!([]))
    };
    let mut tasks: Value = serde_json::from_slice(&sources.tasks.bytes).expect("fixture tasks");
    let mut head = tasks["tasks"][0].clone();
    head["trigger"] = json!({
        "kind": "clock",
        "schedule": {"kind": "interval", "clock_source": {"kind": "local"}, "every_ms": 1,
                     "anchor_ms": 0}
    });
    head["cooldown_ms"] = json!(8 * MINUTE_MS);
    head["consumes"] = consumes;
    head["produces"] = produces;
    head["instance_overrides"] = json!([]);
    head.as_object_mut().expect("a task").remove("loop_budget");
    let mut listed = vec![head.clone()];
    for step in steps {
        let mut task = head.clone();
        task["id"] = json!(step.id);
        task["procedure_ref"] = json!(procedure_of(step.id));
        task["cooldown_ms"] = json!(1_000);
        task["trigger"] = json!({
            "kind": "dependency_completed",
            "task_id": step.follows,
            "terminal_states": ["succeeded"],
            "since_own_run": true
        });
        if !step.declares {
            task["consumes"] = json!([]);
            task["produces"] = json!([]);
        }
        listed.push(task);
    }
    tasks["tasks"] = Value::Array(listed);
    sources.tasks.bytes = serde_json::to_vec_pretty(&tasks).expect("fixture task bytes");
    sources
}

// A package that goes from `home` to `done` and declares nothing.
fn navigates(package_id: &str) -> Vec<u8> {
    policy_package(package_id, false, false)
}

// The same package, which takes 30 of `resource.neutral_a` a run and books it.
fn spends(package_id: &str) -> Vec<u8> {
    moves(package_id, "consume")
}

// The same package, which books 30 of `resource.neutral_a` a run, the way `direction`.
fn moves(package_id: &str, direction: &str) -> Vec<u8> {
    policy_package_booking(
        package_id,
        false,
        Some(json!({
            "id": "moved", "fact_key": KEY_A, "direction": direction, "amount": 30, "per": "run",
            "on_outcomes": ["done"], "max_runs": 8
        })),
    )
}

// A page graph from `home` to `done` that books nothing and whose one tap, which its guard allows, is
// its designated operation: a run that completed it did what the package is for. With `reads`, it
// reads the key on `home`.
fn acts(package_id: &str, reads: bool) -> Vec<u8> {
    let mut parts = policy_package_parts(package_id, reads, None);
    as_graph(&mut parts);
    parts.task["scheduling_outcome"] = json!({
        "designated_operation": "leave",
        "mappings": [
            {"outcome_key": "done", "effect": "designated_effect_completed",
             "terminal_pages": ["done"]},
            {"outcome_key": "skipped", "effect": "no_designated_effect",
             "terminal_pages": ["done"]}
        ]
    });
    written_policy_package(parts)
}

// Makes `parts` a page graph whose one tap `leave`, which its guard allows, goes from `home` to `done`.
fn as_graph(parts: &mut PolicyPackageParts) {
    parts.control["execution_mode"] = json!("navigable_route");
    parts.control["max_steps"] = json!(2);
    let task = parts.task.as_object_mut().expect("a task");
    task.remove("max_steps");
    parts.task["operations"] = json!([{
        "id": "leave", "from": "home", "to": "done",
        "click": {"kind": "point", "x": 1, "y": 0},
        "guard": {"page_id": "home", "target_id": "guard/ready",
                  "expected_rect": {"x": 1, "y": 0, "width": 1, "height": 1},
                  "color_probe": "guard/ready"},
        "retryable": false
    }]);
    parts.targets.push(colour("guard/ready", 1, [0, 255, 0]));
}

// A package that books nothing and may go round by `list` while a mark shows, up to four times, before
// it leaves `home` for `done`. The device never shows the mark, so its runs only leave.
fn goes_round(package_id: &str) -> Vec<u8> {
    let tap = |id: &str, from: &str, to: &str| {
        json!({"id": id, "from": from, "to": to,
               "click": {"kind": "point", "x": 1, "y": 0},
               "unguarded_trusted_coordinate": true,
               "expect_after": {"page_id": to, "timeout_ms": 1_000}})
    };
    let mut parts = policy_package_parts(package_id, false, None);
    parts.control["max_steps"] = json!(3);
    parts.task["max_steps"] = json!(3);
    parts.task["operations"] = json!([
        tap("open", "home", "list"),
        tap("back", "list", "home"),
        tap("leave", "home", "done")
    ]);
    parts.task["loop"] = json!({"first": "open", "last": "back", "rounds": {"at_most": 4},
                                "round_ms": 1_000, "continue": {"present": "mark/again"}});
    parts.task["scheduling_outcome"] = json!({"mappings": [
        {"outcome_key": "done", "effect": "no_designated_effect", "terminal_pages": ["done"]}
    ]});
    parts.targets.push(colour("page/list", 0, [0, 0, 255]));
    parts.targets.push(colour("mark/again", 1, [0, 0, 255]));
    parts.pages.push("list");
    written_policy_package(parts)
}

// A target `id` of the pixel at `x`, which shows `expected`.
fn colour(id: &str, x: u32, expected: [u8; 3]) -> Value {
    json!({"type": "color", "id": id,
           "region": {"x": x, "y": 0, "width": 1, "height": 1}, "expected": expected})
}

/// The policy instance on a fake device, its host on a manual Runtime clock that the device's frames
/// carry (each capture a millisecond on): `home` (red) until a run's own input, then `done` (white),
/// every OCR read showing `shown`. Each task's procedure is bound to its package, and books are in use
/// from the start but on a bench of [`ChainBench::switched`] or [`ChainBench::with_keys`].
struct ChainBench {
    root: TempDir,
    clock: Arc<ManualRuntimeClock>,
    state: Arc<FakeState>,
    inputs: Arc<AtomicUsize>,
    shown: Arc<AtomicU64>,
    packages: BTreeMap<&'static str, PathBuf>,
    approved: Cell<bool>,
    instance: InstanceId,
    /// The instance's resource book switches written on in its configuration.
    keys: Vec<&'static str>,
    host: Arc<RuntimeHost>,
}

/// Workflow #522 BOOK-B4b-4b: the instance's recognition maintenance package in a bench's root, where a
/// bench has one.
const READER: &str = "recognition.zip";

/// One run of a chain's task: its identifier's text, when it was dispatched and when it had settled.
struct Ran {
    run: String,
    dispatched: u64,
    ended: u64,
}

impl ChainBench {
    fn new(sources: &CatalogSources, packages: Vec<(&'static str, Vec<u8>)>) -> Self {
        let bench = Self::switched(sources, packages, false);
        bench
            .host
            .begin_book_use_for_test(POLICY_NOW_UNIX_MS)
            .expect("books in use");
        bench
    }

    // Workflow #522 BOOK-RB: the bench with the instance's `scheduling.resource_book.enabled` `on` or
    // not, no book in use yet.
    fn switched(
        sources: &CatalogSources,
        packages: Vec<(&'static str, Vec<u8>)>,
        on: bool,
    ) -> Self {
        let keys: &[&'static str] = if on {
            &[actingcommand_runtime_config::scheduling::RESOURCE_BOOK_ENABLED]
        } else {
            &[]
        };
        Self::with_keys(sources, packages, keys, None)
    }

    // Workflow #522 BOOK-B4b-4b: the bench with each of the instance's resource book switches `keys` on,
    // and `reader` its recognition maintenance package where it is given one; no book in use yet.
    fn with_keys(
        sources: &CatalogSources,
        packages: Vec<(&'static str, Vec<u8>)>,
        keys: &[&'static str],
        reader: Option<Vec<u8>>,
    ) -> Self {
        let root = TempDir::new().expect("tempdir");
        let packages = packages
            .into_iter()
            .map(|(task_id, bytes)| {
                let path = root.path().join(format!("{task_id}.zip"));
                fs::write(&path, bytes).expect("write the package");
                (task_id, path)
            })
            .collect::<BTreeMap<_, _>>();
        if let Some(reader) = reader {
            fs::write(root.path().join(READER), reader).expect("write the recognition package");
        }
        let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
        let state = Arc::new(FakeState::default());
        *state.capture_clock.lock().expect("capture clock") = Some(Arc::clone(&clock));
        let inputs = Arc::new(AtomicUsize::new(0));
        let (seen, captures) = (Arc::clone(&inputs), Arc::clone(&clock));
        *state.pixel_script.lock().expect("pixel script") = Some(Arc::new(
            move |_capture: usize, count: usize| -> Vec<(usize, [u8; 3])> {
                captures.advance(1);
                let home = count <= seen.load(Ordering::Acquire);
                vec![(0, if home { [255, 0, 0] } else { [255, 255, 255] })]
            },
        ));
        let shown = Arc::new(AtomicU64::new(0));
        let instance = instance_id();
        let device = (&state, &shown);
        let host = Self::start(&root, &clock, device, &packages, instance, keys);
        host.activate_policy_catalog(sources)
            .expect("the chain's catalog");
        clock.advance(1_000);
        Self {
            root,
            clock,
            state,
            inputs,
            shown,
            packages,
            approved: Cell::new(false),
            instance,
            keys: keys.to_vec(),
            host: Arc::new(host),
        }
    }

    // A start of the Runtime over `root`: the instance on the fake device `state`, whose OCR shows
    // `shown`, each task's procedure bound to its package, and of the instance's two resource book switches
    // `keys` on. The configuration names both, as every start's does: an instruction sets no key it lacks.
    fn start(
        root: &TempDir,
        clock: &Arc<ManualRuntimeClock>,
        (state, shown): (&Arc<FakeState>, &Arc<AtomicU64>),
        packages: &BTreeMap<&'static str, PathBuf>,
        instance: InstanceId,
        keys: &[&'static str],
    ) -> RuntimeHost {
        let manifest = ProcedureManifest::new(packages.iter().map(|(task_id, path)| {
            ProcedureBinding::new(
                procedure_of(task_id),
                "operation.observe",
                vec!["after_observation".to_owned()],
            )
            .expect("procedure binding")
            .with_package_path(path.to_string_lossy())
        }))
        .expect("procedure manifest");
        let mut manifest_of_config = no_progress_off_manifest(&instance);
        for key in [
            actingcommand_runtime_config::scheduling::RESOURCE_BOOK_ENABLED,
            actingcommand_runtime_config::scheduling::RESOURCE_BOOK_SPENDING,
        ] {
            manifest_of_config
                .parameters
                .push(actingcommand_contract::ConfigParameter {
                    key: actingcommand_runtime_config::instance_key(
                        &crate::failure_identity::identifier_text(&instance),
                        key,
                    ),
                    value: actingcommand_contract::FactScalar::Boolean(keys.contains(&key)),
                    source: actingcommand_contract::ConfigParameterSource::Explicit,
                    settable: false,
                });
        }
        actingcommand_runtime_config::annotate_settable(&mut manifest_of_config.parameters)
            .expect("the switches are in the key table");
        let mut configured = config(root)
            .with_policy_inputs(PolicyInputSnapshot::new(Self::facts(), Self::resources()))
            .with_runtime_clock(clock.clone())
            .with_config_manifest(manifest_of_config)
            .with_procedure_manifest(manifest);
        let reader = root.path().join(READER);
        if reader.exists() {
            let bound = BTreeMap::from([(POLICY_INSTANCE_ALIAS.to_owned(), reader)]);
            configured = configured.with_recognition_packages(bound);
        }
        let provider = FakeProvider::one(POLICY_INSTANCE_ALIAS, instance, Arc::clone(state))
            .with_vision_provider(Arc::new(ShownCount(Arc::clone(shown))))
            .fixture_simulation();
        RuntimeHost::start(configured, Arc::new(provider)).expect("runtime host")
    }

    // Workflow #522 BOOK-B4b-4b: the same instance, packages and switches under another start of the
    // Runtime, a second on.
    fn restarted(self) -> Self {
        let Self {
            root,
            clock,
            state,
            inputs,
            shown,
            packages,
            approved,
            instance,
            keys,
            host,
        } = self;
        let Ok(host) = Arc::try_unwrap(host) else {
            panic!("the host is still shared");
        };
        host.close().expect("close the first host");
        clock.advance(1_000);
        let device = (&state, &shown);
        let host = Self::start(&root, &clock, device, &packages, instance, &keys);
        Self {
            root,
            clock,
            state,
            inputs,
            shown,
            packages,
            approved,
            instance,
            keys,
            host: Arc::new(host),
        }
    }

    // The fixture's facts without a scheduling outcome: the catalog names none.
    fn facts() -> EvaluationFacts {
        let mut facts = policy_facts();
        facts.outcomes.clear();
        facts
    }

    // The configured resources: the host alone, since the pool reads a `ledger_fact`.
    fn resources() -> EvaluationResources {
        let mut resources = policy_resources();
        resources.pools.clear();
        resources
    }

    fn now(&self) -> u64 {
        self.clock.sample().expect("the manual clock").unix_ms
    }

    // A real reading of `resource.neutral_a` holding `value`, published now, before any run: its
    // event's text and when it was observed.
    fn read(&self, value: i64) -> (String, u64) {
        let at = self.now();
        let event = self
            .host
            .publish_fact(policy_reading(KEY_A, value, at))
            .expect("a reading is published");
        (event_text(&event), at)
    }

    fn evaluate(&self) -> PolicyEvaluation {
        let at = self.now();
        self.host
            .evaluate_policy_cycle_with_test_inputs(
                &Self::facts(),
                &Self::resources(),
                EvaluationTime {
                    unix_ms: at,
                    monotonic_ms: at,
                },
                7,
                PolicyTrigger::Recovery,
            )
            .unwrap_or_else(|error| panic!("the cycle at {at}: {error}"))
            .evaluation
            .expect("an evaluated cycle")
    }

    // Five minutes on, evaluates and admits the dispatch of `task_id` with its package, as the
    // scheduler does. The device's counts show `shows`.
    fn admit(&self, task_id: &str, shows: u64) -> (Box<PolicyRunContext>, ContainedTaskRequest) {
        self.clock.advance(5 * MINUTE_MS);
        let judged = intent_of(&self.evaluate(), task_id);
        self.grant(&judged, shows)
    }

    // Admits the intent of `judged` with its task's package, or, of a fact refresh, the instance's
    // recognition maintenance package. The device's counts show `shows`.
    fn grant(
        &self,
        (intent, reasons): &(DispatchIntent, DecisionReasonChain),
        shows: u64,
    ) -> (Box<PolicyRunContext>, ContainedTaskRequest) {
        self.shown.store(shows, Ordering::Release);
        self.inputs.store(
            self.state.input_count.load(Ordering::Acquire),
            Ordering::Release,
        );
        self.host
            .capacity_sampler_for_test()
            .expect("capacity owner")()
        .expect("capacity sample at the admission time");
        if !self.approved.replace(true) {
            record_policy_approval(&self.host, intent);
        }
        let refresh = self
            .host
            .fact_refresh_request(intent)
            .expect("a fact refresh's request");
        let request = refresh.unwrap_or_else(|| {
            let package = &self.packages[intent.task_id.as_str()];
            ContainedTaskRequest::new(package.to_string_lossy().into_owned())
                .expect("contained task request")
        });
        let PolicyDispatchAdmission::Granted { context } = self
            .host
            .admit_scheduled_policy_dispatch(
                intent,
                reasons,
                &policy_context(&self.host, intent),
                &request,
            )
            .expect("policy admission")
        else {
            panic!("expected one policy run context")
        };
        (context, request)
    }

    // Admits, runs and settles the dispatch of `task_id` ([`Self::admit`]); it succeeds.
    fn run(&self, task_id: &str, shows: u64) -> Ran {
        let (context, request) = self.admit(task_id, shows);
        let receipt = self
            .host
            .run_scheduled_contained_task(&context, &request)
            .expect("the scheduled run");
        assert!(succeeded(&receipt), "{task_id}: {receipt:?}");
        self.host
            .complete_scheduled_policy_run(&context, &receipt)
            .expect("the run settles");
        Ran {
            run: Self::text(&context),
            dispatched: context.admission().activity.admitted_at_unix_ms,
            ended: self.now(),
        }
    }

    // Admits and runs the dispatch of `task_id`, a page graph's ([`acts`]), whose guard refuses its
    // tap: it fails. The run's text.
    fn fail(&self, task_id: &str) -> String {
        let (context, request) = self.admit(task_id, 0);
        self.state
            .refuse_guard_capture
            .store(true, Ordering::Release);
        let failed = self
            .host
            .run_scheduled_contained_task(&context, &request)
            .expect_err("the run fails");
        assert_eq!(failed.code(), "contained_task_guard_refused");
        assert!(!failed.is_fatal());
        Self::text(&context)
    }

    // The text of the run `context` is of.
    fn text(context: &PolicyRunContext) -> String {
        let run = serde_json::to_value(context.run_id()).expect("a run's text");
        run.as_str().expect("a run's text").to_owned()
    }

    // Reads the key at 100, on which a run `run-1` booked a loss of 30: that row, in force.
    fn live(&self) -> ResourceBookRow {
        let (event, at) = self.read(100);
        let live = in_force(&event, 100, at, 0, 30, 1, ("run-1", "run-1"), at);
        write_rows(
            &self.host,
            POLICY_INSTANCE_ALIAS,
            "run-1",
            &[(KEY_A, live.clone())],
        );
        live
    }

    fn row(&self) -> ResourceBookRow {
        stored_book(&self.host, POLICY_INSTANCE_ALIAS)
            .row(KEY_A)
            .cloned()
            .expect("the row of a")
    }

    // The row's state, its booked value and the runs booked on it.
    fn booked(&self) -> (ResourceBookState, i64, u32) {
        let row = self.row();
        (row.state, row.value, row.runs)
    }

    // How many package contents a real reading has proved for the key.
    fn proved(&self) -> usize {
        self.host
            .proved_book_contents_for_test(POLICY_INSTANCE_ALIAS, KEY_A)
            .expect("the proofs")
            .len()
    }

    // What the record of `resource.neutral_a` holds now.
    fn record(&self) -> Option<i64> {
        self.host
            .instance_fact_snapshot(InstanceFactContext {
                instance_id: POLICY_INSTANCE_ALIAS.to_owned(),
                server_id: SCHEDULED_SERVER.to_owned(),
                game_id: SCHEDULED_GAME.to_owned(),
            })
            .expect("instance facts")
            .records
            .into_iter()
            .find(|record| record.key == KEY_A)
            .and_then(|record| match record.content {
                FactContent::Inline {
                    value: ContractFactValue::Integer(value),
                } => Some(value),
                _ => None,
            })
    }

    // What the evaluator (BOOK-B4b-3, `covered`) says the pool of the key holds now, by `sources`'
    // catalog: the key's record is `record`; each of `runs`, a task and its run, is the latest dispatch
    // of its task and succeeded, the first of them told a gap of 5 on the pool; the key's row is given
    // as the host left it, `marked` as covering the runs before it or not.
    fn holding(
        &self,
        sources: &CatalogSources,
        record: &BookBase,
        runs: &[(&str, &Ran)],
        marked: bool,
    ) -> NeedHolding {
        let compiled = compile_catalog(sources)
            .unwrap_or_else(|failure| panic!("the catalog: {:?}", failure.diagnostics()));
        let told = Outcome::new(PolicyCode::PolicyDispatchParameters)
            .gaps_remaining([Record::new().effect_index(0_usize).gap_remaining(5_i64)]);
        let mut facts = Self::facts();
        facts.facts.push(ObservedFact {
            scope: ScopeSelector::Instance {
                instance_id: POLICY_INSTANCE_ALIAS.to_owned(),
            },
            fact_key: KEY_A.to_owned(),
            value: FactValue::Integer(record.value.expect("an amount")),
            observed_at_unix_ms: record.observed_at_unix_ms,
            expires_at_unix_ms: None,
            confidence_milli: 1_000,
        });
        facts.tasks = runs
            .iter()
            .map(|(task_id, ran)| TaskRuntimeSnapshot {
                task_id: (*task_id).to_owned(),
                instance_id: POLICY_INSTANCE_ALIAS.to_owned(),
                last_dispatched_unix_ms: Some(ran.dispatched),
                eligible_since_unix_ms: None,
                terminal_state: Some(TaskTerminalState::Succeeded),
                completed_window: None,
                last_duration_ms: None,
                failure_streak: None,
                expected_runtime_ms: None,
                expected_runtime_runs: None,
                clock_owed: false,
            })
            .collect();
        let row = self.row();
        let mut books = GivenBooks::default();
        if let (Some(state), Some(last_run)) = (row_state(&row, record), &row.last_run) {
            let book = GivenBook {
                record_observed_at_unix_ms: record.observed_at_unix_ms,
                state,
            };
            if marked {
                books.give_covering(POLICY_INSTANCE_ALIAS, KEY_A, book, last_run);
            } else {
                books.give(POLICY_INSTANCE_ALIAS, KEY_A, book);
            }
        }
        let mut given = GivenPoolReadings::default();
        given.give_books(books);
        let mut handed = HandedRuns::default();
        let (task_id, first) = runs.first().expect("a run told a gap");
        handed.note_dispatch_at(
            task_id,
            POLICY_INSTANCE_ALIAS,
            &first.run,
            first.dispatched,
            Some(first.ended),
            [&told],
        );
        let now = EvaluationTime {
            unix_ms: self.now(),
            monotonic_ms: self.now(),
        };
        NeedsProjection::new(&compiled, &facts, &given, now, &handed)
            .unwrap_or_else(|error| panic!("the needs' projection: {error}"))
            .holding(POLICY_INSTANCE_ALIAS, POOL)
    }

    fn close(self) {
        assert!(warnings_of(&self.host, UNWRITTEN).is_empty());
        assert!(self.host.fatal_error().expect("runtime health").is_none());
        self.closed().expect("close the host");
    }

    // How the host closes, once nothing a test armed on it holds it any more.
    fn closed(self) -> Result<(), RuntimeHostError> {
        let Ok(host) = Arc::try_unwrap(self.host) else {
            panic!("the host is still shared");
        };
        host.close()
    }
}

// One reading of 100, then two rounds of a chain whose head declares 30, goes to the page and books
// nothing, and whose step, which declares nothing, takes and books it. The head's end leaves a row in
// force on that reading with nothing booked; the step's end books 30 on it, 70 left; the next head
// leaves it as it is and the next step books it down to 40. The key was read once.
#[test]
fn book_chain_e1_one_reading_serves_a_chain_whose_step_spends() {
    let bench = ChainBench::new(
        &chain(false, &[step(STEP, HEAD, false, TAKES)]),
        vec![
            (HEAD, navigates("neutral.chain.head")),
            (STEP, spends("neutral.chain.step")),
        ],
    );
    let (event, at) = bench.read(100);
    bench.run(HEAD, 0);
    let opened = bench.row();
    assert_eq!(
        opened,
        in_force(&event, 100, at, 0, 0, 0, ("", ""), opened.as_of_unix_ms),
        "nothing booked and nothing stopped"
    );

    let first = bench.run(STEP, 0);
    let booked = bench.row();
    assert_eq!(
        booked,
        in_force(
            &event,
            100,
            at,
            0,
            30,
            1,
            (first.run.as_str(), first.run.as_str()),
            booked.as_of_unix_ms,
        )
    );

    bench.run(HEAD, 0);
    assert_eq!(bench.row(), booked, "the next head leaves it as it is");
    let second = bench.run(STEP, 0);
    let again = bench.row();
    assert_eq!(
        again,
        in_force(
            &event,
            100,
            at,
            0,
            60,
            2,
            (first.run.as_str(), second.run.as_str()),
            again.as_of_unix_ms,
        )
    );
    assert_eq!(bench.record(), Some(100), "the one reading");
    bench.close();
}

// The evaluator's own judgement (BOOK-B4b-3, `covered`) of what the host left. The head declares the 5
// its chain gives and was told a gap of 5 on the pool, read at 100; its step gives and books them. On
// the row as it stands after the head alone the pool is unread, as without a book. On the row the step
// left, marked as covering the runs before it, the head is covered: the step set the row, after the
// head had ended, and has succeeded since. The pool holds 105.
#[test]
fn book_chain_e2_the_row_a_step_leaves_covers_its_head() {
    let sources = chain(true, &[step(STEP, HEAD, false, GIVES)]);
    let bench = ChainBench::new(
        &sources,
        vec![
            (HEAD, navigates("neutral.chain.head")),
            (STEP, policy_package("neutral.chain.step", false, true)),
        ],
    );
    let (event, at) = bench.read(100);
    let record = base(&event, 100, at);

    let head = bench.run(HEAD, 0);
    assert_eq!(bench.booked(), (ResourceBookState::InForce, 100, 0));
    let alone = bench.holding(&sources, &record, &[(HEAD, &head)], true);
    assert_eq!(alone, NeedHolding::Unread);
    let step = bench.run(STEP, 0);
    assert_eq!(bench.booked(), (ResourceBookState::InForce, 105, 1));
    let covered = bench.holding(&sources, &record, &[(HEAD, &head), (STEP, &step)], true);
    assert!(
        matches!(covered, NeedHolding::Known { held: 105, .. }),
        "{covered:?}"
    );
    bench.close();
}

// A head that reads the key on its way. The second round's reading (80) is what the first booked: it
// proves the step's package and the head's, and the row opens again on it for the next step. The third
// round's (35) is 15 below the 50 booked, as when a head took some of the key and its package did not
// say so: one Warning `resource_book_drift` by 15, the row ended on that reading by that run, and what
// was proved is taken back. The step after it books nothing on that reading, and the next head's
// reading (5) opens a row again.
#[test]
fn book_chain_e3_what_a_head_took_unsaid_is_found_by_the_next_reading() {
    let bench = ChainBench::new(
        &chain(false, &[step(STEP, HEAD, false, TAKES)]),
        vec![
            (HEAD, policy_package("neutral.chain.head", true, false)),
            (STEP, spends("neutral.chain.step")),
        ],
    );
    let in_force_at = |value: i64, runs: u32| (ResourceBookState::InForce, value, runs);
    bench.read(110);
    bench.run(HEAD, 110);
    assert_eq!(bench.booked(), in_force_at(110, 0), "opened on its reading");
    bench.run(STEP, 0);
    assert_eq!(bench.booked(), in_force_at(80, 1));
    assert_eq!(bench.proved(), 0);

    bench.run(HEAD, 80);
    assert_eq!(bench.booked(), in_force_at(80, 0), "on the next reading");
    // Workflow #522 BOOK-B4b-4a: and that of the head which ran before the step on that row.
    assert_eq!(bench.proved(), 2, "matched");
    assert!(warnings_of(&bench.host, DRIFT).is_empty());
    bench.run(STEP, 0);
    assert_eq!(bench.booked(), in_force_at(50, 1));

    let unsaid = bench.run(HEAD, 35);
    let drifted = bench.row();
    assert_eq!(
        (
            drifted.state,
            drifted
                .end
                .as_ref()
                .map(|end| (end.reason, end.by.as_deref())),
        ),
        (
            ResourceBookState::Ended,
            Some((ResourceBookEndReason::Drift, Some(unsaid.run.as_str())))
        )
    );
    assert_eq!(bench.proved(), 0, "taken back");
    let drifts = warnings_of(&bench.host, DRIFT);
    let [drift] = drifts.as_slice() else {
        panic!("one drift: {drifts:?}");
    };
    assert_eq!(drift.value("drift_by"), Some(&json!(-15)));
    assert_eq!(bench.record(), Some(35), "the reading is the key's record");

    bench.run(STEP, 0);
    assert_eq!(bench.row(), drifted, "nothing is booked on that reading");
    bench.run(HEAD, 5);
    assert_eq!(bench.booked(), in_force_at(5, 0));
    assert_eq!(warnings_of(&bench.host, DRIFT).len(), 1);
    bench.close();
}

// The row `row` as the run `by`, which may have changed the key and books none, ends it, its sums kept.
fn unbooked(row: &ResourceBookRow, by: &str) -> ResourceBookRow {
    stopped(
        row,
        ResourceBookState::Ended,
        ResourceBookEndReason::RunUnbooked,
        Some(by),
    )
}

// 70 of the 100 read is booked in force when a head that declares 30 and books nothing ends. The row is
// as it was where its step declares the key again and books it, and where a step after that one books
// what it gives. Else it ends (`run_unbooked`, by the head), its sums kept, as for any run that may
// have changed the key: a step that books none, or only a gain of the key the head declares a
// consumption of (a claim), one of two that books none, and a step before or after the one that books
// which declares the key again and does not book it, or books it the other way alone. What each step
// does is read from the packages bound to the catalog's tasks and from the catalog; the shapes of a
// chain are `chain_head_hands_on`'s own gate.
#[test]
fn book_chain_e4_a_head_stops_the_row_unless_every_step_it_may_come_to_books() {
    for (case, steps, kept) in [
        (
            "the step declares it again and books",
            vec![step(STEP, HEAD, true, TAKES)],
            true,
        ),
        (
            "a later one books what it gives",
            vec![
                step(STEP, HEAD, false, TAKES),
                step(OTHER, STEP, false, GIVES),
            ],
            true,
        ),
        (
            "the step books none",
            vec![step(STEP, HEAD, false, None)],
            false,
        ),
        (
            "the step only gives",
            vec![step(STEP, HEAD, false, GIVES)],
            false,
        ),
        (
            "one of two books none",
            vec![
                step(STEP, HEAD, false, TAKES),
                step(OTHER, HEAD, false, None),
            ],
            false,
        ),
        (
            "one on the way declares it and books none",
            vec![
                step(OTHER, HEAD, true, None),
                step(STEP, OTHER, false, TAKES),
            ],
            false,
        ),
        (
            "one on the way declares that it takes and books only a gain",
            vec![
                step(OTHER, HEAD, true, GIVES),
                step(STEP, OTHER, false, TAKES),
            ],
            false,
        ),
        (
            "a later one declares it and books none",
            vec![
                step(STEP, HEAD, false, TAKES),
                step(OTHER, STEP, true, None),
            ],
            false,
        ),
    ] {
        let mut packages = vec![(HEAD, navigates("neutral.chain.head"))];
        packages.extend(steps.iter().map(|step| {
            let package_id = step.id.replace("fixture.", "neutral.chain.");
            let bytes = step.books.map_or_else(
                || navigates(&package_id),
                |direction| moves(&package_id, direction),
            );
            (step.id, bytes)
        }));
        let bench = ChainBench::new(&chain(false, &steps), packages);
        let live = bench.live();
        let head = bench.run(HEAD, 0);
        let expected = if kept {
            live
        } else {
            unbooked(&live, &head.run)
        };
        assert_eq!(bench.row(), expected, "{case}");
        bench.close();
    }
}

// The same row, before a step that books what the head declares. That the head's package books nothing
// does not say that the head took nothing: one that completed its package's designated effect, one that
// failed, and one whose package may go round, though this run did not, each end the row as a run that
// changed the key and did not book it.
#[test]
fn book_chain_e5_a_head_that_did_more_than_go_to_the_page_stops_the_row() {
    let package_id = "neutral.chain.head";
    for (case, head, fails) in [
        ("it did what it is for", acts(package_id, false), false),
        ("it failed", acts(package_id, false), true),
        ("it may go round", goes_round(package_id), false),
    ] {
        let bench = ChainBench::new(
            &chain(false, &[step(STEP, HEAD, false, TAKES)]),
            vec![(HEAD, head), (STEP, spends("neutral.chain.step"))],
        );
        let live = bench.live();
        let by = if fails {
            bench.fail(HEAD)
        } else {
            bench.run(HEAD, 0).run
        };
        assert_eq!(bench.row(), unbooked(&live, &by), "{case}");
        bench.close();
    }
}

// On an instance that holds no book, a head reads the key (110) on its way and then completes its
// designated effect. It may have taken some after it read: an ended row on its reading, by the head,
// keeps the step after it from opening one there, as after a run that books the key and did not.
#[test]
fn book_chain_e6_what_a_head_read_before_it_did_more_opens_no_row() {
    let bench = ChainBench::new(
        &chain(false, &[step(STEP, HEAD, false, TAKES)]),
        vec![
            (HEAD, acts("neutral.chain.head", true)),
            (STEP, spends("neutral.chain.step")),
        ],
    );
    bench.read(120);
    let head = bench.run(HEAD, 110);
    let kept = bench.row();
    assert_eq!(
        (kept.base_value, kept.runs, &kept),
        (110, 0, &unbooked(&kept, &head.run)),
        "on the head's own reading"
    );
    bench.run(STEP, 0);
    assert_eq!(bench.row(), kept, "the step books nothing on that reading");
    bench.close();
}
