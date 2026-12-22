// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #522 C2a (the owner's direction of 12-14 and 12-20; the coordinator's rulings of 12-20
//! on the first-run calibration, items 1, 3, 8, 16 and 17): a game root's optional declaration of
//! what the first-run calibration of a wide display measures against,
//! `display-calibration.json` ([`STANDARD_PACK_DISPLAY_CALIBRATION_FILE`],
//! `actingcommand.display-calibration.v1`), beside `bundle.json`.
//!
//! `{schema_version, game, pages}`: `pages` lists 1 to [`MAX_DISPLAY_CALIBRATION_PAGES`] entries
//! `{page, marks}`, tried in file order; `page` is a page of the root's `pages.json`, `marks` names
//! [`MIN_DISPLAY_CALIBRATION_MARKS`] to [`MAX_DISPLAY_CALIBRATION_MARKS`] template targets of the
//! recognition pack of every feature package of `pages.json` (the `recognize_only` package of each
//! server). Every member is required, unknown members are refused, and nothing has a default.
//!
//! Two pure steps. [`parse_standard_pack_display_calibration`] reads the file strictly into a typed
//! [`StandardPackDisplayCalibration`]: its shape, its version, its game, its counts, the form of its
//! ids, and a page or a mark written twice (`display_calibration_duplicate`).
//! [`check_standard_pack_display_calibration_references`] holds an accepted file to the root's page
//! list and to what the tools read of each feature package ([`DisplayCalibrationPackage`]): a
//! mark's template is searched at the factor 1000 alone, within a rectangle of the base, and its
//! place in the base can be told on both axes ([`display_calibration_axis_known`]) unless the mark
//! declares its own `display_anchor`. Every problem is one [`StandardPackRootIssue`] of
//! [`STANDARD_PACK_DISPLAY_CALIBRATION_FILE`] at its JSON pointer, in document order, a member
//! repeated in one object first.
//!
//! No reader of the Runtime opens the file in this slice: no root reader, no start, no run reads
//! it, so a refused file stops nothing. `standard-pack check` reports a refused file without
//! failing the root, `package bundle --display-calibration` refuses one, and a bundle that carries
//! the file declares `package` [`DISPLAY_CALIBRATION_PACKAGE_REVISION`]. Ids are compared as opaque
//! strings; the Runtime names no game, page or target here.

use crate::standard_pack::{
    MAX_STANDARD_PACK_PAGE_ID_BYTES, STANDARD_PACK_DISPLAY_CALIBRATION_FILE, StandardPackPages,
    StandardPackProblem, StandardPackRootIssue, standard_pack_page_id,
};
use crate::standard_pack_catalog::{at, read_document};
use crate::standard_pack_goals::Check;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// The one version of `display-calibration.json` this build reads.
pub const STANDARD_PACK_DISPLAY_CALIBRATION_SCHEMA_VERSION: &str =
    "actingcommand.display-calibration.v1";
/// The `package` interface revision a bundle that carries `display-calibration.json` declares
/// (`contracts/component-interfaces.md`, the `package` row 56).
pub const DISPLAY_CALIBRATION_PACKAGE_REVISION: u64 = 56;
/// The largest `display-calibration.json`, in bytes (64 KiB).
pub const MAX_STANDARD_PACK_DISPLAY_CALIBRATION_BYTES: usize = 65_536;
/// The most entries of `pages` (the fewest is 1).
pub const MAX_DISPLAY_CALIBRATION_PAGES: usize = 4;
/// The fewest marks of one page: one mark measures a template's scale but not the layout.
pub const MIN_DISPLAY_CALIBRATION_MARKS: usize = 2;
/// The most marks of one page.
pub const MAX_DISPLAY_CALIBRATION_MARKS: usize = 8;
/// The longest mark, a target id, in bytes.
pub const MAX_DISPLAY_CALIBRATION_MARK_BYTES: usize = 128;
/// The margin, in base pixels, by which the Lab's recording grows a template's crop on each side
/// into the search box it declares when none is given (the Lab's
/// `LAB_RECORDING_DEFAULT_SEARCH_MARGIN`); a mark's place in the base is that box read backwards
/// ([`display_calibration_axis_known`]), as the Lab's layout probe reads it.
pub const DISPLAY_CALIBRATION_SEARCH_MARGIN_PX: i64 = 48;
/// The factor, in thousandths, a template is searched at when it declares no `scales`.
const SCALE_IDENTITY_MILLI: u32 = 1000;

