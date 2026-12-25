// SPDX-License-Identifier: AGPL-3.0-only

//! The coordinator's rulings of 12-25 on the unknown screen, items 3, 14 and 15, of 12-26 on the
//! review of its loop, and of 12-26 on the unknown screen, items 23, 32, 39 and 42
//! (contracts/contained-page-observation.md, "A screen no page is recognised on"): the judgement of
//! one frame by a declaration of neutral words, and whether two reads of a screen read the same. No
//! clock is read here.

use super::unknown_screen::{
    UnknownScreenButton, UnknownScreenSight, UnknownScreenUnread, UnknownScreenVerdict,
    unknown_screen_reads_same, unknown_screen_same_button, unknown_screen_verdict,
    unknown_screen_word_is_joined,
};
use actingcommand_contract::{StandardPackUnknownScreen, UnknownScreenPosition};
use actingcommand_recognition_pack::{OcrTextEvidence, PackRect};

const FLOOR: f32 = 0.8;

fn declared() -> StandardPackUnknownScreen {
    let words = |words: &[&str]| words.iter().map(|word| (*word).to_owned()).collect();
    StandardPackUnknownScreen {
        text_target: "unknown/text".to_owned(),
        close_words: words(&["close-a", "Close B"]),
        choice_words: words(&["choice-a"]),
        icon_targets: Vec::new(),
        positions: vec![UnknownScreenPosition {
            id: "blank".to_owned(),
            x: 0,
            y: 0,
            width: 4,
            height: 4,
            display_anchor: None,
        }],
        back_key: false,
        settle_ms: 3_000,
        after_press_ms: 500,
        max_presses: 6,
        max_ms: 60_000,
    }
}

const fn place(x: i32) -> PackRect {
    PackRect {
        x,
        y: 1,
        width: 4,
        height: 2,
    }
}

/// A screen of `texts`, each a box of its own with its confidence.
fn screen(texts: &[(&str, Option<f32>)]) -> UnknownScreenSight {
    UnknownScreenSight::Text {
        blocks: texts
            .iter()
            .zip(0..)
            .map(|((text, confidence), x)| OcrTextEvidence {
                text: (*text).to_owned(),
                rect: place(x),
                confidence: *confidence,
                strips: Vec::new(),
            })
            .collect(),
        minimum_confidence: FLOOR,
    }
}

fn press(word: &str, x: i32) -> UnknownScreenVerdict {
    UnknownScreenVerdict::Press(UnknownScreenButton {
        word: word.to_owned(),
        rect: place(x),
    })
}

/// A page, or a text that could not be read, is said as it is. One close word is the button, under
/// the declared spelling and at its own box, whatever else is written; a sentence with a declared
/// word in it is no word. A choice word alone, beside a close word, a close word twice and two
/// close words ask something. A block that equals a declared word below the target's floor, or with
/// no confidence, leaves the whole text unread, the certain button beside it included; one that
/// equals none does not.
#[test]
fn us2_the_judgement_presses_one_close_word_and_nothing_else() {
    let sure = Some(0.9);
    let unsure = Some(0.7);
    let choice = |close_words, choice_words| UnknownScreenVerdict::Choice {
        close_words,
        choice_words,
    };
    let uncertain = UnknownScreenVerdict::Unread(UnknownScreenUnread::Uncertain);
    for (sight, verdict) in [
        (
            UnknownScreenSight::Page("home".to_owned()),
            UnknownScreenVerdict::Recognised,
        ),
        (
            UnknownScreenSight::Unread(UnknownScreenUnread::Failed),
            UnknownScreenVerdict::Unread(UnknownScreenUnread::Failed),
        ),
        (
            UnknownScreenSight::Unread(UnknownScreenUnread::Incomplete),
            UnknownScreenVerdict::Unread(UnknownScreenUnread::Incomplete),
        ),
        (screen(&[]), UnknownScreenVerdict::NoWord),
        (
            screen(&[("press close-a to go on", sure), ("a text", unsure)]),
            UnknownScreenVerdict::NoWord,
        ),
        (
            screen(&[("a text", unsure), ("close-a", sure)]),
            press("close-a", 1),
        ),
        (screen(&[("ＣＬＯＳＥ　b", sure)]), press("Close B", 0)),
        (screen(&[("choice-a", sure)]), choice(0, 1)),
        (
            screen(&[("close-a", sure), ("choice-a", sure)]),
            choice(1, 1),
        ),
        (
            screen(&[("close-a", sure), ("close-a", sure)]),
            choice(2, 0),
        ),
        (screen(&[("close-a", sure), ("closeb", sure)]), choice(2, 0)),
        (
            screen(&[("close-a", sure), ("choice-a", unsure)]),
            uncertain.clone(),
        ),
        (screen(&[("close-a", None)]), uncertain),
    ] {
        assert_eq!(
            unknown_screen_verdict(&declared(), &sight),
            verdict,
            "{sight:?}"
        );
    }
}

