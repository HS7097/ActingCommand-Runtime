// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 BOOK-B6 (contracts/resource-readings.md, "Bookings", "The Lab's checks"; the
// coordinator's rulings of 12-20): `standard-pack check` and `package bundle --schedule` list the
// bookings the packages of a game root declare (`resource_bookings`) and warn, refusing nothing, of
// a booked key no reading mark reads (`standard_pack_booking_key_unread`) and of a rule whose whole
// amount of a pool is not the one its package books once per run
// (`standard_pack_booking_amount_differs`), then of each booking whose turns cannot be counted
// (`standard_pack_booking_turns_uncounted`).
// - `book_b6_c1_the_check_lists_each_booking_and_warns_of_none_that_is_read_and_agrees`;
// - `book_b6_c2_a_booked_key_nothing_reads_is_warned_of_once_per_package`;
// - `book_b6_c3_a_mark_of_the_package_or_of_its_server_s_reader_reads_the_key`;
// - `book_b6_c4_a_rule_whose_amount_is_not_the_booked_one_is_warned_of`;
// - `book_b6_c5_amounts_that_agree_or_say_nothing_of_one_run_are_not_warned_of`;
// - `book_b6_c6_an_amount_taken_from_the_catalog_is_named_there`;
// - `book_b6_c7_a_root_that_books_nothing_answers_as_before`;
// - `book_b6_b1_package_bundle_with_a_schedule_lists_and_warns_and_writes`.
// Neutral fixtures only: game `neutral`, source packages of a 64x24 display; no device, no Runtime,
// no clock read.

use crate::gate_503_spc1::{GAME, SERVER, hourly, outcome, rule};
use crate::{
    PackageBundleRequest, PackageBundleResponse, StandardPackBooking, StandardPackCheckRequest,
    StandardPackCheckResponse, StandardPackRootFiles, check_standard_pack_root, package_bundle,
};
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{BundleMaintenance, MaintenanceUse};
use actingcommand_policy::CATALOG_BUSINESS_SUBSYSTEM;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// The package that books, and the package that only reads.
const BOOKER: &str = "neutral.book.booker";
const READER: &str = "neutral.book.reader";
/// The end on `page_b` the package books.
const COMPLETED: &str = "completed";
/// The two keys booked, and the pool that reads each.
const KEY_A: &str = "resource.neutral_a";
const KEY_B: &str = "inventory.neutral_b";
const POOL_A: &str = "pool.neutral_a";
const POOL_B: &str = "pool.neutral_b";

fn write_json(path: &Path, value: &Value) {
    fs::create_dir_all(path.parent().expect("a parent")).expect("a directory");
    fs::write(path, serde_json::to_vec_pretty(value).expect("JSON")).expect("a file");
}

