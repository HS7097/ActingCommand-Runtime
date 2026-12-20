// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #522 C2a (the coordinator's rulings of 12-20 on the first-run calibration, items 1, 3,
//! 8, 16 and 17), the reader of a game root's `display-calibration.json` and its check against the
//! root's page list and feature packages: the neutral example reads to its pages and marks; every
//! refusal of the reader is at its pointer, one problem each (the shape, the bounds, the forms of
//! ids, a page or a mark written twice); the references hold each page to `pages.json` and each
//! mark to every feature package (a template target searched at 1000 alone, within a rectangle of
//! the base whose place is told on both axes or that declares its anchor); a mark's place is told
//! as the recording grows its box; and a bundle that carries the file needs `package` 56. A made-up
//! game `neutral`; every id is a placeholder.

use super::*;
use crate::{BundleRevisionNeed, StandardPackPage, StandardPackPageKind, StandardPackPagesVersion};
use serde_json::json;

const GAME: &str = "neutral";

/// The problems of a refused document or of its references, each with its pointer, in order.
type Problems = Vec<(StandardPackProblem, String)>;

/// The neutral example: two pages, the second naming a mark of the first again.
fn example() -> Value {
    json!({
        "schema_version": "actingcommand.display-calibration.v1",
        "game": GAME,
        "pages": [
            {"page": "home", "marks": ["home/left_mark", "home/right_mark"]},
            {"page": "menu", "marks": ["menu/title", "home/left_mark", "menu/corner"]}
        ]
    })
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

fn read(value: &Value) -> Result<StandardPackDisplayCalibration, Vec<StandardPackRootIssue>> {
    parse_standard_pack_display_calibration(&serde_json::to_vec(value).expect("fixture JSON"), GAME)
}

/// The problems of a refused document, each with its pointer.
fn refused(bytes: &[u8]) -> Problems {
    match parse_standard_pack_display_calibration(bytes, GAME) {
        Ok(read) => panic!("refused, not read: {read:?}"),
        Err(issues) => issues
            .into_iter()
            .map(|issue| {
                assert_eq!(issue.file, STANDARD_PACK_DISPLAY_CALIBRATION_FILE);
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

/// The root's page list: `home` and `menu`, one feature package.
fn page_list() -> StandardPackPages {
    StandardPackPages {
        schema_version: StandardPackPagesVersion::V1,
        game: GAME.to_owned(),
        features: vec!["neutral.test.features".to_owned()],
        pages: ["home", "menu"]
            .into_iter()
            .map(|id| StandardPackPage {
                id: id.to_owned(),
                kind: StandardPackPageKind::Page,
            })
            .collect(),
    }
}

/// A template target searched at 1000 alone within `region`, of a 40 by 20 template.
fn template(region: Option<DisplayCalibrationBox>, anchored: bool) -> DisplayCalibrationTarget {
    DisplayCalibrationTarget::Template(DisplayCalibrationTemplate {
        factors_milli: vec![1000],
        region,
        template: (40, 20),
        anchored,
    })
}

fn rect(x: i64, y: i64, width: i64, height: i64) -> Option<DisplayCalibrationBox> {
    Some(DisplayCalibrationBox {
        x,
        y,
        width,
        height,
    })
}

/// A feature package of a 1280 by 720 base whose targets are the example's and one of each
/// refused kind: `home/left_mark` the box the recording grows around a crop at (10, 5), against
/// the start edges; `home/right_mark` around a crop at (1230, 600), against the end edge across;
/// `menu/title` around a crop at (600, 40); `menu/corner` a declared area with its own anchor;
/// `menu/scaled` searched at two factors; `menu/whole` over the whole frame; `menu/area` a declared
/// area without an anchor; `menu/colour` no template.
fn package() -> DisplayCalibrationPackage {
    let mut scaled = template(rect(552, 0, 136, 108), false);
    if let DisplayCalibrationTarget::Template(scaled) = &mut scaled {
        scaled.factors_milli = vec![1000, 900];
    }
    DisplayCalibrationPackage {
        base: (1280, 720),
        targets: [
            ("home/left_mark", template(rect(0, 0, 98, 73), false)),
            ("home/right_mark", template(rect(1182, 552, 98, 116), false)),
            ("menu/title", template(rect(552, 0, 136, 108), false)),
            ("menu/corner", template(rect(0, 0, 320, 180), true)),
            ("menu/scaled", scaled),
            ("menu/whole", template(None, false)),
            ("menu/area", template(rect(0, 0, 320, 180), false)),
            ("menu/colour", DisplayCalibrationTarget::Other),
        ]
        .into_iter()
        .map(|(id, target)| (id.to_owned(), target))
        .collect(),
    }
}

/// The problems the references give the document `value` (read first) over `pages` and
/// `features`.
fn referenced(
    value: &Value,
    pages: Option<&StandardPackPages>,
    features: &[DisplayCalibrationPackage],
) -> Problems {
    let read = read(value).unwrap_or_else(|issues| panic!("the document reads: {issues:?}"));
    check_standard_pack_display_calibration_references(&read, pages, features)
        .into_iter()
        .map(|issue| {
            assert_eq!(issue.file, STANDARD_PACK_DISPLAY_CALIBRATION_FILE);
            (issue.problem, issue.pointer)
        })
        .collect()
}

// The example reads to its pages in file order, each with its marks as written; a mark may stand
// on two pages.
#[test]
fn c2a_the_example_reads_to_its_pages_and_marks() {
    let read = read(&example()).unwrap_or_else(|issues| panic!("the example reads: {issues:?}"));
    assert_eq!(
        read,
        StandardPackDisplayCalibration {
            game: GAME.to_owned(),
            pages: vec![
                DisplayCalibrationPage {
                    page: "home".to_owned(),
                    marks: vec!["home/left_mark".to_owned(), "home/right_mark".to_owned()],
                },
                DisplayCalibrationPage {
                    page: "menu".to_owned(),
                    marks: vec![
                        "menu/title".to_owned(),
                        "home/left_mark".to_owned(),
                        "menu/corner".to_owned()
                    ],
                },
            ],
        }
    );
    assert_eq!(
        STANDARD_PACK_DISPLAY_CALIBRATION_FILE,
        "display-calibration.json"
    );
}

// The shape: an unknown member, a missing one, a member of another type, another version, another
// game, no JSON, no object, a byte order mark and a member written twice, each the one problem at
// its pointer.
#[test]
fn c2a_each_shape_problem_is_refused_at_its_pointer() {
    use crate::StandardPackProblem::{GameMismatch, Malformed};
    let rows: Vec<(Value, Problems)> = vec![
        (with("/extra", json!(1)), one(Malformed, "/extra")),
        (
            with("/pages/0/extra", json!(true)),
            one(Malformed, "/pages/0/extra"),
        ),
        (without("/pages/1/marks"), one(Malformed, "/pages/1/marks")),
        (without("/pages/0/page"), one(Malformed, "/pages/0/page")),
        (
            without("/schema_version"),
            one(Malformed, "/schema_version"),
        ),
        (without("/game"), one(Malformed, "/game")),
        (without("/pages"), one(Malformed, "/pages")),
        (with("/pages", json!({})), one(Malformed, "/pages")),
        (with("/pages/0", json!("home")), one(Malformed, "/pages/0")),
        (
            with("/pages/0/marks", json!("home/left_mark")),
            one(Malformed, "/pages/0/marks"),
        ),
        (
            with("/pages/0/marks/1", json!(7)),
            one(Malformed, "/pages/0/marks/1"),
        ),
        (
            with("/pages/0/page", json!(1)),
            one(Malformed, "/pages/0/page"),
        ),
        (
            with(
                "/schema_version",
                json!("actingcommand.display-calibration.v2"),
            ),
            one(Malformed, "/schema_version"),
        ),
        (with("/game", json!(1)), one(Malformed, "/game")),
        (with("/game", json!("other")), one(GameMismatch, "/game")),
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

// The bounds: no page and five, one mark and nine, an empty and a 65-byte page, an empty and a
// 129-byte mark and the file's size, `display_calibration_out_of_limits` at what exceeds; each
// bound itself reads.
#[test]
fn c2a_each_bound_is_refused_out_of_limits() {
    use crate::StandardPackProblem::DisplayCalibrationOutOfLimits as Limits;
    let page = |n: usize| json!({"page": format!("page_{n}"), "marks": ["mark/a", "mark/b"]});
    let five_pages = (0..5).map(page).collect::<Vec<_>>();
    let nine_marks = (0..9).map(|n| format!("mark/{n}")).collect::<Vec<_>>();
    let rows: Vec<(Value, &str)> = vec![
        (with("/pages", json!([])), "/pages"),
        (with("/pages", json!(five_pages)), "/pages"),
        (with("/pages/0/marks", json!(["mark/a"])), "/pages/0/marks"),
        (with("/pages/0/marks", json!(nine_marks)), "/pages/0/marks"),
        (with("/pages/0/page", json!("")), "/pages/0/page"),
        (
            with("/pages/0/page", json!("a".repeat(65))),
            "/pages/0/page",
        ),
        (with("/pages/1/marks/0", json!("")), "/pages/1/marks/0"),
        (
            with("/pages/1/marks/0", json!("m".repeat(129))),
            "/pages/1/marks/0",
        ),
    ];
    for (document, pointer) in rows {
        assert_eq!(refused_value(&document), one(Limits, pointer), "{document}");
    }
    let mut padded = serde_json::to_vec(&example()).expect("JSON");
    padded.resize(MAX_STANDARD_PACK_DISPLAY_CALIBRATION_BYTES + 1, b' ');
    assert_eq!(refused(&padded), one(Limits, ""));

    let four_pages = (0..MAX_DISPLAY_CALIBRATION_PAGES)
        .map(page)
        .collect::<Vec<_>>();
    let eight_marks = (0..MAX_DISPLAY_CALIBRATION_MARKS)
        .map(|n| format!("mark/{n}"))
        .collect::<Vec<_>>();
    for (pointer, value) in [
        ("/pages", json!(four_pages)),
        ("/pages/0/marks", json!(eight_marks)),
        ("/pages/0/page", json!("a".repeat(64))),
        ("/pages/1/marks/0", json!("m".repeat(128))),
    ] {
        let document = with(pointer, value);
        assert!(read(&document).is_ok(), "{document}");
    }
    let mut filled = serde_json::to_vec(&example()).expect("JSON");
    filled.resize(MAX_STANDARD_PACK_DISPLAY_CALIBRATION_BYTES, b' ');
    assert!(parse_standard_pack_display_calibration(&filled, GAME).is_ok());
    assert_eq!(
        (
            MAX_DISPLAY_CALIBRATION_PAGES,
            MIN_DISPLAY_CALIBRATION_MARKS,
            MAX_DISPLAY_CALIBRATION_MARKS
        ),
        (4, 2, 8)
    );
}

// A page outside the form of a page id and a mark with a control character are malformed; a page
// written a second time and a mark written twice on one page are `display_calibration_duplicate` at
// the later; the same mark on two pages reads.
#[test]
fn c2a_forms_and_duplicates_are_refused_at_the_later() {
    use crate::StandardPackProblem::{DisplayCalibrationDuplicate as Duplicate, Malformed};
    let rows: Vec<(Value, Problems)> = vec![
        (
            with("/pages/0/page", json!("Home")),
            one(Malformed, "/pages/0/page"),
        ),
        (
            with("/pages/0/page", json!("9home")),
            one(Malformed, "/pages/0/page"),
        ),
        (
            with("/pages/0/marks/0", json!("home/\nleft")),
            one(Malformed, "/pages/0/marks/0"),
        ),
        (
            with("/pages/1/page", json!("home")),
            one(Duplicate, "/pages/1/page"),
        ),
        (
            with("/pages/1/marks/2", json!("menu/title")),
            one(Duplicate, "/pages/1/marks/2"),
        ),
    ];
    for (document, expected) in rows {
        assert_eq!(refused_value(&document), expected, "{document}");
    }
    let read = read(&example()).expect("the example reads");
    for page in &read.pages {
        assert!(
            page.marks.iter().any(|mark| mark == "home/left_mark"),
            "{page:?}"
        );
    }
}

// The references: the example over its feature package keeps every rule; a root without
// `pages.json` is `pages_missing` on the whole document and nothing more; a page `pages.json` does
// not list `display_calibration_page_unknown`; a mark no package has, one that is no template, one
// searched at two factors, one over the whole frame and one in a declared area without an anchor,
// each its word at the mark; a declared area with its own anchor is taken. Over two feature
// packages a mark is judged in each, every problem once, in the order the packages first show it.
#[test]
fn c2a_the_references_hold_the_pages_and_every_feature_package_s_marks() {
    use crate::StandardPackProblem::{
        DisplayCalibrationMarkNotTemplate as NotTemplate, DisplayCalibrationMarkScaled as Scaled,
        DisplayCalibrationMarkUnboxed as Unboxed, DisplayCalibrationMarkUnknown as Unknown,
        DisplayCalibrationMarkUnplaced as Unplaced, DisplayCalibrationPageUnknown as PageUnknown,
        PagesMissing,
    };
    let pages = page_list();
    assert_eq!(referenced(&example(), Some(&pages), &[package()]), []);
    assert_eq!(
        referenced(&example(), None, &[package()]),
        one(PagesMissing, "")
    );

    let refused = json!({
        "schema_version": "actingcommand.display-calibration.v1",
        "game": GAME,
        "pages": [
            {"page": "lobby", "marks": ["home/left_mark", "home/absent"]},
            {"page": "menu", "marks": ["menu/colour", "menu/scaled", "menu/whole", "menu/area",
                                       "menu/corner"]}
        ]
    });
    let expected: Problems = vec![
        (PageUnknown, "/pages/0/page".to_owned()),
        (Unknown, "/pages/0/marks/1".to_owned()),
        (NotTemplate, "/pages/1/marks/0".to_owned()),
        (Scaled, "/pages/1/marks/1".to_owned()),
        (Unboxed, "/pages/1/marks/2".to_owned()),
        (Unplaced, "/pages/1/marks/3".to_owned()),
    ];
    assert_eq!(referenced(&refused, Some(&pages), &[package()]), expected);

    // A second feature package without `home/right_mark` and whose `menu/title` is searched at two
    // factors and over the whole frame; `menu/scaled` is scaled in both, said once.
    let mut other = package();
    other.targets.remove("home/right_mark");
    other.targets.insert(
        "menu/title".to_owned(),
        DisplayCalibrationTarget::Template(DisplayCalibrationTemplate {
            factors_milli: vec![1000, 1100],
            region: None,
            template: (80, 30),
            anchored: false,
        }),
    );
    let both = json!({
        "schema_version": "actingcommand.display-calibration.v1",
        "game": GAME,
        "pages": [
            {"page": "home", "marks": ["home/left_mark", "home/right_mark"]},
            {"page": "menu", "marks": ["menu/title", "menu/scaled"]}
        ]
    });
    assert_eq!(
        referenced(&both, Some(&pages), &[package(), other]),
        vec![
            (Unknown, "/pages/0/marks/1".to_owned()),
            (Scaled, "/pages/1/marks/0".to_owned()),
            (Unboxed, "/pages/1/marks/0".to_owned()),
            (Scaled, "/pages/1/marks/1".to_owned()),
        ]
    );
    assert_eq!(
        referenced(&both, Some(&pages), &[package()]),
        one(Scaled, "/pages/1/marks/1")
    );
}

// A mark's place along one axis is told as the recording grows a crop into its box and read
// backwards: a box off the start edge, one at the start edge and off the end edge, and one the end
// edge cuts are told; a box across the whole axis, a declared area, a box at the start edge whose
// crop lies more than one margin inside it, a box before the base and one narrower than the
// template grown are not.
#[test]
fn c2a_a_mark_s_place_is_told_as_the_recording_grows_its_box() {
    let margin = DISPLAY_CALIBRATION_SEARCH_MARGIN_PX;
    assert_eq!(margin, 48);
    // A crop at 100: the box 52 to 188.
    assert!(display_calibration_axis_known(
        52,
        40 + 2 * margin,
        40,
        1280
    ));
    // A crop at 10 against the start edge: the box 0 to 98.
    assert!(display_calibration_axis_known(0, 98, 40, 1280));
    // A crop at 1230 against the end edge: the box 1182 to 1280.
    assert!(display_calibration_axis_known(1182, 98, 40, 1280));
    assert!(!display_calibration_axis_known(0, 1280, 40, 1280));
    assert!(!display_calibration_axis_known(100, 500, 40, 1280));
    assert!(!display_calibration_axis_known(0, 200, 40, 1280));
    assert!(!display_calibration_axis_known(-5, 100, 40, 1280));
    assert!(!display_calibration_axis_known(10, 20, 40, 1280));
    // A crop that would begin after the base's end less the template.
    assert!(!display_calibration_axis_known(1200, 80, 40, 1280));
}

// A bundle that carries `display-calibration.json` declares `package` 56 (the coordinator's
// rulings of 12-20, item 17: 55 is another slice's), `display_calibration_undeclared` below it.
#[test]
fn c2a_a_bundle_that_carries_the_file_needs_package_56() {
    assert_eq!(DISPLAY_CALIBRATION_PACKAGE_REVISION, 56);
    let need = BundleRevisionNeed::DisplayCalibration;
    assert_eq!(need.revision(), DISPLAY_CALIBRATION_PACKAGE_REVISION);
    assert_eq!(
        need.problem(),
        StandardPackProblem::DisplayCalibrationUndeclared
    );
    assert_eq!(need.problem().as_str(), "display_calibration_undeclared");
    assert!(need.declared_by([56, 56]));
    assert!(!need.declared_by([3, 55]));
}
