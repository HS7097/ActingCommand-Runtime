// SPDX-License-Identifier: AGPL-3.0-only

// Realtime S1 (the coordinator's rulings of 12-20; contracts/package-reference.md, "Standard
// package root", `realtime.json`): `package bundle --realtime` and `standard-pack check` hold a game
// root's `realtime.json` to the packages it names, each read by the Runtime's metadata reader.
//
// - An accepted file is laid beside `bundle.json` byte for byte, the installed root's check lists
//   it among its root files, and neither tool warns of a package that recognises in one frame
//   without a model.
// - A file that names a page, a target or a box its package does not have, a package of another
//   server that is not `recognize_only` whose pause follows a target that gives no box to press,
//   and a package `bundle.json` does not list: `package bundle` refuses the bundle with the first
//   problem (`standard_pack_root_invalid`), naming every one, and writes no `--out`;
//   `standard-pack check` warns of each, in file order, and checks the root.
// - A package whose recognition pack reads with a model is warned of by both tools
//   (`package_bundle_realtime_model`), and nothing is refused.
//
// A synthetic `neutral` game, server `test`, 16x9. Each page is told by the colour of the first
// pixel, a colour probe `<page>_colour`; the realtime package recognises `battle_field`,
// `battle_paused` and `result`. Realtime S3 fix round 1 (the coordinator's rulings of 12-20 on S3,
// item 7): a colour probe declares no `click`, so it gives a realtime click no box to press, the
// judgement the Runtime's judgement reads too (`realtime_target_boxless`).

use crate::{
    PackageBundleRequest, PackageBundleResponse, StandardPackCheckRequest,
    StandardPackCheckResponse, StandardPackRootFiles, check_standard_pack_root, package_bundle,
};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{LabError, LabResult};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

const GAME: &str = "neutral";
const SERVER: &str = "test";
/// The `recognize_only` package the realtime declaration names.
const REALTIME_PACK: &str = "neutral.test.realtime";
/// A `navigable_route` package of the game.
const ROUTE_PACK: &str = "neutral.test.route";
/// A package no `bundle.json` lists.
const ABSENT_PACK: &str = "neutral.test.absent";
const REALTIME: &str = "realtime.json";
const ROOT_INVALID: &str = "standard_pack_root_invalid";
const MODEL_WARNING: &str = "package_bundle_realtime_model";
const CONSENSUS_WARNING: &str = "package_bundle_realtime_consensus";

