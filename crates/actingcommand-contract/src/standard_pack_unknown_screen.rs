// SPDX-License-Identifier: AGPL-3.0-only

//! The optional member `unknown_screen` of a game root's `interrupts.json`
//! ([`STANDARD_PACK_INTERRUPTS_FILE`]; the owner's direction of 12-25; the coordinator's rulings of
//! 12-25 on the unknown screen, items 1, 10, 14, 19, 20 and 21, of 12-26 on the review of its loop,
//! and of 12-26 on the unknown screen, items 22, 30, 37, 39 and 52): what a run on its way to the
//! home page may do on a screen no page of the game is recognised on. The words that close such a
//! screen, the words that say it asks something, the places to press when it shows neither, and the
//! run's limits, all the game's own declaration: the Runtime names no word, place or limit and has
//! no default for any of them. A root without the member declares nothing.
//!
//! Two pure steps. [`check_standard_pack_unknown_screen`] holds the member to its own bounds, the
//! words of each list written once and in one list only, and the positions' ids and boxes; the one
//! parser of the file ([`crate::parse_standard_pack_interrupts`]) runs it for every reader, so a
//! member that breaks a rule refuses the game root as any other member of the file does.
//! [`check_standard_pack_unknown_screen_references`] holds an accepted member to what the tools
//! read of every feature package of `pages.json` ([`UnknownScreenPackage`]). The words equal only
//! once normalized, and a word that is others in a row once normalized (item 39 of the last), are the
//! tools' to refuse: the normalization is the recognition pack's.
//!
//! What a run does by it is `contracts/contained-page-observation.md`'s, "A screen no page is
//! recognised on" (since 0.12.186, by `icon_targets` and `back_key` since 0.12.188).

use crate::standard_pack::{
    MAX_STANDARD_PACK_PAGE_ID_BYTES, STANDARD_PACK_INTERRUPTS_FILE, StandardPackProblem,
    StandardPackRootIssue, standard_pack_page_id,
};
use crate::standard_pack_display::{DisplayAnchor, STANDARD_PACK_BASE_SIZE};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;

/// The longest target id the member names, in bytes (the shortest is 1).
pub const MAX_UNKNOWN_SCREEN_TARGET_BYTES: usize = 128;
/// The most `close_words` (the fewest is 1).
pub const MAX_UNKNOWN_SCREEN_CLOSE_WORDS: usize = 32;
/// The most `choice_words` (the fewest is 0).
pub const MAX_UNKNOWN_SCREEN_CHOICE_WORDS: usize = 64;
/// The longest word of either list, in characters (the shortest is 1).
pub const MAX_UNKNOWN_SCREEN_WORD_CHARS: usize = 32;
/// The most `icon_targets` (the fewest is 0).
pub const MAX_UNKNOWN_SCREEN_ICON_TARGETS: usize = 8;
/// The most `positions` (the fewest is 1).
pub const MAX_UNKNOWN_SCREEN_POSITIONS: usize = 8;
/// The bounds of `settle_ms`, in milliseconds.
pub const UNKNOWN_SCREEN_SETTLE_MS: RangeInclusive<u32> = 3_000..=60_000;
/// The bounds of `after_press_ms`, in milliseconds.
pub const UNKNOWN_SCREEN_AFTER_PRESS_MS: RangeInclusive<u32> = 500..=10_000;
/// The bounds of `max_presses`.
pub const UNKNOWN_SCREEN_MAX_PRESSES: RangeInclusive<u32> = 1..=16;
/// The bounds of `max_ms`, in milliseconds.
pub const UNKNOWN_SCREEN_MAX_MS: RangeInclusive<u32> = 10_000..=300_000;
/// The longest `timeout_ms` of the OCR target `text_target` names, in milliseconds: a read of the
/// whole screen holds its recognition model from its first box to its last, and every other
/// instance's read by the same model waits behind it within a time of its own.
pub const MAX_UNKNOWN_SCREEN_TEXT_TIMEOUT_MS: u64 = 10_000;
/// The largest `gap_factor` of the `line_merge` of the OCR target `text_target` names (`"none"`
/// merges nothing). Boxes of one line that lie within that many box heights of each other are read
/// as one box. A larger factor takes in two buttons side by side: their one text is neither's word,
/// and a screen that asks something would read as one without a word.
pub const MAX_UNKNOWN_SCREEN_TEXT_GAP_FACTOR: u32 = 2;
/// The time a run on an iOS handset keeps for one press beside `after_press_ms`, in milliseconds: two
/// reads of the device, the run's own of what is in front and its input's of the interface's
/// orientation (up to 10 s each there), and [`UNKNOWN_SCREEN_LOOKS_RESERVE_MS`]. The tools hold a
/// game root to it, since a root does not know its device.
pub const UNKNOWN_SCREEN_PRESS_RESERVE_MS: u32 = 23_000;
/// The time a run on every other device keeps for one press beside `after_press_ms`, in milliseconds
/// (the coordinator's rulings of 12-26 on the unknown screen, item 30): three looks at the screen,
/// the one before the press and the two that tell whether it is still again.
pub const UNKNOWN_SCREEN_LOOKS_RESERVE_MS: u32 = 3_000;
/// How long after a look at a screen a run takes the next one, in milliseconds: also the second of the
/// two looks it reads of screens that do not stand still.
pub const UNKNOWN_SCREEN_LOOK_INTERVAL_MS: u32 = 1_000;

