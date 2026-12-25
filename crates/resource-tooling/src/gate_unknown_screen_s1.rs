// SPDX-License-Identifier: AGPL-3.0-only

// The coordinator's rulings of 12-25 on the unknown screen, items 1, 15, 20 and 21
// (contracts/package-reference.md, "Standard package root", `interrupts.json`, `unknown_screen`):
// `package bundle` and `standard-pack check` hold the member `unknown_screen` of a game root's
// `interrupts.json` to its words once normalized and to every feature package of `pages.json`, by
// the same check.
//
// - A member that keeps every rule is laid and checked with nothing said of it. The targets it names
//   are named by no page of the feature packages: they are admitted as any other target is, by
//   `package check`'s admission too.
// - Two words that differ only in width, in letter case or by white space are one word: in one list
//   `unknown_screen_word_duplicate`, in both `unknown_screen_word_conflict`; a word of white space
//   alone is `unknown_screen_word_blank`.
// - A target one feature package lacks, and one of another kind than the member needs, are each
//   their word at the target's pointer; so is a member the file's own reader refuses.
// - The coordinator's rulings of 12-26 on the review of the unknown screen's loop: so are a text
//   target whose read may take longer than 10000 ms and, at `max_ms`, a time no press fits in; and by
//   those of 12-26 on the unknown screen, item 22, one that merges boxes of a line farther apart than
//   a gap factor of 2, and item 39, a word that is others of either list in a row.
// - Item 30 of the same: `standard-pack check` warns of a package that leads to the home page and
//   whose own time is shorter than one press may take on an iOS handset. Items 37 and 52: and of a
//   `max_ms` too short there to read a screen that does not stand still.
//
// A refusal is `standard_pack_root_invalid` by both tools, `package bundle` writing no `--out`.
//
// A synthetic `neutral` game of two servers, each with its feature package of the pages `home` and
// `menu`, 1280x720, told by the colour of the first pixel; the words are made up. No picture is
// recognised, no model is loaded, no clock is read and nothing sleeps.

use super::gate_522_c2a::mark_png;
use crate::package_directory::admission_deadline;
use crate::{
    PackageBundleRequest, PackageBundleResponse, StandardPackCheckRequest,
    StandardPackCheckResponse, StandardPackRootFiles, check_standard_pack_root, package_bundle,
};
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{LabError, LabResult};
use actingcommand_execution_kernel::PreparedContainedTask;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

const GAME: &str = "neutral";
/// The game's servers, each with its feature package.
const SERVERS: [&str; 2] = ["test", "other"];
const INTERRUPTS: &str = "interrupts.json";
const ROOT_INVALID: &str = "standard_pack_root_invalid";
const MODEL_SHA256: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

/// The feature package of `server`.
fn features_of(server: &str) -> String {
    format!("neutral.{server}.features")
}

fn rect(x: u32, y: u32, width: u32, height: u32) -> Value {
    json!({"mode": "rect", "rect": {"x": x, "y": y, "width": width, "height": height}})
}

/// The colour probe of the first pixel that tells `page`.
fn probe(page: &str, expected: [u8; 3]) -> Value {
    json!({"id": format!("{page}_colour"), "region": rect(0, 0, 1, 1), "expected": expected})
}

/// An OCR target `id` of `region` that locates its text block by block when `detects`.
fn ocr(id: &str, region: Value, detects: bool) -> Value {
    let mut target = json!({
        "id": id, "region": region, "languages": ["en"], "timeout_ms": 1000,
        "match_mode": "exact", "expected": ["close-a"], "case_sensitive": false,
        "minimum_confidence": 0.5, "model_ref": "neutral-ocr-model", "model_sha256": MODEL_SHA256
    });
    if detects {
        target["locate"] = json!({"normalize": "identity_v1", "blocks": "detect",
                                  "line_merge": {"gap_factor": 1}});
    }
    target
}

