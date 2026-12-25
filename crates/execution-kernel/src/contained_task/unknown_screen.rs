// SPDX-License-Identifier: AGPL-3.0-only

//! The owner's direction of 12-25 and the coordinator's rulings of 12-25 on the unknown screen,
//! items 3, 12, 14, 15 and 20, and of 12-26 on the review of its loop
//! (`contracts/contained-page-observation.md`, "A screen no page is
//! recognised on"): what one frame shows, as a game root's `unknown_screen` reads it. The
//! judgement ([`unknown_screen_verdict`]) is a pure function of what was read of the frame and of
//! the declaration: it touches no device, reads no clock and records nothing, so the Runtime's
//! handling and an offline trial of a stored frame judge alike.
//!
//! A block of text is a button when its whole text equals a declared word, both under the identity
//! normalization of names ([`normalize_name`]: full width folded, lower case, white space
//! removed). Never by containment: a sentence that quotes a button's word is no button. Every other
//! text is no word of the declaration, whatever it says.

use super::observation_window::StillScreen;
use super::unknown_screen_targets::target_kind;
use super::{ColorDigest, ContainedTaskError, PreparedContainedTask, Scene, recognition_target_id};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{StandardPackUnknownScreen, UnknownScreenTarget};
use actingcommand_recognition_pack::{
    OcrTextEvidence, PackRect, RecognitionPackCode, RecognitionPackError, RecognitionPackErrorCode,
    RecognitionPackResult, RecognitionTarget, TargetEvaluation, normalize_name,
};
use std::collections::BTreeMap;

/// The largest frame change between the frame whose text was read and the one a press is decided
/// on ([`judged_screen_moved`]), in milli: a third of the measure's default bound, by which a
/// button that appears, or a dialog whose text is another's, still counts as no change.
const JUDGED_SCREEN_MAX_MILLI: u32 = 500;

/// Why a frame's text says nothing of its buttons (ruling 15): nothing may be pressed on it, and a
/// missing second button may not be concluded from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnknownScreenUnread {
    /// The read failed: its time ran out, its model is not available, its provider failed.
    Failed,
    /// The read may have left boxes out: the detector found more than its model reads.
    Incomplete,
    /// A block below the target's `minimum_confidence` equals a declared word: it may be a button.
    Uncertain,
}

/// What was read of one frame: the judgement's input.
#[derive(Debug, Clone, PartialEq)]
pub enum UnknownScreenSight {
    /// A page was recognised on it.
    Page(String),
    /// None was; every block of text on it.
    Text {
        blocks: Vec<OcrTextEvidence>,
        /// The text target's `minimum_confidence`.
        minimum_confidence: f32,
    },
    /// None was, and its text could not be read.
    Unread(UnknownScreenUnread),
}

/// The one button of a frame: the close word its text equals, as declared, and its box on the
/// frame as it was read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownScreenButton {
    pub word: String,
    pub rect: PackRect,
}

/// What a frame shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnknownScreenVerdict {
    /// A page: it is no unknown screen.
    Recognised,
    /// It asks something (rulings 2 and 3): a choice word, or more than one close word, the same
    /// one in two places included. Nothing of it may be pressed. How many blocks equal a close word
    /// and how many a choice word; a word both lists hold once normalized is a choice word.
    Choice { close_words: u32, choice_words: u32 },
    /// Exactly one close word and no choice word.
    Press(UnknownScreenButton),
    /// None of the declared words.
    NoWord,
    /// Its text says nothing of its buttons.
    Unread(UnknownScreenUnread),
}

