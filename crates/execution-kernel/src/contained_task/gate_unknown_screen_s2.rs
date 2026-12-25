// SPDX-License-Identifier: AGPL-3.0-only

//! The coordinator's rulings of 12-25 on the unknown screen, items 3, 14 and 15
//! (contracts/contained-page-observation.md, "A screen no page is recognised on"): the judgement
//! of one frame by a declaration of neutral words. No clock is read here.

use super::unknown_screen::{
    UnknownScreenButton, UnknownScreenSight, UnknownScreenUnread, UnknownScreenVerdict,
    unknown_screen_verdict,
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
