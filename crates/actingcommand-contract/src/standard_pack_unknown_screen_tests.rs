// SPDX-License-Identifier: AGPL-3.0-only

//! The member `unknown_screen` of a game root's `interrupts.json` (the owner's direction of 12-25;
//! the coordinator's rulings of 12-25 on the unknown screen), as the file's one parser reads it and
//! as it is held to the root's feature packages: the example reads and writes back as written, and a
//! file without the member is what it was; each bound is read and what lies past it refused; every
//! member is required and no other read; a word twice in one list or in both, a position's id twice
//! and a box outside the base are each their own problem; and every feature package has the targets
//! the member names, of their kinds. A made-up game and made-up words: no real game's.

use super::*;
use crate::standard_pack::{
    StandardPackInterrupts, StandardPackPages, parse_standard_pack_interrupts,
    parse_standard_pack_pages,
};
use serde_json::{Value, json};

const GAME: &str = "neutral";

fn bytes(value: &Value) -> Vec<u8> {
    serde_json::to_vec(value).expect("fixture JSON")
}

fn pages() -> StandardPackPages {
    parse_standard_pack_pages(
        &bytes(&json!({
            "schema_version": "actingcommand.pages.v1",
            "game": GAME,
            "features": ["neutral.test.features"],
            "pages": [{"id": "home", "kind": "page"}, {"id": "notice", "kind": "overlay"}]
        })),
        Some(GAME),
    )
    .expect("the page list")
}

/// A place to press: a box with its anchor.
fn position(id: &str, x: i32, y: i32) -> Value {
    json!({"id": id, "x": x, "y": y, "width": 60, "height": 48, "display_anchor": "top_left"})
}