/// The JSON pointer of the member.
const MEMBER: &str = "/unknown_screen";

/// `interrupts.json`'s member `unknown_screen`. Every member is required (`choice_words` and
/// `icon_targets` may be empty lists), unknown members are refused, and nothing has a default.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StandardPackUnknownScreen {
    /// The OCR target every feature package of `pages.json` has under this id, which reads the
    /// whole frame block by block (`full_frame`, `locate` with `blocks: "detect"` and a `line_merge`
    /// of `"none"` or a `gap_factor` of at most [`MAX_UNKNOWN_SCREEN_TEXT_GAP_FACTOR`]).
    pub text_target: String,
    /// The words of a button that closes the screen or goes back.
    pub close_words: Vec<String>,
    /// The words of a button that answers a question: a screen that shows one is asking something.
    pub choice_words: Vec<String>,
    /// The template targets every feature package has under these ids: icons that close the screen
    /// or go back.
    pub icon_targets: Vec<String>,
    /// The places to press, in this order, on a screen that shows none of the words.
    pub positions: Vec<UnknownScreenPosition>,
    /// Whether the device's back key may be pressed, after everything else.
    pub back_key: bool,
    /// How long the screen stays unchanged before anything is done.
    pub settle_ms: u32,
    /// How long to wait after a press before looking again.
    pub after_press_ms: u32,
    /// The most presses of one run, those that changed nothing counted.
    pub max_presses: u32,
    /// The most time one run spends on such screens, reading them included.
    pub max_ms: u32,
}

/// One place to press: a box in base pixels, pressed at its centre.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UnknownScreenPosition {
    /// Its name in the records, written as a page id is.
    pub id: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    /// The anchor the box moves with on a display of another shape than the base; absent, the box
    /// is placed by the zone it lies in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_anchor: Option<DisplayAnchor>,
}

impl UnknownScreenPosition {
    /// Whether its box has a size and lies within a base of `width` by `height` pixels.
    pub fn lies_within(&self, (width, height): (u32, u32)) -> bool {
        let fits = |start: i32, length: i32, base: u32| {
            start >= 0 && length > 0 && i64::from(start) + i64::from(length) <= i64::from(base)
        };
        fits(self.x, self.width, width) && fits(self.y, self.height, height)
    }
}

/// What the tools read of one recognition target the member may name, in one feature package.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnknownScreenTarget {
    /// An OCR target.
    Text {
        /// Its region is `full_frame`.
        full_frame: bool,
        /// It declares `locate` with `blocks: "detect"`: every block is read with its own box.
        detects: bool,
        /// The `gap_factor` of that `locate`'s `line_merge`; none where it merges no boxes.
        gap_factor: Option<u32>,
        /// The time one read of it may take, its wait for the model included, in milliseconds.
        timeout_ms: u64,
    },
    /// A template target.
    Template,
    /// A target of another kind (a colour, colour digest, NN, click-only, composite or value test
    /// target).
    Other,
}

/// What the tools read of one feature package of the root's `pages.json`, as
/// [`check_standard_pack_unknown_screen_references`] holds the member to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownScreenPackage {
    /// Its base, `(width, height)`: the resolution its control declares.
    pub base: (u32, u32),
    /// Its recognition targets by id.
    pub targets: BTreeMap<String, UnknownScreenTarget>,
}

