// SPDX-License-Identifier: AGPL-3.0-only

//! Realtime S1 (the coordinator's rulings of 12-20), the reader of a game root's `realtime.json`
//! and its two checks against the packages it names: the design's neutral example reads to its
//! servers and sets; every refusal of the reader is at its pointer, one problem each (the shape,
//! the bounds, the forms of ids and clicks, a duplicate and a page in two parts); the references
//! hold the named package's listing, identity, mode, pages, targets and boxes; a package that
//! recognises over several frames or with a model is advised of, never refused; and a bundle that
//! carries the file needs `package` 53. A made-up game `neutral`; every id is a placeholder.

use super::*;
use crate::BundleRevisionNeed;
use serde_json::{Value, json};

const GAME: &str = "neutral";
const PACKAGE: &str = "neutral.test.realtime";
const PACKAGE_POINTER: &str = "/servers/0/package_id";

/// The problems of a refused document or of its references, each with its pointer, in order.
type Problems = Vec<(StandardPackProblem, String)>;

/// The design's neutral example: one server, a set whose clicks follow targets and a set whose
/// pause follows a target with an offset and whose resume is a fixed box.
fn example() -> Value {
    json!({
        "schema_version": "actingcommand.realtime.v1",
        "game": GAME,
        "servers": [{
            "server": "test",
            "package_id": PACKAGE,
            "settle_within_ms": 2000,
            "sets": [
                {
                    "id": "field",
                    "battle_pages": ["battle_field"],
                    "paused_pages": ["battle_paused"],
                    "pause": {"kind": "target", "target_id": "battle/pause_button"},
                    "resume": {"kind": "target", "target_id": "paused/resume_button"},
                    "confirm_within_ms": 1500,
                    "max_presses": 1,
                    "repress_after_ms": 800,
                    "resume_lead_ms": 0,
                    "operable_while_paused": true
                },
                {
                    "id": "boss",
                    "battle_pages": ["boss_field"],
                    "paused_pages": ["boss_paused"],
                    "pause": {"kind": "offset", "target_id": "boss/hud_corner",
                              "offset": {"x": 8, "y": 8, "width": 40, "height": 40}},
                    "resume": {"kind": "rect", "x": 560, "y": 420, "width": 160, "height": 60},
                    "confirm_within_ms": 2500,
                    "max_presses": 2,
                    "repress_after_ms": 1200,
                    "resume_lead_ms": 3000,
                    "operable_while_paused": false
                }
            ]
        }]
    })
}

/// A set of its own pages `battle_<n>` and `paused_<n>` and the id `set_<n>`.
fn set(n: usize) -> Value {
    let mut set = example()["servers"][0]["sets"][0].clone();
    set["id"] = json!(format!("set_{n}"));
    set["battle_pages"] = json!([format!("battle_{n}")]);
    set["paused_pages"] = json!([format!("paused_{n}")]);
    set
}

/// `count` entries of the example's server, each of its own server `s<n>`.
fn servers(count: usize) -> Vec<Value> {
    (0..count)
        .map(|n| {
            let mut server = example()["servers"][0].clone();
            server["server"] = json!(format!("s{n}"));
            server
        })
        .collect()
}

/// The example with `value` at `pointer` (the member is added when its object lacks it).
fn with(pointer: &str, value: Value) -> Value {
    let mut document = example();
    let (parent, member) = pointer.rsplit_once('/').expect("a pointer below the root");
    let parent = document
        .pointer_mut(parent)
        .unwrap_or_else(|| panic!("no {parent} in the example"));
    match parent {
        Value::Object(members) => {
            members.insert(member.to_owned(), value);
        }
        Value::Array(items) => {
            items[member.parse::<usize>().expect("an index")] = value;
        }
        other => panic!("{pointer}: {other}"),
    }
    document
}

/// The example without the member at `pointer`.
fn without(pointer: &str) -> Value {
    let mut document = example();
    let (parent, member) = pointer.rsplit_once('/').expect("a pointer below the root");
    document
        .pointer_mut(parent)
        .and_then(Value::as_object_mut)
        .and_then(|members| members.remove(member))
        .unwrap_or_else(|| panic!("no {pointer} in the example"));
    document
}

fn read(value: &Value) -> Result<StandardPackRealtime, Vec<StandardPackRootIssue>> {
    parse_standard_pack_realtime(&serde_json::to_vec(value).expect("fixture JSON"), GAME)
}