/// Writes the feature package of `server`, `recognize_only`, of the pages `home` and `menu`, as a
/// source package directory. No page names any of its other targets: `unknown/text` reads the whole
/// frame block by block, `text/part` a part of it so, `text/whole` the whole frame without locating
/// anything, `text/slow` the whole frame block by block within 10001 ms, `text/apart`, `text/near`
/// and `text/wide` do so merging no boxes of a line, those within a gap factor of 2 and of 3, and
/// `unknown/back` is a template, left out when `icon` is false.
fn write_features(directory: &Path, server: &str, icon: bool) {
    let whole = || json!({"mode": "full_frame"});
    let mut slow = ocr("text/slow", whole(), true);
    slow["timeout_ms"] = json!(10_001);
    let merging = |id: &str, line_merge: Value| {
        let mut target = ocr(id, whole(), true);
        target["locate"]["line_merge"] = line_merge;
        target
    };
    let control = json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": features_of(server),
        "execution_mode": "recognize_only",
        "game": GAME,
        "server": server,
        "resolution": {"width": 1280, "height": 720},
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
        "server_scope": [server],
        "locale": "en-US",
        "goal": "unknown screen fixture",
        "coordinate_space": {"width": 1280, "height": 720},
        "defaults": {"template_threshold": 0.9, "color_max_distance": 0.0,
                     "match_metric": "ccoeff_normed"},
        "color_probes": [probe("home", [0, 0, 255]), probe("menu", [255, 0, 0])],
        "ocr_targets": [
            ocr("unknown/text", whole(), true),
            ocr("text/part", rect(0, 0, 640, 720), true),
            ocr("text/whole", whole(), false),
            slow,
            merging("text/apart", json!("none")),
            merging("text/near", json!({"gap_factor": 2})),
            merging("text/wide", json!({"gap_factor": 3}))
        ],
        "page_rules": {
            "home": {"required": ["home_colour"]},
            "menu": {"required": ["menu_colour"]}
        },
        "entry_page": "home",
        "target_page": "home",
        "operations": [{
            "id": "see_menu",
            "from": "menu",
            "to": "home",
            "click": {"kind": "point", "x": 1, "y": 0},
            "unguarded_trusted_coordinate": true,
            "retryable": false
        }]
    });
    if icon {
        task["verify_templates"] =
            json!([{"id": "unknown/back", "template": "assets/mark.png", "region": whole()}]);
    }
    let mut files = vec![
        ("control.json", pretty(&control)),
        (
            "resources/operations/resources.json",
            pretty(&json!({"schema_version": "1.0", "resources": [], "resource_count": 0})),
        ),
        ("resources/operations/task/task.json", pretty(&task)),
    ];
    if icon {
        files.push(("resources/operations/task/assets/mark.png", mark_png()));
    }
    for (path, bytes) in files {
        let path = directory.join(path);
        fs::create_dir_all(path.parent().expect("pack file parent")).expect("pack directory");
        fs::write(path, bytes).expect("pack file");
    }
}

/// A package of the server `test` beside its feature package, by its place in the game root.
struct Route {
    id: &'static str,
    /// The use `bundle.json` registers it for; none for one it registers for nothing.
    registered: Option<&'static str>,
    /// Whether it is a step of the recovery chain of `navigation.json`.
    chained: bool,
    timeout_ms: u64,
}

impl Route {
    /// Writes it as a source package directory: a page graph that presses `menu` once to reach
    /// `home`.
    fn write(&self, directory: &Path) {
        let control = json!({
            "schema_version": "Lab-1y.control.v2",
            "package_id": self.id,
            "execution_mode": "navigable_route",
            "game": GAME,
            "server": SERVERS[0],
            "resolution": {"width": 1280, "height": 720},
            "entry_task_id": "task",
            "capture_interval_ms": 10,
            "step_timeout_ms": 600,
            "timeout_ms": self.timeout_ms,
            "max_steps": 2
        });
        let task = json!({
            "schema_version": "0.9",
            "task_id": "task",
            "game": GAME,
            "server_scope": [SERVERS[0]],
            "locale": "en-US",
            "goal": "unknown screen fixture",
            "coordinate_space": {"width": 1280, "height": 720},
            "defaults": {"template_threshold": 0.9, "color_max_distance": 0.0,
                         "match_metric": "ccoeff_normed"},
            "color_probes": [probe("home", [0, 0, 255]), probe("menu", [255, 0, 0])],
            "page_rules": {
                "home": {"required": ["home_colour"]},
                "menu": {"required": ["menu_colour"]}
            },
            "entry_page": "menu",
            "target_page": "home",
            "operations": [{
                "id": "leave_menu",
                "from": "menu",
                "to": "home",
                "click": {"kind": "point", "x": 1, "y": 0},
                "unguarded_trusted_coordinate": true,
                "retryable": false
            }]
        });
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
            fs::write(path, pretty(&value)).expect("pack file");
        }
    }
}