/// Item 23 of the rulings of 12-26: one box whose whole text is two or more declared words in a row,
/// of either list and one of them twice as well, is as many buttons read as one and asks something,
/// each word counted, with a button beside it too. A text that only holds declared words, before,
/// after or between others, is none; one read below the target's floor leaves the text unread. Where
/// one word begins as another does, the row is found whichever of them it takes, a word alone stays
/// the button it is, and one that is two others in a row is not told from two buttons.
#[test]
fn us2_declared_words_in_a_row_ask_something() {
    let sure = Some(0.9);
    let choice = |close_words, choice_words| UnknownScreenVerdict::Choice {
        close_words,
        choice_words,
    };
    for (sight, verdict) in [
        (screen(&[("close-achoice-a", sure)]), choice(1, 1)),
        (screen(&[("choice-a　ＣＬＯＳＥ　b", sure)]), choice(1, 1)),
        (screen(&[("close-a Close B", sure)]), choice(2, 0)),
        (screen(&[("choice-a choice-a", sure)]), choice(0, 2)),
        (screen(&[("close-a close-a close-a", sure)]), choice(3, 0)),
        (
            screen(&[("close-a", sure), ("close-a choice-a", sure)]),
            choice(2, 1),
        ),
        (
            screen(&[("close-a or choice-a", sure)]),
            UnknownScreenVerdict::NoWord,
        ),
        (
            screen(&[("the close-a choice-a", sure)]),
            UnknownScreenVerdict::NoWord,
        ),
        (
            screen(&[("close-a choice-a.", sure), ("close-a choice", sure)]),
            UnknownScreenVerdict::NoWord,
        ),
        (
            screen(&[("close-a choice-a", Some(0.7))]),
            UnknownScreenVerdict::Unread(UnknownScreenUnread::Uncertain),
        ),
    ] {
        assert_eq!(
            unknown_screen_verdict(&declared(), &sight),
            verdict,
            "{sight:?}"
        );
    }

    let mut declared = declared();
    declared.close_words = ["go", "go on", "go go"].map(str::to_owned).to_vec();
    declared.choice_words = vec!["on it".to_owned()];
    for (text, verdict) in [
        ("go on", press("go on", 0)),
        ("go on it", choice(1, 1)),
        ("go on go", choice(2, 0)),
        ("go go", choice(2, 0)),
        ("go on on", UnknownScreenVerdict::NoWord),
    ] {
        assert_eq!(
            unknown_screen_verdict(&declared, &screen(&[(text, sure)])),
            verdict,
            "{text}"
        );
    }
}

/// A word that stands in both lists once normalized, which the tools refuse, asks something: it is
/// no button, alone or beside one.
#[test]
fn us2_a_word_of_both_lists_asks_something() {
    let mut declared = declared();
    declared.choice_words.push("CLOSE-A".to_owned());
    let sure = Some(0.9);
    for (sight, close_words, choice_words) in [
        (screen(&[("close-a", sure)]), 0, 1),
        (screen(&[("close-a", sure), ("closeb", sure)]), 1, 1),
    ] {
        assert_eq!(
            unknown_screen_verdict(&declared, &sight),
            UnknownScreenVerdict::Choice {
                close_words,
                choice_words,
            },
            "{sight:?}"
        );
    }
}

/// Two reads of one screen read the same though its texts came in another order, with another
/// confidence, up to 8 pixels away, and with other numbers: a countdown, a date in full width or a
/// block of a number alone, which may stand anywhere or be gone. Another text, one more or less, one
/// 9 pixels away or a long one that differs only at its end reads otherwise. A declared word keeps to
/// the same few pixels, and every change of the words themselves reads otherwise: one gone, another,
/// one twice, one beside a choice word.
#[test]
fn us2_two_reads_are_the_same_by_their_texts_and_places() {
    let block = |text: &str, x: i32, confidence: f32| OcrTextEvidence {
        text: text.to_owned(),
        rect: PackRect {
            x,
            y: 10,
            width: 40,
            height: 12,
        },
        confidence: Some(confidence),
        strips: Vec::new(),
    };
    let long = |last: &str| format!("{}{last}", "a long neutral text ".repeat(200));
    let earlier = [
        block("ends in 10:00:00", 0, 0.9),
        block("close-a", 100, 0.9),
        block(&long("one"), 200, 0.9),
        block("12/26 0:09", 300, 0.9),
    ];
    // The first read with its block `index` replaced by `blocks`.
    let with = |index: usize, blocks: Vec<OcrTextEvidence>| {
        let mut later = earlier.to_vec();
        later.splice(index..=index, blocks);
        later
    };
    for (later, same) in [
        (earlier.to_vec(), true),
        (
            vec![
                block("１２／２７　０：０８", 400, 0.6),
                block(&long("one"), 192, 0.6),
                block("ＣＬＯＳＥ-a", 100, 0.7),
                block("ends in 9:59:59", 8, 0.8),
                block("  ", 60, 0.9),
            ],
            true,
        ),
        (with(3, Vec::new()), true),
        (with(0, Vec::new()), false),
        (with(0, vec![block("ends in 10:00:00", 9, 0.9)]), false),
        (with(0, vec![block("starts in 10:00:00", 0, 0.9)]), false),
        (with(2, vec![block(&long("two"), 200, 0.9)]), false),
        (with(3, vec![block("12/26 a gift", 300, 0.9)]), false),
        (with(1, Vec::new()), false),
        (with(1, vec![block("closeb", 100, 0.9)]), false),
        (with(1, vec![block("close-a", 101, 0.9)]), true),
        (with(1, vec![block("close-a", 92, 0.9)]), true),
        (with(1, vec![block("close-a", 109, 0.9)]), false),
        (
            with(1, vec![earlier[1].clone(), block("close-a", 400, 0.9)]),
            false,
        ),
        (
            with(1, vec![earlier[1].clone(), block("choice-a", 400, 0.9)]),
            false,
        ),
    ] {
        for (one, other) in [(&earlier[..], &later[..]), (&later[..], &earlier[..])] {
            assert_eq!(
                unknown_screen_reads_same(&declared(), 0.5, one, other),
                same,
                "{one:?} {other:?}"
            );
        }
    }
    let once = [block("a gift", 0, 0.9), block("a notice", 1, 0.9)];
    let twice = [block("a gift", 0, 0.9), block("a gift", 1, 0.9)];
    assert!(!unknown_screen_reads_same(&declared(), 0.5, &once, &twice));
    assert!(unknown_screen_reads_same(&declared(), 0.5, &[], &[]));
}