/// The problems of a refused document, each with its pointer.
fn refused(bytes: &[u8]) -> Problems {
    match parse_standard_pack_realtime(bytes, GAME) {
        Ok(read) => panic!("refused, not read: {read:?}"),
        Err(issues) => issues
            .into_iter()
            .map(|issue| {
                assert_eq!(issue.file, STANDARD_PACK_REALTIME_FILE);
                (issue.problem, issue.pointer)
            })
            .collect(),
    }
}

fn refused_value(value: &Value) -> Problems {
    refused(&serde_json::to_vec(value).expect("fixture JSON"))
}

fn one(problem: StandardPackProblem, pointer: &str) -> Problems {
    vec![(problem, pointer.to_owned())]
}

/// What the tools read of [`PACKAGE`]: a `recognize_only` package of the game and server `test`,
/// 1280 by 720, with the example's pages and targets (Realtime S3 fix round 1: the pause button and
/// the corner template targets, the resume button a target that declares its `click`) and a target
/// that gives no box.
fn package() -> RealtimePackage {
    RealtimePackage {
        listed_server: "test".to_owned(),
        game: GAME.to_owned(),
        server: "test".to_owned(),
        recognize_only: true,
        base: (1280, 720),
        pages: [
            "battle_field",
            "battle_paused",
            "boss_field",
            "boss_paused",
            "result",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect(),
        targets: [
            ("battle/pause_button", RealtimeTargetBox::Matched),
            ("paused/resume_button", RealtimeTargetBox::Declared),
            ("boss/hud_corner", RealtimeTargetBox::Matched),
            ("boss/label", RealtimeTargetBox::Boxless),
        ]
        .into_iter()
        .map(|(id, boxed)| (id.to_owned(), boxed))
        .collect(),
        sample_frames: 1,
        reads_models: false,
    }
}

fn packages(package: RealtimePackage) -> BTreeMap<String, RealtimePackage> {
    BTreeMap::from([(PACKAGE.to_owned(), package)])
}

/// The problems the references give the document `value` (read first) over `packages`.
fn referenced(value: &Value, packages: &BTreeMap<String, RealtimePackage>) -> Problems {
    let read = read(value).unwrap_or_else(|issues| panic!("the document reads: {issues:?}"));
    check_standard_pack_realtime_references(&read, packages)
        .into_iter()
        .map(|issue| {
            assert_eq!(issue.file, STANDARD_PACK_REALTIME_FILE);
            (issue.problem, issue.pointer)
        })
        .collect()
}

#[test]
fn realtime_s1_the_example_reads_to_its_servers_and_sets() {
    let read = read(&example()).unwrap_or_else(|issues| panic!("the example reads: {issues:?}"));
    assert_eq!(read.game, GAME);
    assert_eq!(read.servers.len(), 1);
    let server = read.server("test").expect("the server's entry");
    assert!(read.server("other").is_none());
    assert_eq!(server.package_id, PACKAGE);
    assert_eq!(server.settle_within_ms, 2000);
    assert_eq!(
        server.sets,
        [
            RealtimeSet {
                id: "field".to_owned(),
                battle_pages: vec!["battle_field".to_owned()],
                paused_pages: vec!["battle_paused".to_owned()],
                pause: RealtimeClick::Target {
                    target_id: "battle/pause_button".to_owned()
                },
                resume: RealtimeClick::Target {
                    target_id: "paused/resume_button".to_owned()
                },
                confirm_within_ms: 1500,
                max_presses: 1,
                repress_after_ms: 800,
                resume_lead_ms: 0,
                operable_while_paused: true,
            },
            RealtimeSet {
                id: "boss".to_owned(),
                battle_pages: vec!["boss_field".to_owned()],
                paused_pages: vec!["boss_paused".to_owned()],
                pause: RealtimeClick::Offset {
                    target_id: "boss/hud_corner".to_owned(),
                    offset: RealtimeBox {
                        x: 8,
                        y: 8,
                        width: 40,
                        height: 40
                    },
                },
                resume: RealtimeClick::Rect(RealtimeBox {
                    x: 560,
                    y: 420,
                    width: 160,
                    height: 60
                }),
                confirm_within_ms: 2500,
                max_presses: 2,
                repress_after_ms: 1200,
                resume_lead_ms: 3000,
                operable_while_paused: false,
            }
        ]
    );
    assert_eq!(server.sets[1].pause.target_id(), Some("boss/hud_corner"));
    assert_eq!(server.sets[1].resume.target_id(), None);
}

// The shape: an unknown member, a missing one, a member of another type, another version, another
// game, no JSON, a byte order mark and a member written twice, each the one problem at its
// pointer.
#[test]
fn realtime_s1_each_shape_problem_is_refused_at_its_pointer() {
    use crate::StandardPackProblem::{GameMismatch, Malformed};
    let rows: Vec<(Value, Problems)> = vec![
        (with("/extra", json!(1)), one(Malformed, "/extra")),
        (
            with("/servers/0/sets/0/extra", json!(true)),
            one(Malformed, "/servers/0/sets/0/extra"),
        ),
        (
            without("/servers/0/settle_within_ms"),
            one(Malformed, "/servers/0/settle_within_ms"),
        ),
        (
            without("/servers/0/sets/1/operable_while_paused"),
            one(Malformed, "/servers/0/sets/1/operable_while_paused"),
        ),
        (
            without("/servers/0/sets/0/resume_lead_ms"),
            one(Malformed, "/servers/0/sets/0/resume_lead_ms"),
        ),
        (
            with("/servers/0/sets/0/max_presses", json!("1")),
            one(Malformed, "/servers/0/sets/0/max_presses"),
        ),
        (
            with("/servers/0/sets/0/operable_while_paused", json!(1)),
            one(Malformed, "/servers/0/sets/0/operable_while_paused"),
        ),
        (
            with("/servers/0/sets/0/battle_pages", json!("battle_field")),
            one(Malformed, "/servers/0/sets/0/battle_pages"),
        ),
        (
            with("/schema_version", json!("actingcommand.realtime.v2")),
            one(Malformed, "/schema_version"),
        ),
        (with("/game", json!("other")), one(GameMismatch, "/game")),
        (with("/servers", json!({})), one(Malformed, "/servers")),
    ];
    for (document, expected) in rows {
        assert_eq!(refused_value(&document), expected, "{document}");
    }
    assert_eq!(refused(b"{"), one(Malformed, ""));
    assert_eq!(refused(b"[]"), one(Malformed, ""));
    let mut marked = b"\xEF\xBB\xBF".to_vec();
    marked.extend(serde_json::to_vec(&example()).expect("JSON"));
    assert_eq!(refused(&marked), one(Malformed, ""));
    let text = serde_json::to_string(&example()).expect("JSON");
    let twice = text.replacen(
        "\"game\":\"neutral\"",
        "\"game\":\"neutral\",\"game\":\"neutral\"",
        1,
    );
    assert_ne!(twice, text, "the fixture writes game once");
    assert_eq!(refused(twice.as_bytes()), one(Malformed, "/game"));
}

// The bounds: each list's count, each number's range, each id's length and the file's size, at
// what exceeds, `realtime_out_of_limits`; each bound itself reads.
#[test]
fn realtime_s1_each_bound_is_refused_out_of_limits() {
    use crate::StandardPackProblem::RealtimeOutOfLimits as Limits;
    let nine_servers = servers(9);
    let nine_sets = (0..9).map(set).collect::<Vec<_>>();
    let nine_pages = (0..9).map(|n| format!("battle_{n}")).collect::<Vec<_>>();
    let rows: Vec<(Value, &str)> = vec![
        (with("/servers", json!([])), "/servers"),
        (with("/servers", json!(nine_servers)), "/servers"),
        (with("/servers/0/sets", json!([])), "/servers/0/sets"),
        (with("/servers/0/sets", json!(nine_sets)), "/servers/0/sets"),
        (
            with("/servers/0/sets/0/battle_pages", json!([])),
            "/servers/0/sets/0/battle_pages",
        ),
        (
            with("/servers/0/sets/0/battle_pages", json!(nine_pages)),
            "/servers/0/sets/0/battle_pages",
        ),
        (
            with("/servers/0/settle_within_ms", json!(99)),
            "/servers/0/settle_within_ms",
        ),
        (
            with("/servers/0/settle_within_ms", json!(10_001)),
            "/servers/0/settle_within_ms",
        ),
        (
            with("/servers/0/sets/0/confirm_within_ms", json!(99)),
            "/servers/0/sets/0/confirm_within_ms",
        ),
        (
            with("/servers/0/sets/0/confirm_within_ms", json!(10_001)),
            "/servers/0/sets/0/confirm_within_ms",
        ),
        (
            with("/servers/0/sets/0/max_presses", json!(0)),
            "/servers/0/sets/0/max_presses",
        ),
        (
            with("/servers/0/sets/0/max_presses", json!(4)),
            "/servers/0/sets/0/max_presses",
        ),
        (
            with("/servers/0/sets/0/repress_after_ms", json!(10_001)),
            "/servers/0/sets/0/repress_after_ms",
        ),
        (
            with("/servers/0/sets/0/resume_lead_ms", json!(5_001)),
            "/servers/0/sets/0/resume_lead_ms",
        ),
        (
            with("/servers/0/sets/0/id", json!("a".repeat(65))),
            "/servers/0/sets/0/id",
        ),
        (
            with("/servers/0/sets/0/battle_pages/0", json!("")),
            "/servers/0/sets/0/battle_pages/0",
        ),
        (with("/servers/0/server", json!("")), "/servers/0/server"),
        (
            with("/servers/0/server", json!("s".repeat(65))),
            "/servers/0/server",
        ),
        (
            with("/servers/0/package_id", json!("p".repeat(129))),
            "/servers/0/package_id",
        ),
        (
            with("/servers/0/sets/0/pause/target_id", json!("")),
            "/servers/0/sets/0/pause/target_id",
        ),
        (
            with("/servers/0/sets/1/resume/width", json!(0)),
            "/servers/0/sets/1/resume/width",
        ),
        (
            with("/servers/0/sets/1/resume/x", json!(-1)),
            "/servers/0/sets/1/resume/x",
        ),
        (
            with("/servers/0/sets/1/resume/height", json!(16_385)),
            "/servers/0/sets/1/resume/height",
        ),
        (
            with("/servers/0/sets/1/pause/offset/x", json!(-16_385)),
            "/servers/0/sets/1/pause/offset/x",
        ),
    ];
    for (document, pointer) in rows {
        assert_eq!(refused_value(&document), one(Limits, pointer), "{document}");
    }
    let mut padded = serde_json::to_vec(&example()).expect("JSON");
    padded.resize(MAX_STANDARD_PACK_REALTIME_BYTES + 1, b' ');
    assert_eq!(refused(&padded), one(Limits, ""));

    let eight_servers = servers(MAX_REALTIME_SERVERS);
    let eight_sets = (0..MAX_REALTIME_SETS).map(set).collect::<Vec<_>>();
    for (pointer, value) in [
        ("/servers/0/settle_within_ms", json!(MIN_REALTIME_WINDOW_MS)),
        ("/servers/0/settle_within_ms", json!(MAX_REALTIME_WINDOW_MS)),
        ("/servers/0/sets/0/max_presses", json!(MAX_REALTIME_PRESSES)),
        ("/servers/0/sets/0/repress_after_ms", json!(0)),
        (
            "/servers/0/sets/0/resume_lead_ms",
            json!(MAX_REALTIME_RESUME_LEAD_MS),
        ),
        ("/servers/0/sets/1/pause/offset/x", json!(-8)),
        ("/servers/0/sets/0/id", json!("a".repeat(64))),
        ("/servers", json!(eight_servers)),
        ("/servers/0/sets", json!(eight_sets)),
    ] {
        let document = with(pointer, value);
        assert!(read(&document).is_ok(), "{pointer}: {document}");
    }
}

// The forms: a set id or a page id outside `[a-z][a-z0-9_]*`, a click of another kind (`point`
// too) or without one, a click with a member its kind does not have or without one it needs, an
// id with a control character and a box's number that is no integer, each `malformed` at it.
#[test]
fn realtime_s1_ids_and_clicks_outside_their_form_are_malformed() {
    use crate::StandardPackProblem::Malformed;
    let rows: Vec<(Value, &str)> = vec![
        (
            with("/servers/0/sets/0/id", json!("Field")),
            "/servers/0/sets/0/id",
        ),
        (
            with("/servers/0/sets/0/paused_pages/0", json!("1_paused")),
            "/servers/0/sets/0/paused_pages/0",
        ),
        (
            with(
                "/servers/0/sets/0/pause",
                json!({"kind": "point", "x": 1, "y": 1}),
            ),
            "/servers/0/sets/0/pause/kind",
        ),
        (
            with(
                "/servers/0/sets/0/pause",
                json!({"target_id": "battle/pause_button"}),
            ),
            "/servers/0/sets/0/pause/kind",
        ),
        (
            with("/servers/0/sets/0/pause/x", json!(1)),
            "/servers/0/sets/0/pause/x",
        ),
        (
            without("/servers/0/sets/1/pause/target_id"),
            "/servers/0/sets/1/pause/target_id",
        ),
        (
            without("/servers/0/sets/1/pause/offset/height"),
            "/servers/0/sets/1/pause/offset/height",
        ),
        (
            with("/servers/0/sets/0/resume/target_id", json!("a\u{7}b")),
            "/servers/0/sets/0/resume/target_id",
        ),
        (
            with("/servers/0/sets/1/resume/x", json!(1.5)),
            "/servers/0/sets/1/resume/x",
        ),
        (
            with("/servers/0/sets/0/pause", json!("target")),
            "/servers/0/sets/0/pause",
        ),
    ];
    for (document, pointer) in rows {
        assert_eq!(
            refused_value(&document),
            one(Malformed, pointer),
            "{document}"
        );
    }
}

// A server written twice, a set id written twice within its server and a page written twice in
// one list are `realtime_duplicate`; a page in both lists of one set, or in a list of an earlier
// set of the server, `realtime_role_conflict`; each at the later. The same page in two servers'
// sets reads.
#[test]
fn realtime_s1_duplicates_and_a_page_in_two_parts_are_refused() {
    use crate::StandardPackProblem::{RealtimeDuplicate, RealtimeRoleConflict};
    let server = example()["servers"][0].clone();
    let rows: Vec<(Value, Problems)> = vec![
        (
            with("/servers", json!([server.clone(), server.clone()])),
            one(RealtimeDuplicate, "/servers/1/server"),
        ),
        (
            with("/servers/0/sets/1/id", json!("field")),
            one(RealtimeDuplicate, "/servers/0/sets/1/id"),
        ),
        (
            with(
                "/servers/0/sets/0/battle_pages",
                json!(["battle_field", "battle_field"]),
            ),
            one(RealtimeDuplicate, "/servers/0/sets/0/battle_pages/1"),
        ),
        (
            with("/servers/0/sets/0/paused_pages", json!(["battle_field"])),
            one(RealtimeRoleConflict, "/servers/0/sets/0/paused_pages/0"),
        ),
        (
            with("/servers/0/sets/1/battle_pages", json!(["battle_field"])),
            one(RealtimeRoleConflict, "/servers/0/sets/1/battle_pages/0"),
        ),
        (
            with("/servers/0/sets/1/paused_pages", json!(["battle_paused"])),
            one(RealtimeRoleConflict, "/servers/0/sets/1/paused_pages/0"),
        ),
    ];
    for (document, expected) in rows {
        assert_eq!(refused_value(&document), expected, "{document}");
    }
    let mut other = server;
    other["server"] = json!("other");
    let document = with("/servers", json!([example()["servers"][0].clone(), other]));
    assert!(read(&document).is_ok(), "{document}");
}

// The references: the example over its package passes; a package `bundle.json` does not list,
// one listed under another server or naming another game or server, one that is not
// `recognize_only`, a page, a target and a target that gives no box the package does not have,
// and a box that does not fit its base, each at its pointer, in file order.
#[test]
fn realtime_s1_the_references_hold_the_package_its_pages_targets_and_boxes() {
    use crate::StandardPackProblem::{
        PackageNotListed, RealtimeClickOutside, RealtimeIdentityMismatch,
        RealtimePackageIneligible, RealtimePageUnknown, RealtimeTargetBoxless,
        RealtimeTargetUnknown,
    };
    let example = example();
    assert_eq!(referenced(&example, &packages(package())), []);
    assert_eq!(
        referenced(&example, &BTreeMap::new()),
        one(PackageNotListed, PACKAGE_POINTER)
    );
    for changed in [
        RealtimePackage {
            listed_server: "other".to_owned(),
            ..package()
        },
        RealtimePackage {
            server: "other".to_owned(),
            ..package()
        },
        RealtimePackage {
            game: "other".to_owned(),
            ..package()
        },
    ] {
        assert_eq!(
            referenced(&example, &packages(changed)),
            one(RealtimeIdentityMismatch, PACKAGE_POINTER)
        );
    }
    assert_eq!(
        referenced(
            &example,
            &packages(RealtimePackage {
                server: "other".to_owned(),
                recognize_only: false,
                ..package()
            })
        ),
        vec![
            (RealtimeIdentityMismatch, PACKAGE_POINTER.to_owned()),
            (RealtimePackageIneligible, PACKAGE_POINTER.to_owned()),
        ]
    );
    let mut fewer = package();
    fewer.pages.remove("boss_paused");
    fewer.targets.remove("paused/resume_button");
    assert_eq!(
        referenced(&example, &packages(fewer)),
        vec![
            (
                RealtimeTargetUnknown,
                "/servers/0/sets/0/resume/target_id".to_owned()
            ),
            (
                RealtimePageUnknown,
                "/servers/0/sets/1/paused_pages/0".to_owned()
            ),
        ]
    );
    assert_eq!(
        referenced(
            &with("/servers/0/sets/0/pause/target_id", json!("boss/label")),
            &packages(package())
        ),
        one(RealtimeTargetBoxless, "/servers/0/sets/0/pause/target_id")
    );
    // Realtime S3 fix round 1 (the coordinator's rulings of 12-20 on S3, item 7): the box the
    // Runtime's judgement presses. An `offset` click takes a template's matched box only, so one
    // that follows a target declaring its `click` gives none; a `target` click takes that `click`.
    assert_eq!(
        referenced(
            &with(
                "/servers/0/sets/1/pause/target_id",
                json!("paused/resume_button")
            ),
            &packages(package())
        ),
        one(RealtimeTargetBoxless, "/servers/0/sets/1/pause/target_id")
    );
    for (boxed, presses) in [
        (RealtimeTargetBox::Matched, [true, true, true]),
        (RealtimeTargetBox::Declared, [true, false, true]),
        (RealtimeTargetBox::Boxless, [false, false, true]),
    ] {
        let clicks = [
            RealtimeClick::Target {
                target_id: "t".to_owned(),
            },
            RealtimeClick::Offset {
                target_id: "t".to_owned(),
                offset: RealtimeBox {
                    x: 0,
                    y: 0,
                    width: 1,
                    height: 1,
                },
            },
            RealtimeClick::Rect(RealtimeBox {
                x: 0,
                y: 0,
                width: 1,
                height: 1,
            }),
        ];
        assert_eq!(
            clicks.map(|click| click.presses_on(boxed)),
            presses,
            "{boxed:?}"
        );
    }
    assert_eq!(
        referenced(
            &example,
            &packages(RealtimePackage {
                base: (700, 480),
                ..package()
            })
        ),
        one(RealtimeClickOutside, "/servers/0/sets/1/resume")
    );
    assert_eq!(
        referenced(
            &example,
            &packages(RealtimePackage {
                base: (30, 720),
                ..package()
            })
        ),
        vec![
            (
                RealtimeClickOutside,
                "/servers/0/sets/1/pause/offset".to_owned()
            ),
            (RealtimeClickOutside, "/servers/0/sets/1/resume".to_owned()),
        ]
    );
    // A box that ends on the base's edge fits.
    assert_eq!(
        referenced(
            &example,
            &packages(RealtimePackage {
                base: (720, 480),
                ..package()
            })
        ),
        []
    );
}

// A package whose target consensus takes several frames, or whose recognition pack reads with a
// model, is advised of (the coordinator's rulings of 12-20, item 11), never refused; a package of
// one frame and no model, and one no entry's package, are not.
#[test]
fn realtime_s1_a_slow_recognition_is_advised_not_refused() {
    let example = read(&example()).expect("the example reads");
    let slow = packages(RealtimePackage {
        sample_frames: 3,
        reads_models: true,
        ..package()
    });
    assert!(check_standard_pack_realtime_references(&example, &slow).is_empty());
    assert_eq!(
        realtime_recognition_advice(&example, &slow),
        [
            (0, RealtimeAdvice::Consensus { frames: 3 }),
            (0, RealtimeAdvice::Models)
        ]
    );
    assert_eq!(
        realtime_recognition_advice(&example, &packages(package())),
        []
    );
    assert_eq!(realtime_recognition_advice(&example, &BTreeMap::new()), []);
}

// A bundle that carries `realtime.json` declares `package` 53 (the coordinator's rulings of 12-20:
// 52 is another slice's), `realtime_undeclared` below it.
#[test]
fn realtime_s1_a_bundle_that_carries_the_file_needs_package_53() {
    assert_eq!(REALTIME_PACKAGE_REVISION, 53);
    let need = BundleRevisionNeed::Realtime;
    assert_eq!(need.revision(), REALTIME_PACKAGE_REVISION);
    assert_eq!(need.problem(), StandardPackProblem::RealtimeUndeclared);
    assert_eq!(need.problem().as_str(), "realtime_undeclared");
    assert!(need.declared_by([53, 53]));
    assert!(!need.declared_by([3, 52]));
    assert_eq!(STANDARD_PACK_REALTIME_FILE, "realtime.json");
}