/// The bytes of `value` as a source writes it: pretty, with a last line feed.
fn pretty(value: &Value) -> Vec<u8> {
    let mut bytes = serde_json::to_vec_pretty(value).expect("fixture JSON");
    bytes.push(b'\n');
    bytes
}

/// The game's page list, recognised by the feature package of each server.
fn page_list() -> Value {
    json!({
        "schema_version": "actingcommand.pages.v1",
        "game": GAME,
        "features": SERVERS.map(features_of),
        "pages": [{"id": "home", "kind": "page"}, {"id": "menu", "kind": "page"}]
    })
}

/// The member that keeps every rule.
fn unknown_screen() -> Value {
    json!({
        "text_target": "unknown/text",
        "close_words": ["close-a", "close-b"],
        "choice_words": ["choice-a", "choice-b"],
        "icon_targets": ["unknown/back"],
        "positions": [{"id": "blank", "x": 20, "y": 560, "width": 60, "height": 60,
                       "display_anchor": "bottom_left"}],
        "back_key": false,
        "settle_ms": 8000,
        "after_press_ms": 2000,
        "max_presses": 8,
        "max_ms": 120_000
    })
}

/// The member with its member `name` holding `value`.
fn with(name: &str, value: Value) -> Value {
    let mut declared = unknown_screen();
    declared[name] = value;
    declared
}

/// `interrupts.json` with no shared interrupt page and the member `declared`.
fn interrupts(declared: &Value) -> Value {
    json!({
        "schema_version": "actingcommand.interrupts.v1",
        "game": GAME,
        "interrupts": [],
        "unknown_screen": declared
    })
}

/// One `package bundle` call over both feature packages, the second without its icon unless
/// `icons`, with the page list and `declared` as `--interrupts`: the temporary directory that holds
/// its files, its `--out` and its result.
fn bundle(declared: &Value, icons: bool) -> (TempDir, PathBuf, LabResult<PackageBundleResponse>) {
    let temp = TempDir::new().expect("temporary directory");
    let source = |name: &str, value: &Value| {
        let path = temp.path().join(name);
        fs::write(&path, pretty(value)).expect("a source file");
        path
    };
    let applications = source(
        "applications.json",
        &json!({
            "schema_version": "actingcommand.applications.v1",
            "game": GAME,
            "servers": {
                "test": {"application_id": "com.example.neutral", "label": "Test"},
                "other": {"application_id": "com.example.neutral.other", "label": "Other"}
            }
        }),
    );
    let pages = source("pages-source.json", &page_list());
    let interrupts = source("interrupts-source.json", &interrupts(declared));
    let packs_root = temp.path().join("sources");
    for (index, server) in SERVERS.into_iter().enumerate() {
        write_features(
            &packs_root.join(features_of(server)),
            server,
            icons || index == 0,
        );
    }
    let out = temp.path().join("bundle");
    let result = package_bundle(PackageBundleRequest {
        applications,
        packs_root,
        out: out.clone(),
        source: None,
        maintenance: None,
        root_files: StandardPackRootFiles {
            pages: Some(pages),
            interrupts: Some(interrupts),
            ..StandardPackRootFiles::default()
        },
    });
    (temp, out, result)
}

/// `standard-pack check` of an installed game root, `<temporary>/packages/neutral/`: its bundle
/// index of both feature packages, the second without its icon unless `icons`, their directories,
/// the page list and `declared` in its `interrupts.json`.
fn check(declared: &Value, icons: bool) -> LabResult<StandardPackCheckResponse> {
    check_with(&interrupts(declared), icons, &[])
}