const DOCUMENT_MEMBERS: &[&str] = &["schema_version", "game", "pages"];
const PAGE_MEMBERS: &[&str] = &["page", "marks"];

/// A `display-calibration.json` that keeps every rule of the reader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StandardPackDisplayCalibration {
    /// The game directory the file belongs to (its `game`).
    pub game: String,
    /// The pages, in the order they are tried.
    pub pages: Vec<DisplayCalibrationPage>,
}

/// One page of the declaration and the marks measured on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayCalibrationPage {
    /// A page id of the root's `pages.json`, without the game prefix.
    pub page: String,
    /// Template target ids of the feature packages' recognition packs, in file order.
    pub marks: Vec<String>,
}

/// What the tools read of one recognition target a mark may name, in one feature package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DisplayCalibrationTarget {
    /// A template target.
    Template(DisplayCalibrationTemplate),
    /// A target of another kind (a colour, colour digest, OCR, NN, click-only, composite or value
    /// test target).
    Other,
}

/// A template target as a calibration mark reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayCalibrationTemplate {
    /// The factors its template is searched at, in thousandths (the recognition pack's
    /// `searched_factors`: its `scales`, or 1000 alone).
    pub factors_milli: Vec<u32>,
    /// Its search region when it is a rectangle of the base; `None` for one over the whole frame
    /// or relative to another target.
    pub region: Option<DisplayCalibrationBox>,
    /// The size of its template image, `(width, height)` in base pixels.
    pub template: (u32, u32),
    /// It declares its own `display_anchor`.
    pub anchored: bool,
}

/// A rectangle of the base, in base pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayCalibrationBox {
    pub x: i64,
    pub y: i64,
    pub width: i64,
    pub height: i64,
}

/// What the tools read of one feature package of the root's `pages.json`, as
/// [`check_standard_pack_display_calibration_references`] holds the marks to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayCalibrationPackage {
    /// Its base, `(width, height)`: the resolution its control declares.
    pub base: (u32, u32),
    /// Its recognition targets by id.
    pub targets: BTreeMap<String, DisplayCalibrationTarget>,
}

/// `display-calibration.json`'s bytes, read for the game directory `game`. Every violation is one
/// issue at its JSON pointer, every member repeated in one object first, then the others in
/// document order:
///
/// - `display_calibration_out_of_limits`: the file is larger than
///   [`MAX_STANDARD_PACK_DISPLAY_CALIBRATION_BYTES`] (the whole document); `pages` or a page's
///   `marks` outside its count, a page or a mark empty or longer than its bound (at what exceeds);
/// - `malformed`: no JSON or no object (the whole document, a byte order mark too); a member
///   unknown, missing or not of its type, a `schema_version` other than
///   [`STANDARD_PACK_DISPLAY_CALIBRATION_SCHEMA_VERSION`], a page outside `[a-z][a-z0-9_]*`, a mark
///   with a control character;
/// - `game_mismatch`: `game` is not the directory's;
/// - `display_calibration_duplicate`: a page, or a mark within one page, written a second time (at
///   the later).
pub fn parse_standard_pack_display_calibration(
    bytes: &[u8],
    game: &str,
) -> Result<StandardPackDisplayCalibration, Vec<StandardPackRootIssue>> {
    let mut check = Check::with_limits(
        STANDARD_PACK_DISPLAY_CALIBRATION_FILE,
        StandardPackProblem::DisplayCalibrationOutOfLimits,
    );
    if bytes.len() > MAX_STANDARD_PACK_DISPLAY_CALIBRATION_BYTES {
        check.out_of_limits("");
        return Err(check.into_issues());
    }
    let mut repeated = Vec::new();
    let Some(document) = read_document(bytes, &mut repeated) else {
        check.malformed("");
        return Err(check.into_issues());
    };
    for pointer in repeated {
        check.malformed(pointer);
    }
    let read = read_calibration(&mut check, &document, game);
    match read {
        Some(read) if check.issues().is_empty() => Ok(read),
        // Every path that gives no declaration records why; an empty list would hide a refusal.
        _ if check.issues().is_empty() => {
            check.malformed("");
            Err(check.into_issues())
        }
        _ => Err(check.into_issues()),
    }
}