/// The rules of the member `declared` that need nothing else of the root, in the member's order,
/// the first one broken at its JSON pointer in `interrupts.json`:
///
/// - `unknown_screen_out_of_limits`: a list, a word, a target id, a position's id or a number
///   outside its bound (at what exceeds; an empty text too);
/// - `malformed`: a target id with a control character, a position's id outside
///   `[a-z][a-z0-9_]*`;
/// - `unknown_screen_word_duplicate`: a word written a second time in its list (at the later);
/// - `unknown_screen_word_conflict`: a choice word that is a close word too (at the choice word);
/// - `unknown_screen_position_duplicate`: a position's id written a second time (at the later);
/// - `unknown_screen_position_outside`: a position whose box has no size or does not lie within
///   the base ([`STANDARD_PACK_BASE_SIZE`]), at the position.
pub fn check_standard_pack_unknown_screen(
    declared: &StandardPackUnknownScreen,
) -> Result<(), StandardPackRootIssue> {
    target_id(&declared.text_target, "text_target")?;
    counted(
        declared.close_words.len(),
        1..=MAX_UNKNOWN_SCREEN_CLOSE_WORDS,
        "close_words",
    )?;
    let mut close = BTreeSet::new();
    for (index, word) in declared.close_words.iter().enumerate() {
        let at = format!("close_words/{index}");
        listed_word(word, &at)?;
        if !close.insert(word.as_str()) {
            return Err(issue(StandardPackProblem::UnknownScreenWordDuplicate, &at));
        }
    }
    counted(
        declared.choice_words.len(),
        0..=MAX_UNKNOWN_SCREEN_CHOICE_WORDS,
        "choice_words",
    )?;
    let mut choice = BTreeSet::new();
    for (index, word) in declared.choice_words.iter().enumerate() {
        let at = format!("choice_words/{index}");
        listed_word(word, &at)?;
        if !choice.insert(word.as_str()) {
            return Err(issue(StandardPackProblem::UnknownScreenWordDuplicate, &at));
        }
        if close.contains(word.as_str()) {
            return Err(issue(StandardPackProblem::UnknownScreenWordConflict, &at));
        }
    }
    counted(
        declared.icon_targets.len(),
        0..=MAX_UNKNOWN_SCREEN_ICON_TARGETS,
        "icon_targets",
    )?;
    for (index, target) in declared.icon_targets.iter().enumerate() {
        target_id(target, &format!("icon_targets/{index}"))?;
    }
    counted(
        declared.positions.len(),
        1..=MAX_UNKNOWN_SCREEN_POSITIONS,
        "positions",
    )?;
    let mut ids = BTreeSet::new();
    for (index, position) in declared.positions.iter().enumerate() {
        let at = format!("positions/{index}");
        let at_id = format!("{at}/id");
        if position.id.is_empty() || position.id.len() > MAX_STANDARD_PACK_PAGE_ID_BYTES {
            return Err(issue(StandardPackProblem::UnknownScreenOutOfLimits, &at_id));
        }
        if !standard_pack_page_id(&position.id) {
            return Err(issue(StandardPackProblem::Malformed, &at_id));
        }
        if !ids.insert(position.id.as_str()) {
            return Err(issue(
                StandardPackProblem::UnknownScreenPositionDuplicate,
                &at_id,
            ));
        }
        let base = (
            STANDARD_PACK_BASE_SIZE.width,
            STANDARD_PACK_BASE_SIZE.height,
        );
        if !position.lies_within(base) {
            return Err(issue(
                StandardPackProblem::UnknownScreenPositionOutside,
                &at,
            ));
        }
    }
    for (value, bounds, member) in [
        (declared.settle_ms, UNKNOWN_SCREEN_SETTLE_MS, "settle_ms"),
        (
            declared.after_press_ms,
            UNKNOWN_SCREEN_AFTER_PRESS_MS,
            "after_press_ms",
        ),
        (
            declared.max_presses,
            UNKNOWN_SCREEN_MAX_PRESSES,
            "max_presses",
        ),
        (declared.max_ms, UNKNOWN_SCREEN_MAX_MS, "max_ms"),
    ] {
        if !bounds.contains(&value) {
            return Err(issue(StandardPackProblem::UnknownScreenOutOfLimits, member));
        }
    }
    Ok(())
}