/// [`check`] of the root whose `interrupts.json` is `interrupts` and which holds `routes` beside its
/// feature packages.
fn check_with(
    interrupts: &Value,
    icons: bool,
    routes: &[Route],
) -> LabResult<StandardPackCheckResponse> {
    let temp = TempDir::new().expect("temporary directory");
    let root = temp.path().join("packages").join(GAME);
    fs::create_dir_all(&root).expect("game root");
    for (index, server) in SERVERS.into_iter().enumerate() {
        write_features(&root.join(features_of(server)), server, icons || index == 0);
    }
    for route in routes {
        route.write(&root.join(route.id));
    }
    let pack = |id: &str, server: &str| {
        json!({
            "package_id": id,
            "server": server,
            "entry_task_id": "task",
            "path": format!("packs/{id}"),
            "file_count": 4,
            "byte_count": 64
        })
    };
    let packs = SERVERS
        .into_iter()
        .map(|server| pack(&features_of(server), server))
        .chain(routes.iter().map(|route| pack(route.id, SERVERS[0])))
        .collect::<Vec<_>>();
    let mut bundle = json!({
        "schema_version": "actingcommand.bundle.v4",
        "game": GAME,
        "packs": packs
    });
    let mut files = vec![
        ("pages.json", page_list()),
        (INTERRUPTS, interrupts.clone()),
    ];
    if !routes.is_empty() {
        let maintenance = routes
            .iter()
            .filter_map(|route| {
                let registered = route.registered?;
                Some(json!({
                    "package_id": route.id, "server": SERVERS[0], "uses": [registered]
                }))
            })
            .collect::<Vec<_>>();
        bundle["maintenance"] = Value::Array(maintenance);
        let chain = routes
            .iter()
            .filter(|route| route.chained)
            .map(|route| route.id)
            .collect::<Vec<_>>();
        files.push((
            "navigation.json",
            json!({
                "schema_version": "actingcommand.navigation.v1",
                "game": GAME,
                "edges": [],
                "recovery_chain": chain
            }),
        ));
    }
    files.push(("bundle.json", bundle));
    for (name, value) in files {
        fs::write(root.join(name), pretty(&value)).expect("root file");
    }
    check_standard_pack_root(StandardPackCheckRequest { root })
}

/// Whether `warnings` say anything of a root file.
fn root_warned(warnings: &[Outcome]) -> bool {
    warnings
        .iter()
        .any(|warning| warning.code().as_str() == ROOT_INVALID)
}

/// The refusal `error` of the root's `interrupts.json`: its first problem and that one's pointer.
fn problem(error: &LabError) -> (String, String) {
    assert_eq!(error.code, ROOT_INVALID, "{}", error.message);
    let details = error.details.as_ref().expect("the refusal's outcome");
    let values = &details["outcome"]["values"];
    let path = values["path"].as_str().expect("the refused file");
    assert!(path.contains("interrupts"), "{path}");
    let text = |name: &str| values[name].as_str().unwrap_or_default().to_owned();
    (text("standard_pack_problem"), text("json_pointer"))
}

/// Both tools refuse the member `declared` with `expected`, the first problem, at its pointer.
fn assert_refused(case: &str, declared: &Value, icons: bool, expected: (&str, &str)) {
    let expected = (expected.0.to_owned(), expected.1.to_owned());
    let (_temp, out, result) = bundle(declared, icons);
    let error = result.err().unwrap_or_else(|| panic!("{case}: written"));
    assert_eq!(problem(&error), expected, "{case}: package bundle");
    assert!(!out.exists(), "{case}: no --out is written");
    let error = check(declared, icons)
        .err()
        .unwrap_or_else(|| panic!("{case}: checked"));
    assert_eq!(problem(&error), expected, "{case}: standard-pack check");
}

/// `text` in full-width characters.
fn full_width(text: &str) -> String {
    text.chars()
        .map(|c| char::from_u32(u32::from(c) + 0xfee0).expect("a printable ASCII character"))
        .collect()
}