/// Item 32 of the rulings of 12-26 on the unknown screen: a text read below the target's floor, or
/// with no confidence, is compared with nothing: one read holds it and the other does not, holds
/// another one, or holds it elsewhere, and both read the same. At the floor it counts. A declared
/// word counts however it was read.
#[test]
fn us3_a_text_below_the_floor_is_not_compared() {
    let block = |text: &str, x: i32, confidence: Option<f32>| OcrTextEvidence {
        text: text.to_owned(),
        rect: place(x),
        confidence,
        strips: Vec::new(),
    };
    let sure = Some(0.9);
    let earlier = [block("a notice", 0, sure), block("a speck", 40, Some(0.7))];
    for (last, same) in [
        (None, true),
        (Some(block("a speck", 80, Some(0.7))), true),
        (Some(block("a dot", 40, Some(0.1))), true),
        (Some(block("a dot", 40, None)), true),
        (Some(block("a dot", 40, Some(FLOOR))), false),
        (Some(block("close-a", 40, Some(0.1))), false),
    ] {
        let later = std::iter::once(block("a notice", 1, sure))
            .chain(last)
            .collect::<Vec<_>>();
        for (one, other) in [(&earlier[..], &later[..]), (&later[..], &earlier[..])] {
            assert_eq!(
                unknown_screen_reads_same(&declared(), FLOOR, one, other),
                same,
                "{one:?} {other:?}"
            );
        }
    }
}

/// Item 42 of the rulings of 12-26 on the unknown screen: two reads' one button is the same by its
/// declared word and by its box's middle at most 8 pixels away on each axis.
#[test]
fn us3_a_button_is_the_same_by_its_word_and_place() {
    let button = |word: &str, x: i32, y: i32| UnknownScreenButton {
        word: word.to_owned(),
        rect: PackRect { y, ..place(x) },
    };
    let one = button("close-a", 20, 20);
    for (other, same) in [
        (button("close-a", 20, 20), true),
        (button("close-a", 28, 12), true),
        (button("close-a", 29, 20), false),
        (button("close-a", 20, 11), false),
        (button("Close B", 20, 20), false),
    ] {
        assert_eq!(unknown_screen_same_button(&one, &other), same, "{other:?}");
        assert_eq!(unknown_screen_same_button(&other, &one), same, "{other:?}");
    }
}

/// Item 39 of the rulings of 12-26 on the unknown screen: a declared word that is two or more others
/// of either list in a row once normalized, wherever it stands in its list, is one a text can never
/// be pressed by, as the judgement says of the same text; a word that only holds another, or that
/// others begin with, is none.
#[test]
fn us3_a_declared_word_of_others_in_a_row_is_told() {
    let mut declared = declared();
    declared.close_words = ["ＧＯ on", "go", "go on it", "going", "on it goes"]
        .map(str::to_owned)
        .to_vec();
    declared.choice_words = ["on", "it", "go　go"].map(str::to_owned).to_vec();
    for (word, joined) in [
        ("ＧＯ on", true),
        ("go", false),
        ("go on it", true),
        ("going", false),
        ("on it goes", false),
        ("on", false),
        ("it", false),
        ("go　go", true),
    ] {
        assert_eq!(
            unknown_screen_word_is_joined(&declared, word),
            joined,
            "{word}"
        );
        let asks = matches!(
            unknown_screen_verdict(&declared, &screen(&[(word, Some(0.9))])),
            UnknownScreenVerdict::Choice { .. }
        );
        let choice = declared.choice_words.iter().any(|choice| choice == word);
        assert_eq!(asks, joined || choice, "{word}");
    }
}