/// The references of an accepted member `declared`, held to what the tools read of each feature
/// package of the root's `pages.json` (`features`, in the order the file names them), member by
/// member in its order, each problem once at its JSON pointer, in the order the packages first show
/// it:
///
/// - `unknown_screen_target_unknown`: a feature package has no recognition target of the id
///   `text_target` or an `icon_targets` entry names;
/// - `unknown_screen_text_not_ocr`: its target of the id `text_target` names is no OCR target;
/// - `unknown_screen_text_not_full_frame`: that OCR target does not read the whole frame;
/// - `unknown_screen_text_not_detected`: that OCR target does not read block by block (`locate`
///   with `blocks: "detect"`);
/// - `unknown_screen_text_merge_wide`: the `gap_factor` of that OCR target's `line_merge` is above
///   [`MAX_UNKNOWN_SCREEN_TEXT_GAP_FACTOR`];
/// - `unknown_screen_text_timeout_long`: that OCR target's `timeout_ms` is above
///   [`MAX_UNKNOWN_SCREEN_TEXT_TIMEOUT_MS`];
/// - `unknown_screen_icon_not_template`: its target of the id an `icon_targets` entry names is no
///   template target;
/// - `unknown_screen_position_outside`: a position's box does not lie within the package's base;
/// - `unknown_screen_max_ms_short`: `max_ms` is less than `settle_ms`, that OCR target's
///   `timeout_ms`, `after_press_ms` and [`UNKNOWN_SCREEN_PRESS_RESERVE_MS`] together
///   ([`unknown_screen_first_press_ms`]), so a run on an iOS handset could never press once.
pub fn check_standard_pack_unknown_screen_references(
    declared: &StandardPackUnknownScreen,
    features: &[UnknownScreenPackage],
) -> Vec<StandardPackRootIssue> {
    let mut issues = Vec::new();
    held_to_each(&mut issues, features, "text_target", |package| {
        text_problems(package.targets.get(&declared.text_target))
    });
    for (index, target) in declared.icon_targets.iter().enumerate() {
        held_to_each(
            &mut issues,
            features,
            &format!("icon_targets/{index}"),
            |package| match package.targets.get(target) {
                None => vec![StandardPackProblem::UnknownScreenTargetUnknown],
                Some(UnknownScreenTarget::Template) => Vec::new(),
                Some(UnknownScreenTarget::Text { .. } | UnknownScreenTarget::Other) => {
                    vec![StandardPackProblem::UnknownScreenIconNotTemplate]
                }
            },
        );
    }
    for (index, position) in declared.positions.iter().enumerate() {
        held_to_each(
            &mut issues,
            features,
            &format!("positions/{index}"),
            |package| {
                if position.lies_within(package.base) {
                    Vec::new()
                } else {
                    vec![StandardPackProblem::UnknownScreenPositionOutside]
                }
            },
        );
    }
    held_to_each(&mut issues, features, "max_ms", |package| {
        let short = unknown_screen_first_press_ms(declared, package)
            .is_some_and(|needed| u64::from(declared.max_ms) < needed);
        if short {
            vec![StandardPackProblem::UnknownScreenMaxMsShort]
        } else {
            Vec::new()
        }
    });
    issues
}

/// The time a run on any device needs, by `declared` and the feature package `package` of its
/// server, from the frame that starts it on a screen to the end of its first press there, in
/// milliseconds: the screen stays unchanged, is read once by the target `text_target` names, is
/// pressed and is looked at again ([`UNKNOWN_SCREEN_PRESS_RESERVE_MS`]). None where the package has no
/// OCR target of that id.
pub fn unknown_screen_first_press_ms(
    declared: &StandardPackUnknownScreen,
    package: &UnknownScreenPackage,
) -> Option<u64> {
    let needed = [
        declared.settle_ms,
        declared.after_press_ms,
        UNKNOWN_SCREEN_PRESS_RESERVE_MS,
    ]
    .into_iter()
    .map(u64::from)
    .fold(text_timeout_ms(declared, package)?, u64::saturating_add);
    Some(needed)
}

/// The time of `max_ms` a run must have left to read screens that do not stand still (the coordinator's
/// rulings of 12-26 on the unknown screen, items 37 and 52), in milliseconds, by `declared`, the
/// `timeout_ms` of the target `text_target` names (`text_timeout_ms`) and the time its device keeps for a
/// press beside `after_press_ms` (`press_reserve_ms`): two looks, one after the other, are read, and a
/// still screen after them stands, is read once and pressed once. A run passes the two reads over with
/// less, and `standard-pack check` warns of a `max_ms` below it ([`unknown_screen_moving_reads_ms`]).
pub fn unknown_screen_moving_ms(
    declared: &StandardPackUnknownScreen,
    text_timeout_ms: u64,
    press_reserve_ms: u32,
) -> u64 {
    [
        UNKNOWN_SCREEN_LOOK_INTERVAL_MS,
        declared.settle_ms,
        declared.after_press_ms,
        press_reserve_ms,
    ]
    .into_iter()
    .map(u64::from)
    .fold(text_timeout_ms.saturating_mul(3), u64::saturating_add)
}