/// The references of an accepted declaration, held to the root's page list `pages` (`None` when
/// the root holds no `pages.json`) and to what the tools read of each feature package of it
/// (`features`, in the order `pages.json` names them), entry by entry in file order:
///
/// - `pages_missing`: the root holds no `pages.json` (the whole document; nothing more is judged);
/// - `display_calibration_page_unknown`: a page is no page of `pages.json` (at the page);
///
/// and for each mark, each problem once, in the order the feature packages first show it (at the
/// mark):
///
/// - `display_calibration_mark_unknown`: no recognition target of a feature package has its id;
/// - `display_calibration_mark_not_template`: a feature package's target of its id is no template
///   target;
/// - `display_calibration_mark_scaled`: its template is searched at other factors than 1000 alone
///   (it declares `scales`);
/// - `display_calibration_mark_unboxed`: its template is searched within no rectangle of the base
///   (over the whole frame, or relative to another target);
/// - `display_calibration_mark_unplaced`: within a rectangle whose place in the base cannot be
///   told on both axes ([`display_calibration_axis_known`]), and the mark declares no
///   `display_anchor` of its own.
pub fn check_standard_pack_display_calibration_references(
    calibration: &StandardPackDisplayCalibration,
    pages: Option<&StandardPackPages>,
    features: &[DisplayCalibrationPackage],
) -> Vec<StandardPackRootIssue> {
    let mut check = Check::with_limits(
        STANDARD_PACK_DISPLAY_CALIBRATION_FILE,
        StandardPackProblem::DisplayCalibrationOutOfLimits,
    );
    let Some(pages) = pages else {
        check.issue(StandardPackProblem::PagesMissing, "");
        return check.into_issues();
    };
    let listed = pages
        .pages
        .iter()
        .map(|page| page.id.as_str())
        .collect::<BTreeSet<_>>();
    for (index, entry) in calibration.pages.iter().enumerate() {
        let pointer = format!("/pages/{index}");
        if !listed.contains(entry.page.as_str()) {
            check.issue(
                StandardPackProblem::DisplayCalibrationPageUnknown,
                at(&pointer, "page"),
            );
        }
        for (place, mark) in entry.marks.iter().enumerate() {
            let at_mark = format!("{pointer}/marks/{place}");
            let mut problems = Vec::new();
            for package in features {
                for problem in mark_problems(package, mark) {
                    if !problems.contains(&problem) {
                        problems.push(problem);
                    }
                }
            }
            for problem in problems {
                check.issue(problem, at_mark.as_str());
            }
        }
    }
    check.into_issues()
}

/// Whether the place of a template `template` long, searched within a box of the base from `start`
/// and `length` long on one axis of a base `base` long, can be told on that axis: the box is the
/// one the Lab's recording declares around a crop when none is given (the crop grown by
/// [`DISPLAY_CALIBRATION_SEARCH_MARGIN_PX`] on each side and held to the base), read backwards as
/// the Lab's layout probe reads it. A box off the start edge puts the crop one margin inside its
/// start; a box at the start edge and off the end edge puts it one margin and the template's
/// length before its end; the place is told only when that crop lies within the base and grows
/// back into the box. A box across the whole axis, or one of any other size (a search area someone
/// declared), cannot be told.
pub fn display_calibration_axis_known(start: i64, length: i64, template: i64, base: i64) -> bool {
    display_calibration_axis_place(start, length, template, base).is_some()
}