/// The member that keeps every rule, its members in the order the reader has them.
fn unknown_screen() -> Value {
    json!({
        "text_target": "unknown/text",
        "close_words": ["close-a", "close-b"],
        "choice_words": ["choice-a", "choice-b"],
        "icon_targets": ["unknown/back"],
        "positions": [
            position("blank", 20, 560),
            {"id": "middle", "x": 560, "y": 300, "width": 160, "height": 120},
        ],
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

/// `interrupts.json` with no entry and the member `declared`.
fn file(declared: Value) -> Value {
    json!({
        "schema_version": "actingcommand.interrupts.v1",
        "game": GAME,
        "interrupts": [],
        "unknown_screen": declared
    })
}

fn read(declared: Value) -> Result<StandardPackInterrupts, StandardPackRootIssue> {
    parse_standard_pack_interrupts(&bytes(&file(declared)), Some(GAME), &pages())
}

fn refused(declared: Value) -> StandardPackRootIssue {
    match read(declared.clone()) {
        Ok(_) => panic!("read: {declared}"),
        Err(issue) => issue,
    }
}

fn at(problem: StandardPackProblem, pointer: &str) -> StandardPackRootIssue {
    StandardPackRootIssue {
        file: STANDARD_PACK_INTERRUPTS_FILE,
        problem,
        pointer: pointer.to_owned(),
    }
}

/// `count` words that begin with `prefix`, each once.
fn words(prefix: &str, count: usize) -> Value {
    json!(
        (0..count)
            .map(|index| format!("{prefix}-{index}"))
            .collect::<Vec<_>>()
    )
}

/// `count` places to press, each id once.
fn positions(count: usize) -> Value {
    json!(
        (0..count)
            .map(|index| position(&format!("p{index}"), 0, 0))
            .collect::<Vec<_>>()
    )
}

// The member reads to its typed form, a position with its anchor and one without, and the file
// writes back as it was read. A file without the member has none, and it writes back byte for byte
// as it was written before the member existed; one that writes it `null` has none either.
#[test]
fn us1_the_member_reads_as_written_and_a_file_without_it_is_as_before() {
    let interrupts = read(unknown_screen()).expect("a member that keeps every rule");
    let declared = interrupts.unknown_screen.clone().expect("the member");
    assert_eq!(declared.text_target, "unknown/text");
    assert_eq!(declared.close_words, ["close-a", "close-b"]);
    assert_eq!(declared.choice_words, ["choice-a", "choice-b"]);
    assert_eq!(declared.icon_targets, ["unknown/back"]);
    assert_eq!(
        declared.positions,
        [
            UnknownScreenPosition {
                id: "blank".to_owned(),
                x: 20,
                y: 560,
                width: 60,
                height: 48,
                display_anchor: Some(DisplayAnchor::TopLeft),
            },
            UnknownScreenPosition {
                id: "middle".to_owned(),
                x: 560,
                y: 300,
                width: 160,
                height: 120,
                display_anchor: None,
            },
        ]
    );
    assert!(!declared.back_key);
    assert_eq!(
        (
            declared.settle_ms,
            declared.after_press_ms,
            declared.max_presses,
            declared.max_ms
        ),
        (8_000, 2_000, 8, 120_000)
    );
    assert_eq!(
        serde_json::to_value(&interrupts).expect("the file"),
        file(unknown_screen())
    );

    let before = concat!(
        r#"{"schema_version":"actingcommand.interrupts.v1","game":"neutral","interrupts":["#,
        r#"{"page":"notice","handlers":["neutral.test.close"],"then":"resume","max_per_run":3}]}"#
    );
    let interrupts = parse_standard_pack_interrupts(before.as_bytes(), Some(GAME), &pages())
        .expect("a file without the member");
    assert_eq!(interrupts.unknown_screen, None);
    assert_eq!(
        serde_json::to_string(&interrupts).expect("the file"),
        before
    );
    assert_eq!(
        read(Value::Null)
            .expect("a member that holds nothing")
            .unknown_screen,
        None
    );
}

// Each bound itself is read: the shortest and the longest target id and word (counted in
// characters, not bytes), the fewest and the most of each list, and both ends of each number.
#[test]
fn us1_each_bound_is_read() {
    for (member, value) in [
        ("text_target", json!("t")),
        ("text_target", json!("t".repeat(128))),
        ("close_words", words("close", 1)),
        ("close_words", words("close", 32)),
        ("close_words", json!(["x"])),
        ("close_words", json!(["\u{e9}".repeat(32)])),
        ("choice_words", json!([])),
        ("choice_words", words("choice", 64)),
        ("choice_words", json!(["y".repeat(32)])),
        ("icon_targets", json!([])),
        ("icon_targets", words("unknown/icon", 8)),
        ("icon_targets", json!(["i".repeat(128)])),
        ("positions", positions(1)),
        ("positions", positions(8)),
        ("positions", json!([position(&"p".repeat(64), 0, 0)])),
        ("back_key", json!(true)),
        ("settle_ms", json!(3_000)),
        ("settle_ms", json!(60_000)),
        ("after_press_ms", json!(500)),
        ("after_press_ms", json!(10_000)),
        ("max_presses", json!(1)),
        ("max_presses", json!(16)),
        ("max_ms", json!(10_000)),
        ("max_ms", json!(300_000)),
    ] {
        if let Err(issue) = read(with(member, value.clone())) {
            panic!("{member} {value}: {issue}");
        }
    }
}

// What lies one past a bound is `unknown_screen_out_of_limits` at what exceeds: the list, the word,
// the id or the number.
#[test]
fn us1_one_past_each_bound_is_out_of_limits_at_what_exceeds() {
    for (member, value, pointer) in [
        ("text_target", json!(""), "text_target"),
        ("text_target", json!("t".repeat(129)), "text_target"),
        ("close_words", json!([]), "close_words"),
        ("close_words", words("close", 33), "close_words"),
        ("close_words", json!(["close-a", ""]), "close_words/1"),
        ("close_words", json!(["x".repeat(33)]), "close_words/0"),
        ("choice_words", words("choice", 65), "choice_words"),
        ("choice_words", json!([""]), "choice_words/0"),
        ("choice_words", json!(["y".repeat(33)]), "choice_words/0"),
        ("icon_targets", words("unknown/icon", 9), "icon_targets"),
        ("icon_targets", json!([""]), "icon_targets/0"),
        ("icon_targets", json!(["i".repeat(129)]), "icon_targets/0"),
        ("positions", json!([]), "positions"),
        ("positions", positions(9), "positions"),
        ("positions", json!([position("", 0, 0)]), "positions/0/id"),
        (
            "positions",
            json!([position(&"p".repeat(65), 0, 0)]),
            "positions/0/id",
        ),
        ("settle_ms", json!(2_999), "settle_ms"),
        ("settle_ms", json!(60_001), "settle_ms"),
        ("after_press_ms", json!(499), "after_press_ms"),
        ("after_press_ms", json!(10_001), "after_press_ms"),
        ("max_presses", json!(0), "max_presses"),
        ("max_presses", json!(17), "max_presses"),
        ("max_ms", json!(9_999), "max_ms"),
        ("max_ms", json!(300_001), "max_ms"),
    ] {
        assert_eq!(
            refused(with(member, value.clone())),
            at(
                StandardPackProblem::UnknownScreenOutOfLimits,
                &format!("/unknown_screen/{pointer}")
            ),
            "{member} {value}"
        );
    }
}

// Every member is required, at both levels, and no other is read: each is `malformed` on the whole
// document, as the rest of the file's shape is; so is a member of another type and an anchor that is
// none of the nine words. A target id with a control character, and a position's id outside a page
// id's form, are `malformed` at the id.
#[test]
fn us1_every_member_is_required_and_no_other_is_read() {
    let whole = || at(StandardPackProblem::Malformed, "");
    let members = unknown_screen()
        .as_object()
        .expect("an object")
        .keys()
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(members.len(), 10);
    for member in members {
        let mut without = unknown_screen();
        without
            .as_object_mut()
            .expect("an object")
            .remove(&member)
            .expect("the member");
        assert_eq!(refused(without), whole(), "without {member}");
    }
    for member in ["id", "x", "y", "width", "height"] {
        let mut without = unknown_screen();
        without["positions"][0]
            .as_object_mut()
            .expect("a position")
            .remove(member)
            .expect("the position's member");
        assert_eq!(refused(without), whole(), "a position without {member}");
    }
    let mut noted = unknown_screen();
    noted["positions"][0]["note"] = json!("prose");
    for (case, declared) in [
        ("an unknown member", with("blank_hints", json!([]))),
        ("a position's unknown member", noted),
        ("a word that is no text", with("close_words", json!([1]))),
        ("a number written as text", with("max_presses", json!("8"))),
        ("a number below 0", with("settle_ms", json!(-1))),
        ("a list that is none", with("icon_targets", json!(null))),
        ("the member no object", json!("unknown/text")),
        (
            "an anchor that is none",
            with(
                "positions",
                json!([{"id": "blank", "x": 0, "y": 0, "width": 1, "height": 1,
                        "display_anchor": "middle"}]),
            ),
        ),
    ] {
        assert_eq!(refused(declared), whole(), "{case}");
    }
    for (case, declared, pointer) in [
        (
            "a target id with a control character",
            with("text_target", json!("unknown\u{7}text")),
            "/unknown_screen/text_target",
        ),
        (
            "an icon id with a control character",
            with("icon_targets", json!(["unknown/back", "a\nb"])),
            "/unknown_screen/icon_targets/1",
        ),
        (
            "a position's id outside the form",
            with("positions", json!([position("Blank", 0, 0)])),
            "/unknown_screen/positions/0/id",
        ),
    ] {
        assert_eq!(
            refused(declared),
            at(StandardPackProblem::Malformed, pointer),
            "{case}"
        );
    }
}

// A word written twice in its list is `unknown_screen_word_duplicate` at the later; a choice word
// that is a close word too is `unknown_screen_word_conflict` at the choice word.
#[test]
fn us1_a_word_twice_in_one_list_or_in_both_is_refused() {
    for (member, value, problem, pointer) in [
        (
            "close_words",
            json!(["close-a", "close-b", "close-a"]),
            StandardPackProblem::UnknownScreenWordDuplicate,
            "/unknown_screen/close_words/2",
        ),
        (
            "choice_words",
            json!(["choice-a", "choice-a"]),
            StandardPackProblem::UnknownScreenWordDuplicate,
            "/unknown_screen/choice_words/1",
        ),
        (
            "choice_words",
            json!(["choice-a", "close-b"]),
            StandardPackProblem::UnknownScreenWordConflict,
            "/unknown_screen/choice_words/1",
        ),
    ] {
        assert_eq!(
            refused(with(member, value.clone())),
            at(problem, pointer),
            "{member} {value}"
        );
    }
}

// Two positions of one id are `unknown_screen_position_duplicate` at the later's id; a box with no
// size or not within the base of 1280 by 720 is `unknown_screen_position_outside` at its position.
// A box that fills the base, and one that ends at its last pixel, are read, with an anchor or none.
#[test]
fn us1_positions_have_their_own_ids_and_boxes_within_the_base() {
    assert_eq!(
        refused(with(
            "positions",
            json!([
                position("blank", 0, 0),
                position("middle", 9, 9),
                position("blank", 99, 99)
            ])
        )),
        at(
            StandardPackProblem::UnknownScreenPositionDuplicate,
            "/unknown_screen/positions/2/id"
        )
    );
    let boxed = |x: i64, y: i64, width: i64, height: i64| {
        with(
            "positions",
            json!([
                position("blank", 0, 0),
                {"id": "edge", "x": x, "y": y, "width": width, "height": height}
            ]),
        )
    };
    for (x, y, width, height) in [(0, 0, 1280, 720), (1279, 719, 1, 1)] {
        let read = read(boxed(x, y, width, height)).expect("a box within the base");
        let declared = read.unknown_screen.expect("the member");
        assert_eq!(declared.positions[1].display_anchor, None);
    }
    for (x, y, width, height) in [
        (-1, 0, 10, 10),
        (0, -1, 10, 10),
        (1271, 0, 10, 10),
        (0, 711, 10, 10),
        (0, 0, 0, 10),
        (0, 0, 10, 0),
        (0, 0, 10, -10),
        (i64::from(i32::MAX), 0, i64::from(i32::MAX), 10),
    ] {
        assert_eq!(
            refused(boxed(x, y, width, height)),
            at(
                StandardPackProblem::UnknownScreenPositionOutside,
                "/unknown_screen/positions/1"
            ),
            "{x} {y} {width} {height}"
        );
    }
}

/// A feature package of a base of 1280 by 720 with `targets`.
fn package(targets: &[(&str, UnknownScreenTarget)]) -> UnknownScreenPackage {
    UnknownScreenPackage {
        base: (1280, 720),
        targets: targets
            .iter()
            .map(|(id, target)| ((*id).to_owned(), *target))
            .collect(),
    }
}

// Every feature package has the targets the member names: the text target an OCR target that reads
// the whole frame block by block, each icon target a template. A package of another server that lacks
// one is found too; a problem two packages show is told once; a position is held to each package's
// own base.
#[test]
fn us1_every_feature_package_has_the_targets_the_member_names() {
    use StandardPackProblem as Problem;
    use UnknownScreenTarget as Target;
    const READS: Target = Target::Text {
        full_frame: true,
        detects: true,
        gap_factor: Some(1),
        timeout_ms: 1_000,
    };
    const TEXT: &str = "/unknown_screen/text_target";
    const ICON: &str = "/unknown_screen/icon_targets/0";
    let declared = read(unknown_screen())
        .expect("a member that keeps every rule")
        .unknown_screen
        .expect("the member");
    let whole = package(&[("unknown/text", READS), ("unknown/back", Target::Template)]);
    let text_of =
        |target: Target| package(&[("unknown/text", target), ("unknown/back", Target::Template)]);
    let icon_of = |target: Target| package(&[("unknown/text", READS), ("unknown/back", target)]);
    let mut small = whole.clone();
    small.base = (640, 360);
    for (case, features, expected) in [
        ("one package", vec![whole.clone()], vec![]),
        ("two packages", vec![whole.clone(), whole.clone()], vec![]),
        (
            "a second server's package without either",
            vec![whole.clone(), package(&[])],
            vec![
                at(Problem::UnknownScreenTargetUnknown, TEXT),
                at(Problem::UnknownScreenTargetUnknown, ICON),
            ],
        ),
        (
            "two packages without either",
            vec![package(&[]), package(&[])],
            vec![
                at(Problem::UnknownScreenTargetUnknown, TEXT),
                at(Problem::UnknownScreenTargetUnknown, ICON),
            ],
        ),
        (
            "a text target that is a template",
            vec![text_of(Target::Template)],
            vec![at(Problem::UnknownScreenTextNotOcr, TEXT)],
        ),
        (
            "a text target of another kind",
            vec![text_of(Target::Other)],
            vec![at(Problem::UnknownScreenTextNotOcr, TEXT)],
        ),
        (
            "a text target of a part of the frame",
            vec![text_of(Target::Text {
                full_frame: false,
                detects: true,
                gap_factor: Some(1),
                timeout_ms: 1_000,
            })],
            vec![at(Problem::UnknownScreenTextNotFullFrame, TEXT)],
        ),
        (
            "a text target that locates nothing",
            vec![text_of(Target::Text {
                full_frame: true,
                detects: false,
                gap_factor: None,
                timeout_ms: 1_000,
            })],
            vec![at(Problem::UnknownScreenTextNotDetected, TEXT)],
        ),
        (
            "a text target with neither, in one package, and none in the other",
            vec![
                text_of(Target::Text {
                    full_frame: false,
                    detects: false,
                    gap_factor: None,
                    timeout_ms: 1_000,
                }),
                package(&[("unknown/back", Target::Template)]),
            ],
            vec![
                at(Problem::UnknownScreenTextNotFullFrame, TEXT),
                at(Problem::UnknownScreenTextNotDetected, TEXT),
                at(Problem::UnknownScreenTargetUnknown, TEXT),
            ],
        ),
        (
            "an icon target that is an OCR target",
            vec![icon_of(READS)],
            vec![at(Problem::UnknownScreenIconNotTemplate, ICON)],
        ),
        (
            "an icon target of another kind",
            vec![icon_of(Target::Other)],
            vec![at(Problem::UnknownScreenIconNotTemplate, ICON)],
        ),
        (
            "a package of a smaller base",
            vec![small],
            vec![
                at(
                    Problem::UnknownScreenPositionOutside,
                    "/unknown_screen/positions/0",
                ),
                at(
                    Problem::UnknownScreenPositionOutside,
                    "/unknown_screen/positions/1",
                ),
            ],
        ),
    ] {
        assert_eq!(
            check_standard_pack_unknown_screen_references(&declared, &features),
            expected,
            "{case}"
        );
    }
}

// The coordinator's rulings of 12-26 on the unknown screen, item 22. The text target merges no boxes
// of a line, or those within a `gap_factor` of 2 at most; above it (3, and 16, the most a pack may
// write) it is `unknown_screen_text_merge_wide` at the target, beside its other problems, and told
// once for two packages.
#[test]
fn us2_a_text_target_that_merges_boxes_farther_apart_is_refused() {
    use StandardPackProblem as Problem;
    const TEXT: &str = "/unknown_screen/text_target";
    let reads = |full_frame: bool, gap_factor: Option<u32>| {
        package(&[
            (
                "unknown/text",
                UnknownScreenTarget::Text {
                    full_frame,
                    detects: true,
                    gap_factor,
                    timeout_ms: 1_000,
                },
            ),
            ("unknown/back", UnknownScreenTarget::Template),
        ])
    };
    let declared = read(unknown_screen())
        .expect("a member that keeps every rule")
        .unknown_screen
        .expect("the member");
    let wide = at(Problem::UnknownScreenTextMergeWide, TEXT);
    for (features, expected) in [
        (vec![reads(true, None)], vec![]),
        (vec![reads(true, Some(0))], vec![]),
        (vec![reads(true, Some(2))], vec![]),
        (vec![reads(true, Some(3))], vec![wide.clone()]),
        (
            vec![
                reads(true, Some(2)),
                reads(true, Some(3)),
                reads(true, Some(16)),
            ],
            vec![wide.clone()],
        ),
        (
            vec![reads(false, Some(3))],
            vec![at(Problem::UnknownScreenTextNotFullFrame, TEXT), wide],
        ),
    ] {
        assert_eq!(
            check_standard_pack_unknown_screen_references(&declared, &features),
            expected,
            "{features:?}"
        );
    }
}

// The coordinator's rulings of 12-26 on the review of the unknown screen's loop. A read of the whole
// screen may take 10000 ms and no more (`unknown_screen_text_timeout_long`, at the target). The
// member's `max_ms` holds at least one press: `settle_ms`, the target's `timeout_ms`,
// `after_press_ms` and the 23000 ms a press keeps for its looks and its two reads of what is in
// front; one less is `unknown_screen_max_ms_short`, by the slowest package, told once. A member whose
// target is no OCR target says that alone.
#[test]
fn us2_a_read_too_long_and_a_time_too_short_for_one_press_are_refused() {
    use StandardPackProblem as Problem;
    use UnknownScreenTarget as Target;
    const TEXT: &str = "/unknown_screen/text_target";
    const TIME: &str = "/unknown_screen/max_ms";
    let with_target =
        |target: Target| package(&[("unknown/text", target), ("unknown/back", Target::Template)]);
    let read_within = |timeout_ms: u64| {
        with_target(Target::Text {
            full_frame: true,
            detects: true,
            gap_factor: Some(1),
            timeout_ms,
        })
    };
    // 8000 for the settling and 2000 after the press, as the member that keeps every rule.
    for (max_ms, features, expected) in [
        (120_000, vec![read_within(10_000)], vec![]),
        (
            120_000,
            vec![read_within(10_001)],
            vec![at(Problem::UnknownScreenTextTimeoutLong, TEXT)],
        ),
        (34_000, vec![read_within(1_000)], vec![]),
        (
            33_999,
            vec![read_within(1_000), read_within(1_000)],
            vec![at(Problem::UnknownScreenMaxMsShort, TIME)],
        ),
        (
            34_000,
            vec![read_within(1_000), read_within(1_001)],
            vec![at(Problem::UnknownScreenMaxMsShort, TIME)],
        ),
        (
            10_000,
            vec![with_target(Target::Other)],
            vec![at(Problem::UnknownScreenTextNotOcr, TEXT)],
        ),
    ] {
        let declared = read(with("max_ms", json!(max_ms)))
            .expect("a member within its bounds")
            .unknown_screen
            .expect("the member");
        assert_eq!(
            check_standard_pack_unknown_screen_references(&declared, &features),
            expected,
            "{max_ms} {features:?}"
        );
    }
}