/// [`unknown_screen_moving_ms`] by the feature package `package` on an iOS handset
/// ([`UNKNOWN_SCREEN_PRESS_RESERVE_MS`]), whose time is the longer one; none where the package has no OCR
/// target of the id `text_target` names.
pub fn unknown_screen_moving_reads_ms(
    declared: &StandardPackUnknownScreen,
    package: &UnknownScreenPackage,
) -> Option<u64> {
    let text = text_timeout_ms(declared, package)?;
    Some(unknown_screen_moving_ms(
        declared,
        text,
        UNKNOWN_SCREEN_PRESS_RESERVE_MS,
    ))
}

/// The `timeout_ms` of the OCR target of `package` that `text_target` names; none without one.
fn text_timeout_ms(
    declared: &StandardPackUnknownScreen,
    package: &UnknownScreenPackage,
) -> Option<u64> {
    match package.targets.get(&declared.text_target)? {
        UnknownScreenTarget::Text { timeout_ms, .. } => Some(*timeout_ms),
        UnknownScreenTarget::Template | UnknownScreenTarget::Other => None,
    }
}

/// Adds to `issues` what `problems` finds of the member at `at` in each of `features`, each problem
/// once.
fn held_to_each(
    issues: &mut Vec<StandardPackRootIssue>,
    features: &[UnknownScreenPackage],
    at: &str,
    problems: impl Fn(&UnknownScreenPackage) -> Vec<StandardPackProblem>,
) {
    for package in features {
        for problem in problems(package) {
            let found = issue(problem, at);
            if !issues.contains(&found) {
                issues.push(found);
            }
        }
    }
}

/// The problems of the target the member's `text_target` names in one feature package, `None` when
/// the package has none of its id.
fn text_problems(target: Option<&UnknownScreenTarget>) -> Vec<StandardPackProblem> {
    match target {
        None => vec![StandardPackProblem::UnknownScreenTargetUnknown],
        Some(UnknownScreenTarget::Text {
            full_frame,
            detects,
            gap_factor,
            timeout_ms,
        }) => {
            let mut problems = Vec::new();
            if !full_frame {
                problems.push(StandardPackProblem::UnknownScreenTextNotFullFrame);
            }
            if !detects {
                problems.push(StandardPackProblem::UnknownScreenTextNotDetected);
            }
            if gap_factor.is_some_and(|factor| factor > MAX_UNKNOWN_SCREEN_TEXT_GAP_FACTOR) {
                problems.push(StandardPackProblem::UnknownScreenTextMergeWide);
            }
            if *timeout_ms > MAX_UNKNOWN_SCREEN_TEXT_TIMEOUT_MS {
                problems.push(StandardPackProblem::UnknownScreenTextTimeoutLong);
            }
            problems
        }
        Some(UnknownScreenTarget::Template | UnknownScreenTarget::Other) => {
            vec![StandardPackProblem::UnknownScreenTextNotOcr]
        }
    }
}

/// The issue `problem` at the member `at` of `unknown_screen`.
fn issue(problem: StandardPackProblem, at: &str) -> StandardPackRootIssue {
    StandardPackRootIssue::new(
        STANDARD_PACK_INTERRUPTS_FILE,
        problem,
        format!("{MEMBER}/{at}"),
    )
}

/// Refuses the list at `at` when its length `count` is outside `bounds`.
fn counted(
    count: usize,
    bounds: RangeInclusive<usize>,
    at: &str,
) -> Result<(), StandardPackRootIssue> {
    if bounds.contains(&count) {
        Ok(())
    } else {
        Err(issue(StandardPackProblem::UnknownScreenOutOfLimits, at))
    }
}

/// Refuses the word at `at` when it is empty or longer than [`MAX_UNKNOWN_SCREEN_WORD_CHARS`].
fn listed_word(word: &str, at: &str) -> Result<(), StandardPackRootIssue> {
    counted(word.chars().count(), 1..=MAX_UNKNOWN_SCREEN_WORD_CHARS, at)
}

/// Refuses the target id at `at` when it is empty or longer than
/// [`MAX_UNKNOWN_SCREEN_TARGET_BYTES`], or holds a control character (`malformed`). Ids are compared
/// as opaque strings.
fn target_id(id: &str, at: &str) -> Result<(), StandardPackRootIssue> {
    counted(id.len(), 1..=MAX_UNKNOWN_SCREEN_TARGET_BYTES, at)?;
    if id.chars().any(char::is_control) {
        return Err(issue(StandardPackProblem::Malformed, at));
    }
    Ok(())
}

#[cfg(test)]
#[path = "standard_pack_unknown_screen_tests.rs"]
mod tests;