/// Workflow #522 C3 (the coordinator's rulings of 12-20 on the first-run calibration, items 20 and
/// 24): where on one axis a template `template` long, searched within a box of the base from
/// `start` and `length` long on that axis of a base `base` long, starts in the base: the crop the
/// box was grown from, read backwards as [`display_calibration_axis_known`] reads it; `None` where
/// that place cannot be told. The one reading of a mark's base place: the tools' check of the file
/// and the Runtime's calibration both take it.
pub fn display_calibration_axis_place(
    start: i64,
    length: i64,
    template: i64,
    base: i64,
) -> Option<i64> {
    let margin = DISPLAY_CALIBRATION_SEARCH_MARGIN_PX;
    let end = start.saturating_add(length);
    let crop = if start > 0 {
        start.saturating_add(margin)
    } else if start == 0 && end < base {
        end.saturating_sub(margin).saturating_sub(template)
    } else {
        return None;
    };
    if !(0..=base.saturating_sub(template)).contains(&crop) {
        return None;
    }
    let grown_start = crop.saturating_sub(margin).max(0);
    let grown_end = crop
        .saturating_add(template)
        .saturating_add(margin)
        .min(base);
    ((grown_start, grown_end.saturating_sub(grown_start)) == (start, length)).then_some(crop)
}

/// The problems of the mark `mark` in one feature package, in the order they are judged.
fn mark_problems(package: &DisplayCalibrationPackage, mark: &str) -> Vec<StandardPackProblem> {
    let template = match package.targets.get(mark) {
        None => return vec![StandardPackProblem::DisplayCalibrationMarkUnknown],
        Some(DisplayCalibrationTarget::Other) => {
            return vec![StandardPackProblem::DisplayCalibrationMarkNotTemplate];
        }
        Some(DisplayCalibrationTarget::Template(template)) => template,
    };
    let mut problems = Vec::new();
    if template.factors_milli != [SCALE_IDENTITY_MILLI] {
        problems.push(StandardPackProblem::DisplayCalibrationMarkScaled);
    }
    match template.region {
        None => problems.push(StandardPackProblem::DisplayCalibrationMarkUnboxed),
        Some(region) => {
            let (width, height) = (
                i64::from(template.template.0),
                i64::from(template.template.1),
            );
            let (base_width, base_height) = (i64::from(package.base.0), i64::from(package.base.1));
            let known = display_calibration_axis_known(region.x, region.width, width, base_width)
                && display_calibration_axis_known(region.y, region.height, height, base_height);
            if !known && !template.anchored {
                problems.push(StandardPackProblem::DisplayCalibrationMarkUnplaced);
            }
        }
    }
    problems
}

/// The document: its members, its version, its game and its pages.
fn read_calibration(
    check: &mut Check,
    value: &Value,
    game: &str,
) -> Option<StandardPackDisplayCalibration> {
    let document = check.object(value, "", DOCUMENT_MEMBERS, &[])?;
    match document.get("schema_version").map(Value::as_str) {
        None | Some(Some(STANDARD_PACK_DISPLAY_CALIBRATION_SCHEMA_VERSION)) => {}
        Some(_) => check.malformed("/schema_version"),
    }
    match document.get("game").map(Value::as_str) {
        Some(None) => check.malformed("/game"),
        Some(Some(declared)) if declared != game => {
            check.issue(StandardPackProblem::GameMismatch, "/game");
        }
        _ => {}
    }
    let items = check.list(
        document.get("pages")?,
        "/pages",
        (1, MAX_DISPLAY_CALIBRATION_PAGES),
    )?;
    let mut seen = BTreeSet::new();
    let mut pages = Vec::new();
    let mut complete = true;
    for (index, item) in items.iter().enumerate() {
        match read_page(check, item, &format!("/pages/{index}"), &mut seen) {
            Some(page) => pages.push(page),
            None => complete = false,
        }
    }
    complete.then(|| StandardPackDisplayCalibration {
        game: game.to_owned(),
        pages,
    })
}