// A member that keeps every rule over the feature packages of both servers: `package bundle` lays
// the file byte for byte, `standard-pack check` checks the installed root, and neither says anything
// of it. The targets it names stand in no page rule of either package, and `package check`'s
// admission takes the package as it is.
#[test]
fn us1_an_accepted_member_names_targets_no_page_names() {
    let (_temp, out, result) = bundle(&unknown_screen(), true);
    let written =
        result.unwrap_or_else(|error| panic!("package bundle: {}: {}", error.code, error.message));
    assert_eq!(written.status, "written");
    assert!(!root_warned(&written.warnings), "{:?}", written.warnings);
    assert_eq!(
        fs::read(out.join(INTERRUPTS)).expect("the laid interrupts.json"),
        pretty(&interrupts(&unknown_screen()))
    );
    for server in SERVERS {
        let package = out.join("packs").join(features_of(server));
        let (descriptor, ..) = PreparedContainedTask::describe_path_with_single_point_clicks(
            "package-check",
            &package,
            admission_deadline(),
        )
        .unwrap_or_else(|error| panic!("package check of {server}: {error}"));
        assert_eq!(descriptor.package_id(), features_of(server));
    }

    let checked = check(&unknown_screen(), true)
        .unwrap_or_else(|error| panic!("the root is checked: {}: {}", error.code, error.message));
    assert_eq!(checked.status, "checked");
    assert!(!root_warned(&checked.warnings), "{:?}", checked.warnings);
}

// The coordinator's rulings of 12-26 on the unknown screen, item 22: a text target that merges no
// boxes of a line, and one that merges those within a gap factor of 2, are taken by both tools with
// nothing said of them.
#[test]
fn us2_a_text_target_that_merges_no_boxes_or_near_ones_is_taken() {
    for target in ["text/apart", "text/near"] {
        let declared = with("text_target", json!(target));
        let (_temp, _out, result) = bundle(&declared, true);
        let written = result.unwrap_or_else(|error| {
            panic!(
                "{target}: package bundle: {}: {}",
                error.code, error.message
            )
        });
        assert_eq!(written.status, "written", "{target}");
        assert!(!root_warned(&written.warnings), "{:?}", written.warnings);
        let checked = check(&declared, true).unwrap_or_else(|error| {
            panic!(
                "{target}: standard-pack check: {}: {}",
                error.code, error.message
            )
        });
        assert_eq!(checked.status, "checked", "{target}");
        assert!(!root_warned(&checked.warnings), "{:?}", checked.warnings);
    }
}

// Words are compared as a screen's text will be: a close word written again in full-width
// characters, in capitals or with white space inside is the same word, and so is a choice word equal
// to a close word so; a word of white space alone says nothing. Written in one list twice, in both
// or blank, both tools refuse the root at the later word.
#[test]
fn us1_words_equal_once_normalized_are_one_word() {
    const DUPLICATE: &str = "unknown_screen_word_duplicate";
    const CONFLICT: &str = "unknown_screen_word_conflict";
    let wide = full_width("close-a");
    assert_ne!(wide, "close-a");
    for (case, declared, expected) in [
        (
            "full width",
            with("close_words", json!(["close-a", "close-b", wide])),
            (DUPLICATE, "/unknown_screen/close_words/2"),
        ),
        (
            "capitals",
            with("choice_words", json!(["choice-a", "Choice-A"])),
            (DUPLICATE, "/unknown_screen/choice_words/1"),
        ),
        (
            "white space inside",
            with("close_words", json!(["close-a", "close -\u{3000}a"])),
            (DUPLICATE, "/unknown_screen/close_words/1"),
        ),
        (
            "a close word as a choice word, in full-width capitals",
            with("choice_words", json!(["choice-a", full_width("CLOSE-B")])),
            (CONFLICT, "/unknown_screen/choice_words/1"),
        ),
        (
            "white space alone",
            with("close_words", json!([" \u{3000}", "close-a"])),
            ("unknown_screen_word_blank", "/unknown_screen/close_words/0"),
        ),
    ] {
        assert_refused(case, &declared, true, expected);
    }
}