/// How the package takes its turns: one, a capped effect, or a number set on a page.
enum Turns {
    Once,
    Repeat(Value),
    Presses(&'static str),
}

/// One package of a game root, reading `marks` on `page_b` and booking `bookings`.
struct Pack {
    package_id: &'static str,
    server: &'static str,
    marks: Vec<&'static str>,
    bookings: Vec<Value>,
    turns: Turns,
}

/// [`BOOKER`] on [`SERVER`], booking `bookings` and reading `marks` itself.
fn booker(bookings: Vec<Value>, marks: &[&'static str]) -> Pack {
    Pack {
        package_id: BOOKER,
        server: SERVER,
        marks: marks.to_vec(),
        bookings,
        turns: Turns::Once,
    }
}

/// [`READER`] on `server`, reading `marks` and booking nothing.
fn reader(server: &'static str, marks: &[&'static str]) -> Pack {
    Pack {
        package_id: READER,
        server,
        marks: marks.to_vec(),
        bookings: Vec::new(),
        turns: Turns::Once,
    }
}

impl Pack {
    fn write(&self, directory: &Path) {
        let rect = |x: u32, y: u32, width: u32, height: u32| json!({"mode": "rect", "rect": {"x": x, "y": y, "width": width, "height": height}});
        let probe = |page: &str, expected: [u8; 3]| json!({"id": format!("{page}_colour"), "region": rect(0, 0, 1, 1), "expected": expected});
        let tap = |id: &str, from: &str, to: &str| {
            json!({
                "id": id, "from": from, "to": to,
                "click": {"kind": "point", "x": 1, "y": 0},
                "unguarded_trusted_coordinate": true, "retryable": false
            })
        };
        let mut task = json!({
            "schema_version": "0.9",
            "task_id": "task",
            "game": GAME,
            "server_scope": [self.server],
            "locale": "en-US",
            "goal": "BOOK-B6 fixture",
            "coordinate_space": {"width": 64, "height": 24},
            "defaults": {"template_threshold": 0.9, "color_max_distance": 0.0},
            "color_probes": [probe("home", [0, 0, 255]), probe("page_b", [255, 0, 0])],
            "page_rules": {
                "home": {"required": ["home_colour"]},
                "page_b": {"required": ["page_b_colour"]}
            },
            "entry_page": "home",
            "target_page": "page_b",
            "operations": [tap("go", "home", "page_b")],
            "scheduling_outcome": {"mappings": [
                {"outcome_key": COMPLETED, "effect": "no_designated_effect",
                 "terminal_pages": ["page_b"]}
            ]}
        });
        let (mode, max_steps) = match &self.turns {
            Turns::Once => ("navigable_route", 2),
            Turns::Repeat(cap) => {
                task["operations"] =
                    json!([tap("go", "home", "home"), tap("leave", "home", "page_b")]);
                task["scheduling_outcome"] = json!({
                    "designated_effects": [{"operation_id": "go", "max_repeats": cap}],
                    "mappings": [
                        {"outcome_key": COMPLETED, "effect": "designated_effect_completed",
                         "terminal_pages": ["page_b"]},
                        {"outcome_key": "nothing", "effect": "no_designated_effect",
                         "terminal_pages": ["page_b"]}
                    ]
                });
                ("navigable_route", 4)
            }
            Turns::Presses(key) => {
                task["color_probes"]
                    .as_array_mut()
                    .expect("probes")
                    .push(probe("list", [255, 255, 0]));
                task["page_rules"]["list"] = json!({"required": ["list_colour"]});
                let mut plus = tap("plus", "list", "list");
                plus["presses"] = json!({"fact_key": key});
                task["operations"] = json!([
                    tap("open", "home", "list"),
                    plus,
                    tap("go", "list", "page_b")
                ]);
                task["max_steps"] = json!(3);
                ("linear_steps", 3)
            }
        };
        if !self.marks.is_empty() {
            let targets = (0..self.marks.len()).map(|index| {
                json!({
                    "id": format!("count/{index}"), "region": rect(34, 2, 12, 8),
                    "languages": ["en"], "timeout_ms": 1000, "match_mode": "exact",
                    "expected": ["7"], "case_sensitive": false, "minimum_confidence": 0.9,
                    "model_ref": "neutral-ocr",
                    "model_sha256": "1111111111111111111111111111111111111111111111111111111111111111"
                })
            });
            let readings = self.marks.iter().enumerate().map(|(index, fact_key)| {
                json!({
                    "id": format!("read_{index}"), "fact_key": fact_key, "page_id": "page_b",
                    "target_id": format!("count/{index}"), "trim": "whitespace_v1",
                    "value": {"type": "unsigned_integer", "min": 0, "max": 100_000},
                    "minimum_confidence_milli": 900, "valid_for_ms": 60_000
                })
            });
            task["ocr_targets"] = targets.collect();
            task["resource_readings"] = readings.collect();
        }
        if !self.bookings.is_empty() {
            task["resource_bookings"] = json!(self.bookings);
        }
        for (path, value) in [
            (
                "control.json",
                json!({
                    "schema_version": "Lab-1y.control.v2",
                    "package_id": self.package_id,
                    "execution_mode": mode,
                    "game": GAME,
                    "server": self.server,
                    "resolution": {"width": 64, "height": 24},
                    "entry_task_id": "task",
                    "capture_interval_ms": 10,
                    "step_timeout_ms": 600,
                    "timeout_ms": 8000,
                    "max_steps": max_steps
                }),
            ),
            (
                "resources/operations/resources.json",
                json!({"schema_version": "1.0", "resources": [], "resource_count": 0}),
            ),
            ("resources/operations/task/task.json", task),
        ] {
            write_json(&directory.join(path), &value);
        }
    }
}

/// A booking of [`COMPLETED`] counted once per run.
fn per_run(id: &str, fact_key: &str, direction: &str, amount: u64) -> Value {
    json!({"id": id, "fact_key": fact_key, "direction": direction, "amount": amount,
           "per": "run", "on_outcomes": [COMPLETED], "max_runs": 8})
}

/// A booking of [`COMPLETED`] counted per confirmation of `go`.
fn per_go(id: &str, fact_key: &str, direction: &str, amount: u64) -> Value {
    let mut booking = per_run(id, fact_key, direction, amount);
    booking["per"] = json!({"operation_id": "go"});
    booking
}

/// An installed game root `<temporary>/packages/neutral/`: `bundle.json` with `packs` and, when
/// `declared`, [`READER`] as the recognition maintenance package of its server; `schedule.json`
/// when given.
fn installed(packs: &[Pack], declared: bool, schedule: Option<&Value>) -> (TempDir, PathBuf) {
    let temp = TempDir::new().expect("temporary directory");
    let game_root = temp.path().join("packages").join(GAME);
    let mut listed = Vec::new();
    let mut maintenance = Vec::new();
    for pack in packs {
        pack.write(&game_root.join(pack.package_id));
        listed.push(json!({
            "package_id": pack.package_id, "server": pack.server, "entry_task_id": "task",
            "path": format!("packs/{}", pack.package_id), "file_count": 3, "byte_count": 64
        }));
        if declared && pack.package_id == READER {
            maintenance.push(
                json!({"package_id": READER, "server": pack.server, "uses": ["recognition"]}),
            );
        }
    }
    let mut bundle =
        json!({"schema_version": "actingcommand.bundle.v4", "game": GAME, "packs": listed});
    if declared {
        bundle["maintenance"] = json!(maintenance);
    }
    write_json(&game_root.join("bundle.json"), &bundle);
    if let Some(schedule) = schedule {
        write_json(&game_root.join("schedule.json"), schedule);
    }
    (temp, game_root)
}

fn check(game_root: &Path) -> StandardPackCheckResponse {
    let checked = check_standard_pack_root(StandardPackCheckRequest {
        root: game_root.to_path_buf(),
    })
    .unwrap_or_else(|error| panic!("the root is checked: {}: {}", error.code, error.message));
    assert_eq!(checked.status, "checked");
    checked
}

/// The effect of one run on `pool`, `quantity` its members that say how much.
fn effect(pool: &str, direction: &str, quantity: &Value) -> Value {
    let mut effect = json!({"pool_id": pool, "direction": direction,
                            "observation_source": "scan_verified", "confidence_milli": 1000});
    for (name, value) in quantity.as_object().into_iter().flatten() {
        effect[name] = value.clone();
    }
    effect
}

fn units(amount: u64) -> Value {
    json!({"amount": amount})
}

/// `schedule.json` with one rule of [`BOOKER`] consuming `consumes` and producing `produces`, and
/// the pools of the two keys; [`READER`] has no rule.
fn schedule(consumes: Vec<Value>, produces: Vec<Value>) -> Value {
    let pool = |id: &str, fact_key: &str| {
        json!({
            "id": id,
            "capacity": 1000,
            "projection": {"kind": "none"},
            "observation": {"kind": "fact", "fact_key": fact_key},
            "value_source": {"kind": "ledger_fact", "minimum_confidence_milli": 500},
            "group_delay": {"minimum_delay_ms": 60_000, "maximum_delay_ms": 300_000},
            "valuation": {"name": "Fixture", "unit": "unit", "scale": 1, "base_weight_milli": 1000}
        })
    };
    let mut own = rule(
        BOOKER,
        hourly(),
        outcome(&format!("{BOOKER}.rule"), COMPLETED),
    );
    own["consumes"] = json!(consumes);
    own["produces"] = json!(produces);
    json!({
        "schema_version": "actingcommand.schedule.v1",
        "rules": [own],
        "pools": [pool(POOL_A, KEY_A), pool(POOL_B, KEY_B)]
    })
}

/// The booking warnings among `warnings`, in their order, each its code and its values, a
/// `path` by its file name.
fn told(warnings: &[Outcome]) -> Vec<Value> {
    warnings
        .iter()
        .filter(|warning| {
            warning.is(SharedCode::StandardPackBookingKeyUnread)
                || warning.is(SharedCode::StandardPackBookingAmountDiffers)
                || warning.is(SharedCode::StandardPackBookingTurnsUncounted)
        })
        .map(|warning| {
            let mut values = json!(warning.values());
            if let Some(path) = warning.value("path").and_then(Value::as_str) {
                let file = Path::new(path).file_name().and_then(|name| name.to_str());
                values["path"] = json!(file.expect("a file name"));
            }
            json!({"code": warning.code().as_str(), "values": values})
        })
        .collect()
}

/// The warning of [`BOOKER`]'s booking `index`, whose key `fact_key` nothing reads.
fn unread(index: usize, fact_key: &str) -> Value {
    json!({"code": "standard_pack_booking_key_unread", "values": {
        "game": GAME, "package_id": BOOKER, "server": SERVER, "fact_key": fact_key,
        "json_pointer": format!("/resource_bookings/{index}/fact_key")
    }})
}

fn uncounted(index: usize, fact_key: &str) -> Value {
    json!({"code": "standard_pack_booking_turns_uncounted", "values": {
        "game": GAME, "package_id": BOOKER, "server": SERVER, "fact_key": fact_key,
        "json_pointer": format!("/resource_bookings/{index}/per")
    }})
}

/// The warning of [`BOOKER`]'s rule, which writes `effect_amount` of `pool` at `pointer` of `file`
/// while the package books `booked_amount` of the pool's key.
fn differs(file: &str, pointer: &str, pool: &str, booked_amount: u64, effect_amount: u64) -> Value {
    let fact_key = if pool == POOL_A { KEY_A } else { KEY_B };
    json!({"code": "standard_pack_booking_amount_differs", "values": {
        "game": GAME, "path": file, "json_pointer": pointer,
        "task_id": format!("{BOOKER}.rule"), "package_id": BOOKER, "pool_id": pool,
        "fact_key": fact_key, "booked_amount": booked_amount, "effect_amount": effect_amount
    }})
}

/// `bookings` of [`BOOKER`] as an answer lists them for the ordinary one-turn package.
fn listed(bookings: &[Value]) -> Value {
    bookings
        .iter()
        .map(|booking| {
            let mut entry = booking.clone();
            entry["package_id"] = json!(BOOKER);
            entry["turn_counting"] = json!("countable");
            entry
        })
        .collect()
}

fn answered(bookings: &[StandardPackBooking]) -> Value {
    serde_json::to_value(bookings).expect("the bookings")
}

/// The bookings of [`BOOKER`] most cases use: 30 of [`KEY_A`] spent and 5 of [`KEY_B`] gained, each
/// once per run.
fn spent_and_got() -> Vec<Value> {
    vec![
        per_run("spent", KEY_A, "consume", 30),
        per_run("got", KEY_B, "gain", 5),
    ]
}

/// What [`BOOKER`]'s one rule, checked beside a reader of both keys, is told of `bookings`.
fn told_of(bookings: Vec<Value>, consumes: Vec<Value>, produces: Vec<Value>) -> Vec<Value> {
    let schedule = schedule(consumes, produces);
    let packs = [booker(bookings, &[]), reader(SERVER, &[KEY_A, KEY_B])];
    let (_temp, game_root) = installed(&packs, true, Some(&schedule));
    told(&check(&game_root).warnings)
}

// Two bookings, one per confirmation of an operation and one per run, whose keys the server's
// recognition maintenance package reads and whose rule writes the booked amount of the second: the
// answer lists both as declared, each beside its package, and warns of neither.
#[test]
fn book_b6_c1_the_check_lists_each_booking_and_warns_of_none_that_is_read_and_agrees() {
    let bookings = vec![
        per_go("spent", KEY_A, "consume", 30),
        per_run("got", KEY_B, "gain", 5),
    ];
    let schedule = schedule(
        vec![effect(POOL_A, "consume", &units(30))],
        vec![effect(POOL_B, "produce", &units(5))],
    );
    let packs = [
        booker(bookings.clone(), &[]),
        reader(SERVER, &[KEY_A, KEY_B]),
    ];
    let (_temp, game_root) = installed(&packs, true, Some(&schedule));

    let checked = check(&game_root);

    assert_eq!(answered(&checked.resource_bookings), listed(&bookings));
    assert_eq!(told(&checked.warnings), Vec::<Value>::new());
}

// A root whose packages read neither key: one warning per key, at its first booking (the key booked
// twice is told once), without `schedule.json` as with it; the root is checked and the bookings
// listed all the same.
#[test]
fn book_b6_c2_a_booked_key_nothing_reads_is_warned_of_once_per_package() {
    let bookings = vec![
        per_go("spent", KEY_A, "consume", 30),
        per_run("fee", KEY_A, "consume", 2),
        per_run("got", KEY_B, "gain", 5),
    ];
    let agreeing = schedule(Vec::new(), vec![effect(POOL_B, "produce", &units(5))]);
    for schedule in [None, Some(&agreeing)] {
        let (_temp, game_root) = installed(&[booker(bookings.clone(), &[])], false, schedule);
        let checked = check(&game_root);
        assert_eq!(
            told(&checked.warnings),
            vec![unread(0, KEY_A), unread(2, KEY_B)]
        );
        assert_eq!(answered(&checked.resource_bookings), listed(&bookings));
    }

    // Counting rows 2-5, without a schedule. Two entries of the same key may differ:
    // a cap allows the confirmation of go to count where a booking per run cannot.
    // Setting the number on one page by a stored fact leaves neither countable.
    let dispatch = "session.dispatch.schedule.run_cap";
    let stored = "session.example.collect.remaining";
    let always = "countable";
    let limited = "policy_one_turn_only";
    let never = "uncountable";
    for (turns, by_go, by_run, uncounted_entries) in [
        (Turns::Repeat(json!(1)), always, always, vec![]),
        (Turns::Repeat(json!(2)), always, never, vec![1, 2]),
        (
            Turns::Repeat(json!({"fact_key": dispatch})),
            always,
            limited,
            vec![],
        ),
        (
            Turns::Repeat(json!({"fact_key": stored})),
            always,
            never,
            vec![1, 2],
        ),
        (Turns::Presses(dispatch), limited, limited, vec![]),
        (Turns::Presses(stored), never, never, vec![0, 1, 2]),
    ] {
        let mut pack = booker(bookings.clone(), &[]);
        pack.turns = turns;
        let (_temp, game_root) = installed(&[pack], false, None);
        let checked = check(&game_root);
        let mut expected = listed(&bookings);
        expected[0]["turn_counting"] = json!(by_go);
        expected[1]["turn_counting"] = json!(by_run);
        expected[2]["turn_counting"] = json!(by_run);
        assert_eq!(answered(&checked.resource_bookings), expected);
        let mut warnings = vec![unread(0, KEY_A), unread(2, KEY_B)];
        for index in uncounted_entries {
            warnings.push(uncounted(index, if index == 2 { KEY_B } else { KEY_A }));
        }
        assert_eq!(told(&checked.warnings), warnings);
    }
}

// Who reads a key: a mark of the package itself or one of the recognition maintenance package its
// server declares. A package that reads it and that `bundle.json` declares for nothing, or for
// another server, does not.
#[test]
fn book_b6_c3_a_mark_of_the_package_or_of_its_server_s_reader_reads_the_key() {
    let both = [KEY_A, KEY_B];
    let neither = vec![unread(0, KEY_A), unread(1, KEY_B)];
    let cases = [
        (
            "the package's own marks",
            booker(spent_and_got(), &both),
            None,
            Vec::new(),
        ),
        (
            "the server's reader",
            booker(spent_and_got(), &[]),
            Some((reader(SERVER, &both), true)),
            Vec::new(),
        ),
        (
            "one key each",
            booker(spent_and_got(), &[KEY_A]),
            Some((reader(SERVER, &[KEY_B]), true)),
            Vec::new(),
        ),
        (
            "a reader of one key",
            booker(spent_and_got(), &[]),
            Some((reader(SERVER, &[KEY_A]), true)),
            vec![unread(1, KEY_B)],
        ),
        (
            "a reader declared for nothing",
            booker(spent_and_got(), &[]),
            Some((reader(SERVER, &both), false)),
            neither.clone(),
        ),
        (
            "another server's reader",
            booker(spent_and_got(), &[]),
            Some((reader("other", &both), true)),
            neither,
        ),
    ];
    for (case, own, other, expected) in cases {
        let mut packs = vec![own];
        let declared = other.as_ref().is_some_and(|(_, declared)| *declared);
        packs.extend(other.map(|(pack, _)| pack));
        let (_temp, game_root) = installed(&packs, declared, None);
        assert_eq!(told(&check(&game_root).warnings), expected, "{case}");
    }
}

// The rule writes 20 spent where its package books 30, and 6 gained where it books 5: one warning
// per side at the amount in `schedule.json`, held rule or not; the root is checked.
#[test]
fn book_b6_c4_a_rule_whose_amount_is_not_the_booked_one_is_warned_of() {
    let expected = vec![
        differs(
            "schedule.json",
            "/rules/0/consumes/0/amount",
            POOL_A,
            30,
            20,
        ),
        differs("schedule.json", "/rules/0/produces/0/amount", POOL_B, 5, 6),
    ];
    let mut schedule = schedule(
        vec![effect(POOL_A, "consume", &units(20))],
        vec![effect(POOL_B, "produce", &units(6))],
    );
    for held in [false, true] {
        if held {
            schedule["held"] =
                json!([{"package_id": BOOKER, "reason": "Fixture: waits for its first trial."}]);
        }
        let packs = [
            booker(spent_and_got(), &[]),
            reader(SERVER, &[KEY_A, KEY_B]),
        ];
        let (_temp, game_root) = installed(&packs, true, Some(&schedule));
        let checked = check(&game_root);
        assert_eq!(told(&checked.warnings), expected, "held: {held}");
        assert_eq!(
            answered(&checked.resource_bookings),
            listed(&spent_and_got())
        );
    }
}

// What is not told: the same amounts, in one entry or in two of the pool that add up; a booking
// counted per confirmation, alone or beside one of the run on the same side; an amount pending or
// in thousandths; a side the rule does not name the pool on. A booking of the other side beside the
// run's keeps the comparison.
#[test]
fn book_b6_c5_amounts_that_agree_or_say_nothing_of_one_run_are_not_warned_of() {
    let spend = |quantity: Value| vec![effect(POOL_A, "consume", &quantity)];
    let run = || vec![per_run("spent", KEY_A, "consume", 30)];
    for (case, bookings, consumes, produces) in [
        ("the same amount", run(), spend(units(30)), Vec::new()),
        (
            "two entries that add up",
            run(),
            vec![
                effect(POOL_A, "consume", &units(10)),
                effect(POOL_A, "consume", &units(20)),
            ],
            Vec::new(),
        ),
        (
            "a booking per confirmation",
            vec![per_go("spent", KEY_A, "consume", 30)],
            spend(units(90)),
            Vec::new(),
        ),
        (
            "a booking per confirmation beside the run's",
            vec![
                per_run("fee", KEY_A, "consume", 2),
                per_go("spent", KEY_A, "consume", 30),
            ],
            spend(units(32)),
            Vec::new(),
        ),
        (
            "an amount pending",
            run(),
            spend(json!({"amount": "pending"})),
            Vec::new(),
        ),
        (
            "an amount in thousandths",
            run(),
            spend(json!({"expected_amount_milli": 20_500})),
            Vec::new(),
        ),
        (
            "the pool named on the other side only",
            run(),
            Vec::new(),
            vec![effect(POOL_A, "produce", &units(20))],
        ),
        ("the pool not named", run(), Vec::new(), Vec::new()),
    ] {
        assert_eq!(
            told_of(bookings, consumes, produces),
            Vec::<Value>::new(),
            "{case}"
        );
    }
    let bookings = vec![
        per_run("spent", KEY_A, "consume", 30),
        per_go("back", KEY_A, "gain", 1),
    ];
    assert_eq!(
        told_of(bookings, spend(units(20)), Vec::new()),
        vec![differs(
            "schedule.json",
            "/rules/0/consumes/0/amount",
            POOL_A,
            30,
            20
        )]
    );
}

// A file that names `catalog_business` takes its rules' amounts from the root's
// `pack-catalog.json`: they are compared as the composer takes them, and the warning names the
// amount there.
#[test]
fn book_b6_c6_an_amount_taken_from_the_catalog_is_named_there() {
    let mut schedule = schedule(Vec::new(), Vec::new());
    schedule["requires"] = json!([CATALOG_BUSINESS_SUBSYSTEM]);
    let own = schedule["rules"][0].as_object_mut().expect("the rule");
    own.remove("consumes");
    own.remove("produces");
    let packs = [
        booker(spent_and_got(), &[]),
        reader(SERVER, &[KEY_A, KEY_B]),
    ];
    let (_temp, game_root) = installed(&packs, true, Some(&schedule));
    write_json(
        &game_root.join("pack-catalog.json"),
        &json!({
            "schema_version": "actingcommand.pack-catalog.v2",
            "game": GAME,
            "packs": [{
                "package_id": BOOKER,
                "consumes": [effect(POOL_A, "consume", &units(20))],
                "produces": [effect(POOL_B, "produce", &units(5))]
            }]
        }),
    );

    assert_eq!(
        told(&check(&game_root).warnings),
        vec![differs(
            "pack-catalog.json",
            "/packs/0/consumes/0/amount",
            POOL_A,
            30,
            20
        )]
    );
}

// A root whose packages book nothing, its rule's amounts those of the cases above: neither warning,
// and no member of the answer beside those it had, in their order.
#[test]
fn book_b6_c7_a_root_that_books_nothing_answers_as_before() {
    let schedule = schedule(
        vec![effect(POOL_A, "consume", &units(20))],
        vec![effect(POOL_B, "produce", &units(6))],
    );
    let packs = [booker(Vec::new(), &[]), reader(SERVER, &[KEY_A, KEY_B])];
    let (_temp, game_root) = installed(&packs, true, Some(&schedule));

    let checked = check(&game_root);

    assert_eq!(told(&checked.warnings), Vec::<Value>::new());
    let line = serde_json::to_string(&checked).expect("the answer");
    let models = serde_json::to_string(&checked.models).expect("the models");
    let catalog = serde_json::to_string(&checked.catalog).expect("the catalog note");
    assert!(
        line.ends_with(&format!(r#","models":{models},"catalog":{catalog}}}"#)),
        "{line}"
    );
    assert!(!line.contains("resource_bookings"), "{line}");
}

/// `package bundle` of `packs`, [`READER`] among them declared the recognition maintenance package,
/// with `schedule` as its `--schedule` when given, else with a `--display-layout` alone.
fn bundle(
    packs: &[Pack],
    schedule: Option<&Value>,
    deferred: bool,
) -> (TempDir, PackageBundleResponse) {
    let temp = TempDir::new().expect("temporary directory");
    let applications = temp.path().join("applications.json");
    write_json(
        &applications,
        &json!({
            "schema_version": "actingcommand.applications.v1",
            "game": GAME,
            "servers": {SERVER: {"application_id": "com.example.neutral", "label": "Test"}}
        }),
    );
    let packs_root = temp.path().join("sources");
    let mut maintenance = Vec::new();
    for pack in packs {
        pack.write(&packs_root.join(pack.package_id));
        if pack.package_id == READER {
            maintenance.push(BundleMaintenance {
                package_id: READER.to_owned(),
                server: pack.server.to_owned(),
                uses: vec![MaintenanceUse::Recognition],
            });
        }
    }
    let mut root_files = StandardPackRootFiles::default();
    if let Some(schedule) = schedule {
        let file = temp.path().join("schedule.json");
        write_json(&file, schedule);
        root_files.schedule = Some(file);
    } else {
        let file = temp.path().join("display-layout.json");
        write_json(
            &file,
            &json!({
                "schema_version": "actingcommand.display-layout.v1",
                "game": GAME,
                "scale": {"by": "height", "area": "screen"},
                "anchor_area": "screen",
                "correction": {"radius_px": 0}
            }),
        );
        root_files.display_layout = Some(file);
    }
    let request = PackageBundleRequest {
        applications,
        packs_root,
        out: temp.path().join("bundle"),
        source: None,
        maintenance: Some(maintenance),
        root_files,
    };
    let written = if deferred {
        crate::package_directory::package_bundle_with(
            request,
            crate::standard_pack_check::RuleOutcomes::Deferred,
        )
    } else {
        package_bundle(request)
    }
    .unwrap_or_else(|error| panic!("the bundle is written: {}: {}", error.code, error.message));
    assert_eq!(written.status, "written");
    (temp, written)
}

// `package bundle --schedule`: the bundle is written with the bookings listed as the check lists
// them, a key the declared reader does not read and an amount that is not the booked one warned of;
// without `--schedule`, or when no pack books, its answer has no such member and no such warning.
#[test]
fn book_b6_b1_package_bundle_with_a_schedule_lists_and_warns_and_writes() {
    let schedule = schedule(
        vec![effect(POOL_A, "consume", &units(20))],
        vec![effect(POOL_B, "produce", &units(5))],
    );
    let books = [booker(spent_and_got(), &[]), reader(SERVER, &[KEY_A])];
    let (_temp, written) = bundle(&books, Some(&schedule), false);
    assert_eq!(
        answered(&written.resource_bookings),
        listed(&spent_and_got())
    );
    assert_eq!(
        told(&written.warnings),
        vec![
            unread(1, KEY_B),
            differs(
                "schedule.json",
                "/rules/0/consumes/0/amount",
                POOL_A,
                30,
                20
            )
        ]
    );

    // A cap above one makes both per-run bookings uncountable. Both entries are listed,
    // with their own pointers after the original warnings, unless the root check will warn.
    let mut capped = booker(spent_and_got(), &[]);
    capped.turns = Turns::Repeat(json!(2));
    let capped = [capped, reader(SERVER, &[KEY_A])];
    let mut expected = listed(&spent_and_got());
    expected[0]["turn_counting"] = json!("uncountable");
    expected[1]["turn_counting"] = json!("uncountable");
    let mut warnings = told(&written.warnings);
    warnings.extend([uncounted(0, KEY_A), uncounted(1, KEY_B)]);
    let (_temp, written) = bundle(&capped, Some(&schedule), false);
    assert_eq!(answered(&written.resource_bookings), expected);
    assert_eq!(told(&written.warnings), warnings);
    let (_temp, deferred) = bundle(&capped, Some(&schedule), true);
    assert_eq!(answered(&deferred.resource_bookings), expected);
    assert!(told(&deferred.warnings).is_empty());

    let plain = [booker(Vec::new(), &[]), reader(SERVER, &[KEY_A])];
    for (packs, schedule) in [(&books, None), (&plain, Some(&schedule))] {
        let (_temp, written) = bundle(packs, schedule, false);
        assert_eq!(told(&written.warnings), Vec::<Value>::new());
        let answer = serde_json::to_value(&written).expect("the answer");
        assert!(answer.get("resource_bookings").is_none(), "{answer}");
    }
}