/// One page entry: its page (once in the file) and its marks (each once in the entry).
fn read_page(
    check: &mut Check,
    value: &Value,
    pointer: &str,
    seen: &mut BTreeSet<String>,
) -> Option<DisplayCalibrationPage> {
    let object = check.object(value, pointer, PAGE_MEMBERS, &[])?;
    let at_page = at(pointer, "page");
    let page = match object
        .get("page")
        .and_then(|page| page_word(check, page, &at_page))
    {
        Some(page) if seen.insert(page.clone()) => Some(page),
        Some(_) => {
            check.issue(StandardPackProblem::DisplayCalibrationDuplicate, at_page);
            None
        }
        None => None,
    };
    let marks = object
        .get("marks")
        .and_then(|marks| read_marks(check, marks, &at(pointer, "marks")));
    Some(DisplayCalibrationPage {
        page: page?,
        marks: marks?,
    })
}

/// A page's marks: [`MIN_DISPLAY_CALIBRATION_MARKS`] to [`MAX_DISPLAY_CALIBRATION_MARKS`] target
/// ids, each once.
fn read_marks(check: &mut Check, value: &Value, pointer: &str) -> Option<Vec<String>> {
    let items = check.list(
        value,
        pointer,
        (MIN_DISPLAY_CALIBRATION_MARKS, MAX_DISPLAY_CALIBRATION_MARKS),
    )?;
    let mut seen = BTreeSet::new();
    let mut marks = Vec::new();
    let mut complete = true;
    for (index, item) in items.iter().enumerate() {
        let at_mark = format!("{pointer}/{index}");
        match target_id(check, item, &at_mark) {
            Some(mark) if seen.insert(mark.clone()) => marks.push(mark),
            Some(_) => {
                check.issue(StandardPackProblem::DisplayCalibrationDuplicate, at_mark);
                complete = false;
            }
            None => complete = false,
        }
    }
    complete.then_some(marks)
}

/// A page id: 1 to [`MAX_STANDARD_PACK_PAGE_ID_BYTES`] bytes (`display_calibration_out_of_limits`
/// otherwise) of `[a-z][a-z0-9_]*` (`malformed` otherwise), as `pages.json` writes a page id.
fn page_word(check: &mut Check, value: &Value, pointer: &str) -> Option<String> {
    let Some(word) = value.as_str() else {
        check.malformed(pointer);
        return None;
    };
    if word.is_empty() || word.len() > MAX_STANDARD_PACK_PAGE_ID_BYTES {
        check.out_of_limits(pointer);
        None
    } else if standard_pack_page_id(word) {
        Some(word.to_owned())
    } else {
        check.malformed(pointer);
        None
    }
}

/// A mark, a target id: 1 to [`MAX_DISPLAY_CALIBRATION_MARK_BYTES`] bytes
/// (`display_calibration_out_of_limits` otherwise) without a control character (`malformed`
/// otherwise), compared as an opaque string.
fn target_id(check: &mut Check, value: &Value, pointer: &str) -> Option<String> {
    let Some(text) = value.as_str() else {
        check.malformed(pointer);
        return None;
    };
    if text.is_empty() || text.len() > MAX_DISPLAY_CALIBRATION_MARK_BYTES {
        check.out_of_limits(pointer);
        None
    } else if text.chars().any(char::is_control) {
        check.malformed(pointer);
        None
    } else {
        Some(text.to_owned())
    }
}

#[cfg(test)]
#[path = "standard_pack_display_calibration_tests.rs"]
mod tests;