// Item 39 of the rulings of 12-26 on the unknown screen: a word that is, once normalized, two or more
// declared words of either list in a row and nothing else is one a run always takes for as many
// buttons in one box. Both tools refuse it at the word, before the words it is made of as after them,
// a word twice in a row and one in other characters too. A word that only holds others, with a text
// between them or after them, is taken.
#[test]
fn us3_a_word_of_others_in_a_row_is_refused() {
    const JOINED: &str = "unknown_screen_word_joined";
    for (case, declared, pointer) in [
        (
            "two close words",
            with(
                "close_words",
                json!(["close-a", "close-b", "close-a close-b"]),
            ),
            "/unknown_screen/close_words/2",
        ),
        (
            "before the words it is made of",
            with(
                "close_words",
                json!(["close-aclose-b", "close-a", "close-b"]),
            ),
            "/unknown_screen/close_words/0",
        ),
        (
            "a choice word of both lists, in full-width capitals",
            with(
                "choice_words",
                json!([
                    "choice-a",
                    format!("{}\u{3000}choice-a", full_width("CLOSE-B"))
                ]),
            ),
            "/unknown_screen/choice_words/1",
        ),
        (
            "one word twice",
            with(
                "choice_words",
                json!(["choice-a", "choice-b", "choice-b choice-b"]),
            ),
            "/unknown_screen/choice_words/2",
        ),
    ] {
        assert_refused(case, &declared, true, (JOINED, pointer));
    }

    let apart = with(
        "close_words",
        json!([
            "close-a",
            "close-b",
            "close-a or close-b",
            "close-a close-b."
        ]),
    );
    let (_temp, _out, result) = bundle(&apart, true);
    let written =
        result.unwrap_or_else(|error| panic!("package bundle: {}: {}", error.code, error.message));
    assert_eq!(written.status, "written");
    let checked = check(&apart, true)
        .unwrap_or_else(|error| panic!("standard-pack check: {}: {}", error.code, error.message));
    assert_eq!(checked.status, "checked");
}

// Item 30 of the rulings of 12-26 on the unknown screen: one press takes up to 34000 ms from the start
// on an iOS handset by the member that keeps every rule (8000 to settle, 1000 to read, 2000 after the
// press and the 23000 a press keeps). `standard-pack check` warns of the startup package of 33999 ms
// and of the recovery chain's of 20000, each with both times, in the registry's order; not of the
// return-home package of 34000, nor of a package that does not lead to the home page. Without the
// member it warns of none, and the root is checked either way.
#[test]
fn us3_a_way_home_too_short_for_one_press_is_warned_of() {
    let route = |id, registered, chained, timeout_ms| Route {
        id,
        registered,
        chained,
        timeout_ms,
    };
    let routes = [
        route("neutral.test.startup", Some("startup"), false, 33_999),
        route(
            "neutral.test.return_home",
            Some("return_home"),
            false,
            34_000,
        ),
        route("neutral.test.wake", None, true, 20_000),
        route("neutral.test.daily", None, false, 1_000),
    ];
    let warned = |interrupts: &Value| {
        let checked = check_with(interrupts, true, &routes).unwrap_or_else(|error| {
            panic!("the root is checked: {}: {}", error.code, error.message)
        });
        assert_eq!(checked.status, "checked");
        checked
            .warnings
            .iter()
            .filter(|warning| {
                warning.code().as_str() == SharedCode::StandardPackUnknownScreenTimeShort.as_str()
            })
            .map(|warning| {
                ["game", "package_id", "server", "timeout_ms", "required_ms"]
                    .map(|key| warning.value(key).cloned().unwrap_or_default())
            })
            .collect::<Vec<_>>()
    };
    let short = |id: &str, timeout_ms: u64| {
        [
            json!(GAME),
            json!(id),
            json!(SERVERS[0]),
            json!(timeout_ms),
            json!(34_000),
        ]
    };
    assert_eq!(
        warned(&interrupts(&unknown_screen())),
        [
            short("neutral.test.startup", 33_999),
            short("neutral.test.wake", 20_000)
        ]
    );
    let mut without = interrupts(&unknown_screen());
    without
        .as_object_mut()
        .expect("interrupts.json")
        .remove("unknown_screen");
    assert!(warned(&without).is_empty());
}