/// What the frame `sight` shows under the declaration `declared`.
pub fn unknown_screen_verdict(
    declared: &StandardPackUnknownScreen,
    sight: &UnknownScreenSight,
) -> UnknownScreenVerdict {
    let (blocks, minimum_confidence) = match sight {
        UnknownScreenSight::Page(_) => return UnknownScreenVerdict::Recognised,
        UnknownScreenSight::Unread(why) => return UnknownScreenVerdict::Unread(*why),
        UnknownScreenSight::Text {
            blocks,
            minimum_confidence,
        } => (blocks, *minimum_confidence),
    };
    let confusions = BTreeMap::new();
    let normalized = |words: &[String]| {
        words
            .iter()
            .filter_map(|word| Some((normalize_name(word, &confusions)?, word.clone())))
            .collect::<BTreeMap<_, _>>()
    };
    let (close, choice) = (
        normalized(&declared.close_words),
        normalized(&declared.choice_words),
    );
    let mut buttons = Vec::new();
    let mut choice_words = 0_u32;
    for block in blocks {
        let Some(text) = normalize_name(&block.text, &confusions) else {
            continue;
        };
        // The tools refuse a word of both lists; a root placed without them asks something with it.
        let asks = choice.contains_key(&text);
        let closes = close.get(&text).filter(|_| !asks);
        if closes.is_none() && !asks {
            continue;
        }
        if block
            .confidence
            .is_none_or(|confidence| confidence < minimum_confidence)
        {
            return UnknownScreenVerdict::Unread(UnknownScreenUnread::Uncertain);
        }
        match closes {
            Some(word) => buttons.push(UnknownScreenButton {
                word: word.clone(),
                rect: block.rect,
            }),
            None => choice_words += 1,
        }
    }
    match (choice_words, buttons.as_slice()) {
        (0, []) => UnknownScreenVerdict::NoWord,
        (0, [button]) => UnknownScreenVerdict::Press(button.clone()),
        (_, buttons) => UnknownScreenVerdict::Choice {
            close_words: u32::try_from(buttons.len()).unwrap_or(u32::MAX),
            choice_words,
        },
    }
}

/// Whether two reads of a screen read the same (the coordinator's rulings of 12-26 on the review of
/// the unknown screen's loop, item 2 of those that block): as many blocks with a text, each of the
/// one with its own of the other, whose normalized text is equal (as read, where it is too long for
/// a name) and which stands at the same place. A press between them that changed nothing leaves both
/// the same; another dialog in the same frame, which the frame-change measure does not tell, does
/// not.
pub fn unknown_screen_reads_same(earlier: &[OcrTextEvidence], later: &[OcrTextEvidence]) -> bool {
    let confusions = BTreeMap::new();
    let texts = |blocks: &[OcrTextEvidence]| {
        blocks
            .iter()
            .map(|block| {
                let text = normalize_name(&block.text, &confusions)
                    .unwrap_or_else(|| block.text.trim().to_owned());
                (text, block.rect)
            })
            .filter(|(text, _)| !text.is_empty())
            .collect::<Vec<_>>()
    };
    let earlier = texts(earlier);
    let mut unmet = texts(later);
    earlier.len() == unmet.len()
        && earlier.iter().all(|(text, rect)| {
            let met = unmet
                .iter()
                .position(|(other, place)| other == text && same_place(*rect, *place));
            met.map(|index| unmet.swap_remove(index)).is_some()
        })
}

/// Whether the middle of each box lies in the other: a detector draws the box of one text a few
/// pixels apart from one frame to the next.
fn same_place(one: PackRect, other: PackRect) -> bool {
    let holds = |area: PackRect, of: PackRect| {
        let (x, y) = (of.x + of.width / 2, of.y + of.height / 2);
        (area.x..area.x + area.width).contains(&x) && (area.y..area.y + area.height).contains(&y)
    };
    holds(one, other) && holds(other, one)
}

/// One read of a frame's whole text by a feature package's target that `text_target` names: the
/// evaluation itself, for the run's diagnostics, and the target's `minimum_confidence`.
#[derive(Debug)]
pub struct UnknownScreenReading {
    pub evaluation: RecognitionPackResult<TargetEvaluation>,
    minimum_confidence: f32,
}

impl UnknownScreenReading {
    /// What the read says of the frame.
    pub fn sight(&self) -> UnknownScreenSight {
        let Ok(evaluation) = &self.evaluation else {
            return UnknownScreenSight::Unread(UnknownScreenUnread::Failed);
        };
        let Some(ocr) = &evaluation.ocr else {
            return UnknownScreenSight::Unread(UnknownScreenUnread::Failed);
        };
        if self.may_miss_boxes() {
            return UnknownScreenSight::Unread(UnknownScreenUnread::Incomplete);
        }
        UnknownScreenSight::Text {
            blocks: ocr.blocks.clone(),
            minimum_confidence: self.minimum_confidence,
        }
    }

    /// The outcome of a read that failed, or the code alone of one that may have left boxes out
    /// (its counts are not in the evaluation); none for one that read the frame.
    pub fn cause(&self) -> Option<Outcome> {
        match &self.evaluation {
            Err(error) => Some(
                error
                    .outcome()
                    .cloned()
                    .unwrap_or_else(|| Outcome::new(error.code().code())),
            ),
            Ok(_) if self.may_miss_boxes() => Some(Outcome::relayed(
                RecognitionPackCode::TextReadBlocksTruncated.as_str(),
            )),
            Ok(_) => None,
        }
    }