// A pack of the game: its execution mode, its entry and target page and one operation per
// `(id, from, to)`; its pages are the ones these name; with `ocr`, its `result` page also requires
// an OCR target that reads with a model.
#[derive(Clone)]
struct Pack {
    package_id: &'static str,
    mode: &'static str,
    entry: &'static str,
    target: &'static str,
    operations: Vec<(&'static str, &'static str, &'static str)>,
    ocr: bool,
}

// The colour of the first pixel that tells `page`.
fn colour(page: &str) -> [u8; 3] {
    match page {
        "battle_field" => [0, 0, 255],
        "battle_paused" => [255, 0, 0],
        "result" => [255, 255, 255],
        other => panic!("no page {other}"),
    }
}

impl Pack {
    // Writes the pack as a source package directory: its control, its resource table and its one
    // task.
    fn write(&self, directory: &Path) {
        let mut pages = BTreeSet::from([self.entry, self.target]);
        for (_, from, to) in &self.operations {
            pages.insert(*from);
            pages.insert(*to);
        }
        let control = json!({
            "schema_version": "Lab-1y.control.v2",
            "package_id": self.package_id,
            "execution_mode": self.mode,
            "game": GAME,
            "server": SERVER,
            "resolution": {"width": 16, "height": 9},
            "entry_task_id": "task",
            "capture_interval_ms": 10,
            "step_timeout_ms": 600,
            "timeout_ms": 8000,
            "max_steps": 2
        });
        let mut task = json!({
            "schema_version": "0.9",
            "task_id": "task",
            "game": GAME,
            "server_scope": [SERVER],
            "locale": "en-US",
            "goal": "Realtime S1 fixture",
            "coordinate_space": {"width": 16, "height": 9},
            "defaults": {"template_threshold": 0.9, "color_max_distance": 0.0},
            "color_probes": pages
                .iter()
                .map(|page| json!({
                    "id": format!("{page}_colour"),
                    "region": {"mode": "rect", "rect": {"x": 0, "y": 0, "width": 1, "height": 1}},
                    "expected": colour(page)
                }))
                .collect::<Vec<_>>(),
            "page_rules": pages
                .iter()
                .map(|page| ((*page).to_owned(), json!({"required": [format!("{page}_colour")]})))
                .collect::<serde_json::Map<_, _>>(),
            "entry_page": self.entry,
            "target_page": self.target,
            "operations": self
                .operations
                .iter()
                .map(|(id, from, to)| json!({
                    "id": id,
                    "from": from,
                    "to": to,
                    "click": {"kind": "point", "x": 1, "y": 0},
                    "unguarded_trusted_coordinate": true,
                    "retryable": false
                }))
                .collect::<Vec<_>>()
        });
        if self.ocr {
            task["ocr_targets"] = json!([{
                "id": "result_title",
                "region": {"mode": "rect", "rect": {"x": 0, "y": 0, "width": 4, "height": 2}},
                "languages": ["en"], "timeout_ms": 1000, "match_mode": "contains",
                "expected": ["Neutral result"], "case_sensitive": false,
                "minimum_confidence": 0.8, "model_ref": "PP-OCRv6_medium",
                "model_sha256": "a".repeat(64)
            }]);
            task["page_rules"]["result"]["required"] = json!(["result_colour", "result_title"]);
        }
        for (path, value) in [
            ("control.json", control),
            (
                "resources/operations/resources.json",
                json!({"schema_version": "1.0", "resources": [], "resource_count": 0}),
            ),
            ("resources/operations/task/task.json", task),
        ] {
            let path = directory.join(path);
            fs::create_dir_all(path.parent().expect("pack file parent")).expect("pack directory");
            fs::write(path, serde_json::to_vec_pretty(&value).expect("pack JSON"))
                .expect("pack file");
        }
    }
}

// The realtime package: a `recognize_only` pack of `battle_field`, `battle_paused` and `result`.
fn realtime_pack(ocr: bool) -> Pack {
    Pack {
        package_id: REALTIME_PACK,
        mode: "recognize_only",
        entry: "battle_field",
        target: "battle_field",
        operations: vec![
            ("see_paused", "battle_paused", "battle_field"),
            ("see_result", "result", "battle_field"),
        ],
        ocr,
    }
}

// A `navigable_route` pack from `battle_field` to `result`.
fn route_pack() -> Pack {
    Pack {
        package_id: ROUTE_PACK,
        mode: "navigable_route",
        entry: "battle_field",
        target: "result",
        operations: vec![("finish", "battle_field", "result")],
        ocr: false,
    }
}

// One set of battle whose pages are `battle` and `paused`, paused by `pause` and resumed by
// `resume`.
fn battle_set(battle: &str, paused: &str, pause: Value, resume: Value) -> Value {
    json!({
        "id": "field",
        "battle_pages": [battle],
        "paused_pages": [paused],
        "pause": pause,
        "resume": resume,
        "confirm_within_ms": 1500,
        "max_presses": 1,
        "repress_after_ms": 800,
        "resume_lead_ms": 0,
        "operable_while_paused": true
    })
}

// A server's entry naming `package_id` with `set`.
fn entry(server: &str, package_id: &str, set: Value) -> Value {
    json!({"server": server, "package_id": package_id, "settle_within_ms": 2000, "sets": [set]})
}

// A `realtime.json` of `entries`.
fn declaration(entries: Vec<Value>) -> Value {
    json!({"schema_version": "actingcommand.realtime.v1", "game": GAME, "servers": entries})
}

// The declaration that keeps every rule over the realtime package: its pause and its resume are
// boxes within the base (Realtime S3 fix round 1: a colour probe gives a click no box to press).
fn accepted() -> Value {
    declaration(vec![entry(
        SERVER,
        REALTIME_PACK,
        battle_set(
            "battle_field",
            "battle_paused",
            json!({"kind": "rect", "x": 4, "y": 0, "width": 4, "height": 4}),
            json!({"kind": "rect", "x": 0, "y": 0, "width": 4, "height": 4}),
        ),
    )])
}

// The bytes of `value` as a source writes it: pretty, with a last line feed.
fn source_bytes(value: &Value) -> Vec<u8> {
    let mut bytes = serde_json::to_vec_pretty(value).expect("realtime JSON");
    bytes.push(b'\n');
    bytes
}

// One `package bundle` call over `packs` with `realtime` given as `--realtime`: the applications
// table, one source directory per pack and the file, each in a temporary directory.
fn bundle(
    packs: &[Pack],
    realtime: &Value,
) -> (TempDir, PathBuf, LabResult<PackageBundleResponse>) {
    let temp = TempDir::new().expect("temporary directory");
    let applications = temp.path().join("applications.json");
    fs::write(
        &applications,
        serde_json::to_vec_pretty(&json!({
            "schema_version": "actingcommand.applications.v1",
            "game": GAME,
            "servers": {SERVER: {"application_id": "com.example.neutral", "label": "Test"}}
        }))
        .expect("applications JSON"),
    )
    .expect("applications table");
    let packs_root = temp.path().join("sources");
    for pack in packs {
        pack.write(&packs_root.join(pack.package_id));
    }
    let source = temp.path().join("realtime-source.json");
    fs::write(&source, source_bytes(realtime)).expect("realtime source");
    let out = temp.path().join("bundle");
    let result = package_bundle(PackageBundleRequest {
        applications,
        packs_root,
        out: out.clone(),
        source: None,
        maintenance: None,
        root_files: StandardPackRootFiles {
            realtime: Some(source),
            ..StandardPackRootFiles::default()
        },
    });
    (temp, out, result)
}

// An installed game root of `packs`, `<temporary>/packages/neutral/`: its bundle index v4 listing
// every pack, one directory per pack, and `realtime` as its `realtime.json`.
fn installed(packs: &[Pack], realtime: &Value) -> (TempDir, PathBuf) {
    let temp = TempDir::new().expect("temporary directory");
    let game_root = temp.path().join("packages").join(GAME);
    fs::create_dir_all(&game_root).expect("game root");
    for pack in packs {
        pack.write(&game_root.join(pack.package_id));
    }
    let listed = packs
        .iter()
        .map(|pack| {
            json!({
                "package_id": pack.package_id,
                "server": SERVER,
                "entry_task_id": "task",
                "path": format!("packs/{}", pack.package_id),
                "file_count": 3,
                "byte_count": 64
            })
        })
        .collect::<Vec<_>>();
    fs::write(
        game_root.join("bundle.json"),
        serde_json::to_vec_pretty(&json!({
            "schema_version": "actingcommand.bundle.v4",
            "game": GAME,
            "packs": listed
        }))
        .expect("bundle JSON"),
    )
    .expect("bundle index");
    fs::write(game_root.join(REALTIME), source_bytes(realtime)).expect("realtime.json");
    (temp, game_root)
}

fn check(game_root: &Path) -> StandardPackCheckResponse {
    check_standard_pack_root(StandardPackCheckRequest {
        root: game_root.to_owned(),
    })
    .unwrap_or_else(|error| panic!("the root is checked: {}: {}", error.code, error.message))
}

// A refusal's code and the values of the outcome it carries.
fn refusal(error: &LabError) -> (String, Value) {
    let Some(details) = error.details.as_ref() else {
        panic!("{}: {} carries no outcome", error.code, error.message);
    };
    let outcome = &details["outcome"];
    assert_eq!(outcome["code"], error.code.as_str(), "{}", error.message);
    (error.code.clone(), outcome["values"].clone())
}

// Each warning of `code`: its values `standard_pack_problem` (or `package_id`) and
// `json_pointer`, in order.
fn warned(warnings: &[Outcome], code: &str) -> Vec<(Value, Value)> {
    warnings
        .iter()
        .filter(|warning| warning.code().as_str() == code)
        .map(|warning| {
            let word = warning
                .value("standard_pack_problem")
                .or_else(|| warning.value("package_id"))
                .cloned()
                .unwrap_or(Value::Null);
            let pointer = warning
                .value("json_pointer")
                .cloned()
                .unwrap_or(Value::Null);
            (word, pointer)
        })
        .collect()
}

// An accepted file over a package of one frame and no model: `package bundle` lays it beside
// `bundle.json` byte for byte with no realtime warning, and the installed root's check lists it
// among its root files with no warning of it.
#[test]
fn realtime_s1_an_accepted_file_is_laid_and_listed_without_a_warning() {
    let packs = [realtime_pack(false)];
    let (_temp, out, result) = bundle(&packs, &accepted());
    let written =
        result.unwrap_or_else(|error| panic!("package bundle: {}: {}", error.code, error.message));
    assert_eq!(written.status, "written");
    assert_eq!(
        fs::read(out.join(REALTIME)).expect("the laid realtime.json"),
        source_bytes(&accepted())
    );
    for code in [ROOT_INVALID, MODEL_WARNING, CONSENSUS_WARNING] {
        assert_eq!(warned(&written.warnings, code), [], "{code}");
    }

    let (_installed, game_root) = installed(&packs, &accepted());
    let checked = check(&game_root);
    assert_eq!(checked.status, "checked");
    assert!(
        checked.root_files.contains(&REALTIME),
        "{:?}",
        checked.root_files
    );
    for code in [ROOT_INVALID, MODEL_WARNING, CONSENSUS_WARNING] {
        assert_eq!(warned(&checked.warnings, code), [], "{code}");
    }
}

// A file whose first entry names a page, a target and a box its package does not have, whose
// second names a package of another server that is not `recognize_only`, lacks a page and pauses
// on a colour probe, which gives no box to press (Realtime S3 fix round 1), and whose third names
// a package no `bundle.json` lists: `package bundle` refuses the bundle with the first problem,
// naming all eight, and writes no `--out`; `standard-pack check` warns of each, in file order, and
// checks the root.
#[test]
fn realtime_s1_each_problem_against_the_packages_is_refused_or_warned_of_at_its_pointer() {
    let packs = [realtime_pack(false), route_pack()];
    let refused = declaration(vec![
        entry(
            SERVER,
            REALTIME_PACK,
            battle_set(
                "boss_field",
                "battle_paused",
                json!({"kind": "target", "target_id": "boss_corner"}),
                json!({"kind": "rect", "x": 14, "y": 0, "width": 4, "height": 4}),
            ),
        ),
        entry(
            "other",
            ROUTE_PACK,
            battle_set(
                "battle_field",
                "battle_paused",
                json!({"kind": "target", "target_id": "battle_field_colour"}),
                json!({"kind": "rect", "x": 0, "y": 0, "width": 4, "height": 4}),
            ),
        ),
        entry(
            "spare",
            ABSENT_PACK,
            battle_set(
                "battle_field",
                "battle_paused",
                json!({"kind": "target", "target_id": "battle_field_colour"}),
                json!({"kind": "rect", "x": 0, "y": 0, "width": 4, "height": 4}),
            ),
        ),
    ]);
    let expected = [
        ("realtime_page_unknown", "/servers/0/sets/0/battle_pages/0"),
        (
            "realtime_target_unknown",
            "/servers/0/sets/0/pause/target_id",
        ),
        ("realtime_click_outside", "/servers/0/sets/0/resume"),
        ("realtime_identity_mismatch", "/servers/1/package_id"),
        ("realtime_package_ineligible", "/servers/1/package_id"),
        ("realtime_page_unknown", "/servers/1/sets/0/paused_pages/0"),
        (
            "realtime_target_boxless",
            "/servers/1/sets/0/pause/target_id",
        ),
        ("package_not_listed", "/servers/2/package_id"),
    ];

    let (_temp, out, result) = bundle(&packs, &refused);
    let error = result.expect_err("package bundle refuses the file");
    let (code, values) = refusal(&error);
    assert_eq!(code, ROOT_INVALID, "{}", error.message);
    assert_eq!(values["standard_pack_problem"], expected[0].0, "{values}");
    assert_eq!(values["json_pointer"], expected[0].1, "{values}");
    assert!(
        error.message.contains("8 problem(s) in all"),
        "{}",
        error.message
    );
    for (word, pointer) in expected {
        let issue = format!("standard_pack_problem={word} json_pointer={pointer}");
        assert!(error.message.contains(&issue), "{issue}: {}", error.message);
    }
    assert!(!out.exists(), "no --out is written");

    let (_installed, game_root) = installed(&packs, &refused);
    let checked = check(&game_root);
    assert_eq!(checked.status, "checked");
    assert_eq!(
        warned(&checked.warnings, ROOT_INVALID),
        expected
            .iter()
            .map(|(word, pointer)| (json!(word), json!(pointer)))
            .collect::<Vec<_>>()
    );
}

// A package whose recognition pack reads with a model: both tools accept the file and list one
// `package_bundle_realtime_model` naming the package, its server and the entry's `package_id`;
// none of a target consensus, which the package does not declare.
#[test]
fn realtime_s1_a_package_that_reads_with_a_model_is_warned_of_not_refused() {
    let packs = [realtime_pack(true)];
    let (_temp, out, result) = bundle(&packs, &accepted());
    let written =
        result.unwrap_or_else(|error| panic!("package bundle: {}: {}", error.code, error.message));
    assert!(out.join(REALTIME).is_file());
    let named = |warnings: &[Outcome]| {
        warnings
            .iter()
            .filter(|warning| warning.code().as_str() == MODEL_WARNING)
            .map(|warning| {
                (
                    warning.value("package_id").cloned(),
                    warning.value("server").cloned(),
                    warning.value("json_pointer").cloned(),
                )
            })
            .collect::<Vec<_>>()
    };
    let expected = vec![(
        Some(json!(REALTIME_PACK)),
        Some(json!(SERVER)),
        Some(json!("/servers/0/package_id")),
    )];
    assert_eq!(named(&written.warnings), expected);
    assert_eq!(warned(&written.warnings, CONSENSUS_WARNING), []);

    let (_installed, game_root) = installed(&packs, &accepted());
    let checked = check(&game_root);
    assert_eq!(named(&checked.warnings), expected);
    assert_eq!(warned(&checked.warnings, ROOT_INVALID), []);
}
