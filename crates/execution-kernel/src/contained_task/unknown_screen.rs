// SPDX-License-Identifier: AGPL-3.0-only

//! The owner's direction of 12-25 and the coordinator's rulings of 12-25 on the unknown screen,
//! items 3, 12, 14, 15 and 20, of 12-26 on the review of its loop, and of 12-26 on the unknown
//! screen, items 22, 23, 32, 34, 37, 39, 42, 47 to 49 and 52
//! (`contracts/contained-page-observation.md`, "A screen no page is recognised on"): what one frame
//! shows, as a game root's `unknown_screen` reads it. The judgement ([`unknown_screen_verdict`],
//! and [`unknown_screen_moving_verdict`] of the two frames of a screen that moves) is a pure function
//! of what was read of the frame and of the declaration: it touches no device, reads no clock and
//! records nothing, so the Runtime's handling and an offline trial of a stored frame judge alike. So is an icon's evaluation
//! ([`PreparedContainedTask::read_unknown_screen_icons`]), of the frame and of the feature package's
//! own template target.
//!
//! A block of text is a button when its whole text equals a declared word, both under the identity
//! normalization of names ([`normalize_name`]: full width folded, lower case, white space
//! removed). Never by containment: a sentence that quotes a button's word is no button. A block
//! whose whole text is two or more declared words in a row is as many buttons read as one box (the
//! coordinator's rulings of 12-26 on the unknown screen, item 23), so its screen asks something.
//! Every other text is no word of the declaration, whatever it says.

use super::observation_window::StillScreen;
use super::unknown_screen_targets::target_kind;
use super::{ColorDigest, ContainedTaskError, PreparedContainedTask, Scene, recognition_target_id};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    MAX_UNKNOWN_SCREEN_TEXT_GAP_FACTOR, StandardPackUnknownScreen, UnknownScreenTarget,
};
use actingcommand_recognition_pack::{
    OcrTextEvidence, PackRect, RecognitionPackCode, RecognitionPackError, RecognitionPackErrorCode,
    RecognitionPackResult, RecognitionTarget, TargetEvaluation, normalize_name,
};
use std::collections::{BTreeMap, BTreeSet};

/// The largest frame change between the frame whose text was read and the one a press is decided
/// on ([`judged_screen_moved`]), in milli: a third of the measure's default bound, by which a
/// button that appears, or a dialog whose text is another's, still counts as no change.
const JUDGED_SCREEN_MAX_MILLI: u32 = 500;

/// The most a colour channel of a blank frame spreads, from its least value to its greatest
/// ([`blank_screen`]). Every capture but the video stream hands on the pixels it was given, and that
/// one's decoder leaves a level or two on a plain picture: a few levels of the 256, none of which an
/// eye tells apart. Chosen so, not measured on stored frames.
const BLANK_SCREEN_MAX_SPREAD: u8 = 4;

/// Whether `scene` is of one colour alone (the coordinator's rulings of 12-26 on the unknown screen,
/// item 47), as a game shows while it starts or between two of its screens: no colour channel spreads
/// by more than [`BLANK_SCREEN_MAX_SPREAD`] over all its pixels. A small patch, a line of text or an
/// icon of another colour makes it none. Such a frame shows no screen: nothing is read of it or
/// pressed on it.
pub fn blank_screen(scene: &Scene) -> bool {
    let (mut least, mut greatest) = ([u8::MAX; 3], [u8::MIN; 3]);
    let (pixels, _) = scene.rgb8_pixels().as_chunks::<3>();
    pixels.iter().all(|pixel| {
        for ((least, greatest), value) in least.iter_mut().zip(&mut greatest).zip(pixel) {
            *least = (*least).min(*value);
            *greatest = (*greatest).max(*value);
        }
        least
            .iter()
            .zip(&greatest)
            .all(|(least, greatest)| greatest - least <= BLANK_SCREEN_MAX_SPREAD)
    })
}