// Items 37 and 52 of the rulings of 12-26 on the unknown screen: a run on an iOS handset reads screens
// that do not stand still only while 37000 ms of `max_ms` are left, by the member that keeps every rule
// (three reads of 1000, 1000 between two looks, 8000 to settle, 2000 after the press and the 23000 a press
// keeps). `standard-pack check` warns of a `max_ms` of 36999 by each feature package, in the page list's
// order, with both times, and of none of 37000; the root is checked either way.
#[test]
fn us3b_a_max_ms_too_short_for_a_screen_that_moves_is_warned_of() {
    let warned = |max_ms: u64| {
        let checked = check(&with("max_ms", json!(max_ms)), true).unwrap_or_else(|error| {
            panic!("the root is checked: {}: {}", error.code, error.message)
        });
        assert_eq!(checked.status, "checked");
        checked
            .warnings
            .iter()
            .filter(|warning| {
                warning.code().as_str() == SharedCode::StandardPackUnknownScreenMovingShort.as_str()
            })
            .map(|warning| {
                ["game", "package_id", "server", "limit_ms", "required_ms"]
                    .map(|key| warning.value(key).cloned().unwrap_or_default())
            })
            .collect::<Vec<_>>()
    };
    let short = SERVERS.map(|server| {
        [
            json!(GAME),
            json!(features_of(server)),
            json!(server),
            json!(36_999),
            json!(37_000),
        ]
    });
    assert_eq!(warned(36_999), short);
    assert!(warned(37_000).is_empty());
}

// Every feature package has each target the member names, of the kind it needs: one the second
// server's package lacks, one none has, a text target that is a colour probe, reads a part of the
// frame or locates nothing, and an icon target that is an OCR target are each refused by both tools
// at the target; so are, by the rulings of 12-26, a text target that merges the boxes of a line within
// a gap factor of 3, one whose read may take longer than 10000 ms and a `max_ms` shorter than one
// press takes from the start, 34000 ms here. A member the file's own reader refuses is refused the
// same way.
#[test]
fn us1_each_feature_package_has_the_targets_named_or_the_root_is_refused() {
    const TEXT: &str = "/unknown_screen/text_target";
    const ICON: &str = "/unknown_screen/icon_targets/0";
    for (case, declared, icons, expected) in [
        (
            "an icon the second server's package lacks",
            unknown_screen(),
            false,
            ("unknown_screen_target_unknown", ICON),
        ),
        (
            "a text target no package has",
            with("text_target", json!("unknown/absent")),
            true,
            ("unknown_screen_target_unknown", TEXT),
        ),
        (
            "a text target that is a colour probe",
            with("text_target", json!("home_colour")),
            true,
            ("unknown_screen_text_not_ocr", TEXT),
        ),
        (
            "a text target of a part of the frame",
            with("text_target", json!("text/part")),
            true,
            ("unknown_screen_text_not_full_frame", TEXT),
        ),
        (
            "a text target that locates nothing",
            with("text_target", json!("text/whole")),
            true,
            ("unknown_screen_text_not_detected", TEXT),
        ),
        (
            "a text target that merges boxes three heights apart",
            with("text_target", json!("text/wide")),
            true,
            ("unknown_screen_text_merge_wide", TEXT),
        ),
        (
            "a text target whose read may take too long",
            with("text_target", json!("text/slow")),
            true,
            ("unknown_screen_text_timeout_long", TEXT),
        ),
        (
            "a time no press fits in",
            with("max_ms", json!(33_999)),
            true,
            ("unknown_screen_max_ms_short", "/unknown_screen/max_ms"),
        ),
        (
            "an icon target that is an OCR target",
            with("icon_targets", json!(["unknown/text"])),
            true,
            ("unknown_screen_icon_not_template", ICON),
        ),
        (
            "a limit past its bound",
            with("max_presses", json!(17)),
            true,
            (
                "unknown_screen_out_of_limits",
                "/unknown_screen/max_presses",
            ),
        ),
    ] {
        assert_refused(case, &declared, icons, expected);
    }
}