    /// Whether the read failed for the provider's time alone, its wait for the model included: the
    /// same screen may be read at another moment.
    pub fn timed_out(&self) -> bool {
        self.evaluation
            .as_ref()
            .is_err_and(RecognitionPackError::provider_timed_out)
    }

    /// Whether the read may have left boxes out. Where none of the target's own words was found, a
    /// read that dropped boxes is refused by the evaluation itself; where one was, the located text
    /// says so; and a word found outside the target's cells is no located text, so nothing tells.
    fn may_miss_boxes(&self) -> bool {
        self.evaluation.as_ref().is_ok_and(|evaluation| {
            evaluation
                .ocr
                .as_ref()
                .and_then(|ocr| ocr.located)
                .is_some_and(|located| located.truncated)
                || evaluation
                    .failure
                    .as_ref()
                    .is_some_and(|failure| failure.is(RecognitionPackCode::TextLocateOutsideCells))
        })
    }
}

impl PreparedContainedTask {
    /// The pages of this package, its loading pages included, that match on `scene`, in one scene
    /// evaluation that captures and records nothing ([`Self::matching_pages_on_scene`]).
    pub fn known_pages_on_scene(&self, scene: &Scene) -> Result<Vec<String>, ContainedTaskError> {
        let pages = self
            .detector
            .page_ids()
            .chain(self.detector.loading_page_ids())
            .collect::<Vec<_>>();
        self.matching_pages_on_scene(scene, &pages)
    }

    /// The whole text of `scene` by this package's OCR target `text_target`, one read of the frame.
    /// A target that does not read the whole frame block by block, which the tools refuse, reads
    /// nothing: a text it leaves out would not be told from one that is not there.
    pub fn read_unknown_screen(&self, scene: &Scene, text_target: &str) -> UnknownScreenReading {
        let unfit = self
            .evaluator
            .pack()
            .targets
            .iter()
            .find(|target| recognition_target_id(target) == text_target)
            .is_some_and(|target| {
                !matches!(
                    target_kind(target),
                    UnknownScreenTarget::Text {
                        full_frame: true,
                        detects: true,
                        ..
                    }
                )
            });
        UnknownScreenReading {
            evaluation: if unfit {
                Err(RecognitionPackError::fatal_with_code(
                    RecognitionPackErrorCode::UnsupportedTarget,
                    format!("target '{text_target}' does not read the whole frame block by block"),
                ))
            } else {
                self.evaluator.evaluate_target(scene, text_target)
            },
            minimum_confidence: self
                .text_target(text_target)
                .map_or(1.0, |target| target.minimum_confidence),
        }
    }

    /// The time one read of this package's OCR target `text_target` may take, in milliseconds, as
    /// the target declares it; none without such a target.
    pub fn text_target_timeout_ms(&self, text_target: &str) -> Option<u64> {
        self.text_target(text_target)
            .map(|target| target.timeout_ms)
    }

    fn text_target(&self, id: &str) -> Option<&actingcommand_recognition_pack::OcrTarget> {
        self.evaluator
            .pack()
            .targets
            .iter()
            .find_map(|target| match target {
                RecognitionTarget::Ocr(target) if target.id == id => Some(target),
                _ => None,
            })
    }
}

/// The digest of a whole frame by which the Runtime's one frame-change measure compares it
/// (`contracts/color-digest.md`, "Frame change"), as a wait's still screen is.
pub fn whole_screen_digest(scene: &Scene) -> Result<ColorDigest, ContainedTaskError> {
    StillScreen::WHOLE_FRAME.digest(scene)
}

/// Whether the frame of `current` changed from the frame of `previous`, by that measure at its
/// default bound.
pub fn whole_screen_moved(
    previous: &ColorDigest,
    current: &ColorDigest,
) -> Result<bool, ContainedTaskError> {
    StillScreen::WHOLE_FRAME.moved(previous, current)
}

/// Whether the frame of `current`, on which a press is decided, changed from the frame of
/// `previous`, whose text was read, by the same measure at a tighter bound (the coordinator's
/// rulings of 12-26 on the review of the unknown screen's loop, item 1 of those that block): a
/// change it finds and [`whole_screen_moved`] does not asks for one more read, never for a press.
pub fn judged_screen_moved(
    previous: &ColorDigest,
    current: &ColorDigest,
) -> Result<bool, ContainedTaskError> {
    StillScreen::whole_frame_within(JUDGED_SCREEN_MAX_MILLI).moved(previous, current)
}