/// Why a frame's text says nothing of its buttons (ruling 15): nothing may be pressed on it, and a
/// missing second button may not be concluded from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnknownScreenUnread {
    /// The read failed: its time ran out, its model is not available, its provider failed.
    Failed,
    /// The read may have left boxes out: the detector found more than its model reads.
    Incomplete,
    /// A block below the target's `minimum_confidence` equals a declared word, or is two or more of
    /// them in a row: it may be a button.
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
    /// It asks something (rulings 2, 3 and 23): a choice word, or more than one close word, the same
    /// one in two places included, or one block that is two or more declared words in a row.
    /// Nothing of it may be pressed. How many blocks equal a close word and how many a choice word,
    /// a block of several counted once for each of them; a word both lists hold once normalized is
    /// a choice word. One choice word and nothing beside it ends no run (the coordinator's rulings of
    /// 12-26 on the unknown screen, item 49).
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
    judged(declared, sight).0
}

/// What two frames of a screen that does not stand still show together (the coordinator's rulings
/// of 12-26 on the unknown screen, items 37, 48 and 52).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnknownScreenMovingVerdict {
    /// Both were read whole and show exactly one close word and no choice word, the same word at the
    /// same place ([`unknown_screen_same_button`]): the button as the later frame shows it.
    Press(UnknownScreenButton),
    /// Both show the same two or more declared words of either list, each at the same place, those read
    /// as one box counted each: a dialog of several buttons, which asks something.
    Choice { close_words: u32, choice_words: u32 },
    /// Anything else says nothing: nothing is pressed and nothing ends. So does one choice word alone
    /// on both, as a download that moves shows beside the word that breaks it off: it may be waited
    /// for. Whether either of them shows a declared word, one read below the target's
    /// `minimum_confidence` included (item 52): a read that failed or left boxes out shows none.
    Nothing { words: bool },
}

/// What `earlier` and `later`, two frames of a screen that moves, no page on either, show together
/// under `declared`: each is judged as a still screen's one frame is ([`unknown_screen_verdict`]),
/// and only what both say counts.
pub fn unknown_screen_moving_verdict(
    declared: &StandardPackUnknownScreen,
    earlier: &UnknownScreenSight,
    later: &UnknownScreenSight,
) -> UnknownScreenMovingVerdict {
    let (earlier, words_before) = judged(declared, earlier);
    let (later, words) = judged(declared, later);
    let same_words = all_met(&words_before, words);
    let words = [&earlier, &later].into_iter().any(|verdict| {
        matches!(
            verdict,
            UnknownScreenVerdict::Press(_)
                | UnknownScreenVerdict::Choice { .. }
                | UnknownScreenVerdict::Unread(UnknownScreenUnread::Uncertain)
        )
    });
    match (earlier, later) {
        (UnknownScreenVerdict::Press(one), UnknownScreenVerdict::Press(other))
            if unknown_screen_same_button(&one, &other) =>
        {
            UnknownScreenMovingVerdict::Press(other)
        }
        (
            UnknownScreenVerdict::Choice { .. },
            UnknownScreenVerdict::Choice {
                close_words,
                choice_words,
            },
        ) if close_words.saturating_add(choice_words) > 1 && same_words => {
            UnknownScreenMovingVerdict::Choice {
                close_words,
                choice_words,
            }
        }
        _ => UnknownScreenMovingVerdict::Nothing { words },
    }
}

/// [`unknown_screen_verdict`], with the blocks it is made of, normalized, each a declared word or two
/// or more in a row, with its box.
fn judged(
    declared: &StandardPackUnknownScreen,
    sight: &UnknownScreenSight,
) -> (UnknownScreenVerdict, Vec<PlacedText>) {
    let mut shown = Vec::new();
    let (blocks, minimum_confidence) = match sight {
        UnknownScreenSight::Page(_) => return (UnknownScreenVerdict::Recognised, shown),
        UnknownScreenSight::Unread(why) => return (UnknownScreenVerdict::Unread(*why), shown),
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
    // The tools refuse a word of both lists; a root placed without them asks something with it.
    let words = choice
        .keys()
        .map(|word| (word.as_str(), true))
        .chain(close.keys().map(|word| (word.as_str(), false)))
        .collect::<Vec<_>>();
    let mut buttons = Vec::new();
    // The close words read in a row with others, and the choice words, alone or in such a row.
    let (mut close_in_rows, mut choice_words) = (0_u32, 0_u32);
    for block in blocks {
        let Some(text) = normalize_name(&block.text, &confusions) else {
            continue;
        };
        // Before the word the text may equal as well: two buttons read as one box are not told from
        // one button of that word.
        let row = words_in_a_row(&text, &words);
        let asks = choice.contains_key(&text);
        let closes = close.get(&text).filter(|_| !asks);
        if row.is_none() && closes.is_none() && !asks {
            continue;
        }
        if unsure(block, minimum_confidence) {
            let unread = UnknownScreenVerdict::Unread(UnknownScreenUnread::Uncertain);
            return (unread, Vec::new());
        }
        match (row, closes) {
            (Some(row), _) => {
                close_in_rows += row.close_words;
                choice_words += row.choice_words;
            }
            (None, Some(word)) => buttons.push(UnknownScreenButton {
                word: word.clone(),
                rect: block.rect,
            }),
            (None, None) => choice_words += 1,
        }
        shown.push((text, block.rect));
    }
    let verdict = match (close_in_rows + choice_words, buttons.as_slice()) {
        (0, []) => UnknownScreenVerdict::NoWord,
        (0, [button]) => UnknownScreenVerdict::Press(button.clone()),
        (_, buttons) => UnknownScreenVerdict::Choice {
            close_words: u32::try_from(buttons.len())
                .unwrap_or(u32::MAX)
                .saturating_add(close_in_rows),
            choice_words,
        },
    };
    (verdict, shown)
}

/// Two or more declared words one text is made of, how many of each list.
#[derive(Clone, Copy, Default)]
struct WordRow {
    close_words: u32,
    choice_words: u32,
}

/// The words `text` is made of when it is two or more of `words` in a row and nothing else, a word
/// as often as it comes; none where it is not, one word alone included. `words` and `text` are
/// normalized, each word with whether it is a choice word. Every way to cut the text is looked at,
/// since one word may begin as another does; the counts are of the first way found, and any way is
/// a row.
fn words_in_a_row(text: &str, words: &[(&str, bool)]) -> Option<WordRow> {
    // What each part of the text from its start is made of, by the part's length in bytes.
    let mut parts = vec![Some(WordRow::default())];
    for end in 1..=text.len() {
        let part = words.iter().find_map(|(word, asks)| {
            let start = end.checked_sub(word.len())?;
            let before = (*parts.get(start)?)?;
            let alone = start == 0 && end == text.len();
            (!alone && text.as_bytes()[start..end] == *word.as_bytes()).then(|| {
                if *asks {
                    WordRow {
                        choice_words: before.choice_words + 1,
                        ..before
                    }
                } else {
                    WordRow {
                        close_words: before.close_words + 1,
                        ..before
                    }
                }
            })
        });
        parts.push(part);
    }
    parts.pop().flatten()
}

/// Whether `word`, one of the words of `declared`, is once normalized two or more of its words of
/// either list in a row and nothing else (the coordinator's rulings of 12-26 on the unknown screen,
/// item 39), by the rule [`unknown_screen_verdict`] judges a block by: a text that equals it always
/// asks something, and a button of it is never pressed. The tools refuse such a word; a run judges
/// a root placed without them as before.
pub fn unknown_screen_word_is_joined(declared: &StandardPackUnknownScreen, word: &str) -> bool {
    let confusions = BTreeMap::new();
    let words = declared
        .close_words
        .iter()
        .chain(&declared.choice_words)
        .filter_map(|word| normalize_name(word, &confusions))
        .collect::<BTreeSet<_>>();
    let words = words
        .iter()
        .map(|word| (word.as_str(), false))
        .collect::<Vec<_>>();
    normalize_name(word, &confusions).is_some_and(|text| words_in_a_row(&text, &words).is_some())
}

/// Whether `block` was read below the target's `minimum_confidence`, or with no confidence.
fn unsure(block: &OcrTextEvidence, minimum_confidence: f32) -> bool {
    block
        .confidence
        .is_none_or(|confidence| confidence < minimum_confidence)
}

/// Whether two reads of a screen read the same (the coordinator's rulings of 12-26 on the review of
/// the unknown screen's loop, item 2 of those that block and its supplements, and of 12-26 on the
/// unknown screen, item 32): a press between them then changed nothing. Another dialog in the same
/// frame, which the frame-change measure does not tell, reads otherwise.
///
/// - The blocks that equal a word of `declared` are exactly the same words, and so of the same list,
///   each as often: one more, one less or another is another screen.
/// - The other texts are the same, each once in both, without their numbers and the separators of a
///   time or a date ([`without_numbers`]), so that a countdown is no new screen; a text of nothing
///   else is left out, and so is one read below `minimum_confidence`, the target's own: a speck read
///   as a text in one frame and not in the next is no new screen.
/// - Each of both kinds stands where it stood: its box's middle at most [`TEXT_JITTER_PX`] away. One
///   farther away is another screen's.
pub fn unknown_screen_reads_same(
    declared: &StandardPackUnknownScreen,
    minimum_confidence: f32,
    earlier: &[OcrTextEvidence],
    later: &[OcrTextEvidence],
) -> bool {
    let confusions = BTreeMap::new();
    let words = declared
        .close_words
        .iter()
        .chain(&declared.choice_words)
        .filter_map(|word| normalize_name(word, &confusions))
        .collect::<BTreeSet<_>>();
    let read = |blocks: &[OcrTextEvidence]| {
        let (mut buttons, mut texts) = (Vec::<PlacedText>::new(), Vec::<PlacedText>::new());
        for block in blocks {
            let name = normalize_name(&block.text, &confusions);
            if let Some(word) = name.as_ref().and_then(|name| words.get(name)) {
                buttons.push((word.clone(), block.rect));
                continue;
            }
            if unsure(block, minimum_confidence) {
                continue;
            }
            // A text too long for a name is compared as it was read.
            let text = without_numbers(name.as_deref().unwrap_or(&block.text));
            if !text.is_empty() {
                texts.push((text, block.rect));
            }
        }
        (buttons, texts)
    };
    let (buttons, texts) = read(earlier);
    let (later_buttons, later_texts) = read(later);
    all_met(&buttons, later_buttons) && all_met(&texts, later_texts)
}

/// Whether the one button of a read and the one of another are the same: the same declared word, its
/// box's middle at most [`TEXT_JITTER_PX`] away (the coordinator's rulings of 12-26 on the unknown
/// screen, item 42).
pub fn unknown_screen_same_button(one: &UnknownScreenButton, other: &UnknownScreenButton) -> bool {
    one.word == other.word && near(one.rect, other.rect)
}

/// A text of a screen and its box.
type PlacedText = (String, PackRect);

/// How far the middle of a text's box may lie, on each axis, from where it was in the read before,
/// in pixels of the frame the text is read on (1280 by 720 for a game's packages): a detector draws
/// the box of one text a few pixels apart from one frame to the next, and a number whose digits
/// change their width moves its middle by half of that. It stays below half the height of a small
/// line of text there (about 20), so the same text on the next line is at another place. Chosen so,
/// not measured on stored frames.
const TEXT_JITTER_PX: u32 = 8;

/// `text` without its numbers and what separates the parts of a time or a date, in half or full
/// width, and without white space.
fn without_numbers(text: &str) -> String {
    text.chars()
        .filter(|letter| {
            !letter.is_numeric()
                && !letter.is_whitespace()
                && !matches!(letter, ':' | '/' | '.' | '-' | '：' | '／' | '．' | '－')
        })
        .collect()
}

/// Whether each of `earlier` meets one of `later` of its own, the same text [`near`] its place, and
/// none of `later` is left.
fn all_met(earlier: &[PlacedText], mut later: Vec<PlacedText>) -> bool {
    earlier.len() == later.len()
        && earlier.iter().all(|(text, rect)| {
            let met = later
                .iter()
                .position(|(other, place)| other == text && near(*rect, *place));
            met.map(|index| later.swap_remove(index)).is_some()
        })
}

/// Whether the middles of both boxes lie within [`TEXT_JITTER_PX`] of each other.
fn near(one: PackRect, other: PackRect) -> bool {
    let middle = |rect: PackRect| (rect.x + rect.width / 2, rect.y + rect.height / 2);
    let ((x, y), (other_x, other_y)) = (middle(one), middle(other));
    x.abs_diff(other_x) <= TEXT_JITTER_PX && y.abs_diff(other_y) <= TEXT_JITTER_PX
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

/// One read of a frame for an icon of the declaration (the coordinator's rulings of 12-26 on the
/// unknown screen, item 34): the template target it names and its evaluation, for the run's
/// diagnostics.
#[derive(Debug)]
pub struct UnknownScreenIconReading {
    pub target: String,
    pub evaluation: RecognitionPackResult<TargetEvaluation>,
}

impl UnknownScreenIconReading {
    /// The box the icon was found in, on the frame as it was read; none where its target did not
    /// pass or could not be evaluated.
    pub fn found(&self) -> Option<PackRect> {
        let evaluation = self.evaluation.as_ref().ok()?;
        let found = evaluation.template.filter(|_| evaluation.passed)?;
        Some(PackRect {
            x: found.x,
            y: found.y,
            width: found.width,
            height: found.height,
        })
    }
}

impl PreparedContainedTask {
    /// Each of `icon_targets` looked for on `scene` by this package's template target of that id, in
    /// their order. A target of another kind, which the tools refuse, is looked for nowhere.
    pub fn read_unknown_screen_icons(
        &self,
        scene: &Scene,
        icon_targets: &[String],
    ) -> Vec<UnknownScreenIconReading> {
        if icon_targets.is_empty() {
            return Vec::new();
        }
        let context = self.evaluator.scene_context(scene);
        let unfit = |id: &String| {
            let targets = &self.evaluator.pack().targets;
            targets
                .iter()
                .find(|target| recognition_target_id(target) == id)
                .is_some_and(|target| target_kind(target) != UnknownScreenTarget::Template)
        };
        icon_targets
            .iter()
            .map(|id| UnknownScreenIconReading {
                target: id.clone(),
                evaluation: if unfit(id) {
                    Err(RecognitionPackError::fatal_with_code(
                        RecognitionPackErrorCode::UnsupportedTarget,
                        format!("target '{id}' is no template target"),
                    ))
                } else {
                    context.evaluate_target(id)
                },
            })
            .collect()
    }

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
    /// A target that does not read the whole frame block by block, or merges the boxes of a line
    /// farther apart than [`MAX_UNKNOWN_SCREEN_TEXT_GAP_FACTOR`], both of which the tools refuse,
    /// reads nothing: a text it leaves out, or one it hides in another, would not be told from one
    /// that is not there.
    pub fn read_unknown_screen(&self, scene: &Scene, text_target: &str) -> UnknownScreenReading {
        let unfit = self
            .evaluator
            .pack()
            .targets
            .iter()
            .find(|target| recognition_target_id(target) == text_target)
            .is_some_and(|target| match target_kind(target) {
                UnknownScreenTarget::Text {
                    full_frame,
                    detects,
                    gap_factor,
                    ..
                } => {
                    let wide = gap_factor
                        .is_some_and(|factor| factor > MAX_UNKNOWN_SCREEN_TEXT_GAP_FACTOR);
                    !full_frame || !detects || wide
                }
                UnknownScreenTarget::Template | UnknownScreenTarget::Other => true,
            });
        UnknownScreenReading {
            evaluation: if unfit {
                Err(RecognitionPackError::fatal_with_code(
                    RecognitionPackErrorCode::UnsupportedTarget,
                    format!(
                        "target '{text_target}' does not read the whole frame block by block, each \
                         block a box of its own"
                    ),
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
/// By the same bound a frame is told from the frames read before it, from the last one a press was
/// decided on, and from the one a page was recognised on (of 12-26 on the unknown screen, items 27,
/// 29 and 31).
pub fn judged_screen_moved(
    previous: &ColorDigest,
    current: &ColorDigest,
) -> Result<bool, ContainedTaskError> {
    StillScreen::whole_frame_within(JUDGED_SCREEN_MAX_MILLI).moved(previous, current)
}
