// SPDX-License-Identifier: AGPL-3.0-only

//! #463 S2-8' (`contracts/lab-recording.md`, "Folding swipes into a scrolling search"): a choice in
//! a scrolling list is recorded in stage one as what the agent did, several swipes, each a step of
//! its own with its screens, then the press on the wanted row. A package does not replay those
//! swipes: its select declares one scan and the kernel moves the list itself. `fold_scan` says,
//! after the fact, that the swipes from `first` to the press step - 1 and the press are one
//! scrolling search: each folded swipe stays in the file whole, marked as folded into the press
//! step (`folded_into`), which records the fold (`scan_fold`); nothing is moved, renumbered or
//! deleted, and a folded swipe is no effective step. `unfold_scan` undoes it. This slice declares
//! no scan and generates nothing new: a fold no scrolling select reads is a failed pre-check of
//! `record stop` (`scan_without_select`).
//!
//! Every refusal is `record_scan_invalid` with its `scan_problem` and writes nothing. The agent
//! names the steps; the tool finds no range by itself. Fix round 1: a fold changes no screen and
//! sends nothing, so a stopped recording takes it, and its undoing, as an amendment, as it takes a
//! mark ("Marking after stop"); `record_mark` lets these two step actions through and sets
//! `amended_at_unix_ms`, and the next `record stop` generates the package again.

use super::model::{
    ClickGesture, FoldAxis, FoldDirection, FoldPages, FoldPagesSpec, FoldedMove, LabRecording,
    RecordPoint, RecordRect, RecordingStep, StepScanFold,
};
use super::steps::{effective_step, step_ref};
use super::store::{blocked, invalid, now_unix_ms, with_details};
use crate::codes::{LabCode, ScanProblem};
use actingcommand_contract::outcome::{Detail, Outcome};
use actingcommand_contract::{LabError, LabResult};
use serde_json::{Value, json};

/// A swipe runs clearly along one axis when its move along that axis, in pixels between its own
/// two points, is not zero and at least this many times its move across it.
const AXIS_RATIO: u64 = 2;

/// `record_scan_invalid` on `step` with why, its details carrying the outcome with `scan_problem`
/// and the members of `extra`.
pub(crate) fn scan_invalid(
    step: u32,
    problem: ScanProblem,
    message: String,
    extra: Value,
) -> LabError {
    let mut details = json!({
        "step": step,
        "scan_problem": problem.as_str(),
        "outcome": Outcome::new(LabCode::RecordScanInvalid)
            .scan_problem(problem)
            .envelope(Detail::Full)
    });
    if let (Some(object), Some(extra)) = (details.as_object_mut(), extra.as_object()) {
        for (name, value) in extra {
            object.insert(name.clone(), value.clone());
        }
    }
    with_details(
        blocked(LabCode::RecordScanInvalid.as_str(), message),
        details,
    )
}

/// The press step whose fold `step` is part of: the step it is folded into, or its own serial
/// number when it holds a fold; `None` for a step of no fold.
pub(crate) fn fold_of(step: &RecordingStep) -> Option<u32> {
    step.folded_into
        .or_else(|| step.scan_fold.as_ref().map(|_| step.index))
}

/// `step_in_fold`: a step action or a mark names step `step`, part of the fold of the press step
/// `press` (a folded swipe, or the press step itself); the fold is undone first.
pub(crate) fn in_fold(step: u32, press: u32) -> LabError {
    let what = if step == press {
        format!("step {step} holds the fold of the swipes recorded before it")
    } else {
        format!(
            "step {step} is a swipe folded into the scrolling search of step {press}: it is no \
             effective step, and record review lists its screens in the sheet of step {press}"
        )
    };
    scan_invalid(
        step,
        ScanProblem::StepInFold,
        format!(
            "{what}; undo the fold first (step_action unfold_scan of step {press}, record mark \
             --unfold-scan {press}); nothing was written"
        ),
        json!({"fold_step": press}),
    )
}

/// #463 S2-13 with S2-8': the step `index` `record frames` lists the frames around: an effective
/// step, or a swipe folded into a press step's scrolling search, whose screens are those of the
/// list; any other is `effective_step`'s refusal.
pub(crate) fn effective_or_folded(
    recording: &LabRecording,
    index: u32,
) -> LabResult<&RecordingStep> {
    match step_ref(recording, index) {
        Some(step) if step.folded_into.is_some() && step.kept_on_path() => Ok(step),
        _ => effective_step(recording, index),
    }
}

/// The step whose screen a run meets `step` on: for a press step that holds a fold, its first
/// folded swipe, on whose screen before its scrolling search starts; `step` otherwise. #463 S2-7's
/// drop of a press before the last compares the next step's screen so.
pub(crate) fn met_on<'r>(
    recording: &'r LabRecording,
    step: &'r RecordingStep,
) -> &'r RecordingStep {
    step.scan_fold
        .as_ref()
        .and_then(|fold| step_ref(recording, fold.first))
        .unwrap_or(step)
}

/// `fold_scan {step: press, first}`: the swipes recorded from `first` to `press` - 1 are folded
/// into the scrolling search of the press `press`. Each folded step keeps every member and frame
/// and takes `folded_into: press`; the press step takes the fold (`scan_fold`): its first step,
/// the axis, each folded step with its direction against the first swipe's, and the time. The
/// recording is changed in memory only when every check holds ([`planned_fold`]). #500 SEEK-REC
/// (`contracts/lab-recording.md`, "A paged choice: straight to the wanted page"): with `pages`,
/// the steps folded are taps on a paged list's two page controls in place of swipes, each tap's
/// direction the control its point lies in, and the fold keeps the two boxes and the stated axis
/// ([`planned_page_fold`]).
pub(crate) fn fold_scan(
    recording: &mut LabRecording,
    press: u32,
    first: u32,
    pages: Option<&FoldPagesSpec>,
) -> LabResult<()> {
    let (axis, moves) = planned_fold(recording, press, first, pages)?;
    let mut fold = Some(StepScanFold {
        first,
        axis,
        moves,
        folded_at_unix_ms: now_unix_ms(),
        pages: pages.map(|pages| FoldPages {
            forward: pages.forward,
            back: pages.back,
        }),
    });
    for step in &mut recording.steps {
        if step.index == press {
            step.scan_fold = fold.take();
        } else if (first..press).contains(&step.index) {
            step.folded_into = Some(press);
        }
    }
    Ok(())
}

/// `unfold_scan {step: press}`: the fold of the press `press` is undone: its `scan_fold` and every
/// folded step's `folded_into` are taken off, and nothing else, so that the step table is byte for
/// byte what it was before the fold when nothing else changed in between (but for
/// `updated_at_unix_ms`, which every write sets). A step that holds no fold is `not_folded`.
pub(crate) fn unfold_scan(recording: &mut LabRecording, press: u32) -> LabResult<()> {
    let Some(step) = step_ref(recording, press) else {
        return Err(not_folded(press, None));
    };
    if step.scan_fold.is_none() {
        return Err(not_folded(press, step.folded_into));
    }
    // #463 S2-9a: a scrolling select reads the fold; it is taken off first.
    if super::scan::scrolls(step) {
        return Err(scan_invalid(
            press,
            ScanProblem::ScanSelected,
            format!(
                "the fold of step {press} is read by its scrolling select (rows and scan): take the \
                 select off first (clear_select on step {press}), then undo the fold; nothing was \
                 written"
            ),
            json!({}),
        ));
    }
    for step in &mut recording.steps {
        if step.index == press {
            step.scan_fold = None;
        }
        if step.folded_into == Some(press) {
            step.folded_into = None;
        }
    }
    Ok(())
}

/// `not_folded`: `unfold_scan` names step `press`, which holds no fold (`into`: the press step it
/// is folded into, when it is a folded swipe).
fn not_folded(press: u32, into: Option<u32>) -> LabError {
    let hint = into.map_or_else(
        || "record status shows the fold on the press step it was made on (scan_fold)".to_owned(),
        |into| format!("it is a swipe folded into step {into}: name step {into}"),
    );
    scan_invalid(
        press,
        ScanProblem::NotFolded,
        format!("step {press} holds no fold to undo; {hint}; nothing was written"),
        json!({"folded_into": into}),
    )
}

/// `scan_not_selected`, the refusal `record stop` and its dry run give a press step `press` that
/// holds the fold `fold` and declares no scrolling select (`record ready`'s item
/// `scan_without_select`). #463 S2-9a: the scrolling select is declared on the press step (a
/// select with `rows` and `scan`), or the fold is undone.
pub(crate) fn scan_not_selected(press: u32, fold: &StepScanFold) -> LabError {
    let last = press.saturating_sub(1);
    scan_invalid(
        press,
        ScanProblem::ScanNotSelected,
        format!(
            "the swipes of steps {}..{last} are folded into the scrolling search of step {press}, \
             which declares no scrolling select yet: its package would press without scrolling. \
             Declare it on step {press} (a select with rows and scan), or, to make the package \
             without the fold, undo it (step_action unfold_scan of step {press}); nothing was \
             written",
            fold.first
        ),
        json!({"first": fold.first}),
    )
}

/// Every check of `fold_scan {step: press, first}`, in order, before anything is changed; the fold's
/// axis and its folded steps with their directions when they all hold. `fold_range_invalid`: `first`
/// is not below `press`; a step of `first..=press` is unknown, dropped, converted into a transition,
/// or folded or holding a fold already; fix round 1: such a step that is an optional step a stopped
/// recording inserted after the stop is `inserted_in_range`; the press step's effect is no executed
/// tap ([`one_tap`]); a step between is no executed swipe with its two points on record
/// ([`swipe_ends`]). Then, step by step, what a folded step would lose ([`would_lose`]; fix round 1:
/// then an optional step inserted after it after the stop and not given up, `would_lose_inserted`).
/// Then the swipes' run: each along one axis clearly, the first's ([`run_of`],
/// `move_axis_unclear`), and no swipe in the first's direction after one against it
/// (`move_after_back`). An ending a stopped recording took names no step (its frame is a file the
/// caller gave, its marks carry step 0, and a mark it reuses is an own mark of a step, which the
/// fold refuses already, `would_lose_marks`), so nothing of an ending is checked here. #500
/// SEEK-REC: with `pages`, after the press step's tap, the steps between are taps on the page
/// controls ([`planned_page_fold`]).
fn planned_fold(
    recording: &LabRecording,
    press: u32,
    first: u32,
    pages: Option<&FoldPagesSpec>,
) -> LabResult<(FoldAxis, Vec<FoldedMove>)> {
    let range = |at: Option<u32>, why: String| {
        scan_invalid(
            press,
            ScanProblem::FoldRangeInvalid,
            format!(
                "fold_scan folds the swipes recorded from step {first} to step {press} - 1 into the \
                 press of step {press}, and {why}; name the press of the wanted row as step and \
                 the first swipe before it as first; nothing was written"
            ),
            json!({"first": first, "at": at}),
        )
    };
    if first >= press {
        return Err(range(
            None,
            format!("first {first} is not below step {press}"),
        ));
    }
    let step_of = |index: u32| {
        step_ref(recording, index)
            .ok_or_else(|| range(Some(index), format!("step {index} does not exist")))
    };
    let pressed = step_of(press)?;
    let swipes = (first..press).map(step_of).collect::<LabResult<Vec<_>>>()?;
    for step in swipes.iter().chain(std::iter::once(&pressed)) {
        if let Some(state) = off_path(step) {
            return Err(range(
                Some(step.index),
                format!("step {} is {state}", step.index),
            ));
        }
        // Fix round 1: a stopped recording takes a fold, and holds what only exists after the
        // stop. An optional step inserted after the stop is no recorded step of the path.
        if let Some(after) = step.inserted_after {
            return Err(scan_invalid(
                press,
                ScanProblem::InsertedInRange,
                format!(
                    "step {} is an optional step inserted after step {after} after the stop, no \
                     step recorded on the path; fold the swipes recorded before a recorded press; \
                     nothing was written",
                    step.index
                ),
                json!({"first": first, "at": step.index, "inserted_after": after}),
            ));
        }
        // #506 T2: nor is a press step inserted before a step after the stop.
        if let Some(before) = step.inserted_before {
            return Err(scan_invalid(
                press,
                ScanProblem::InsertedInRange,
                format!(
                    "step {} is a press step inserted before step {before} after the stop, no step \
                     recorded on the path; fold the swipes recorded before a recorded press; \
                     nothing was written",
                    step.index
                ),
                json!({"first": first, "at": step.index, "inserted_before": before}),
            ));
        }
    }
    if !one_tap(pressed) {
        return Err(range(
            Some(press),
            format!("the effect of step {press} is no executed tap"),
        ));
    }
    if let Some(pages) = pages {
        return planned_page_fold(recording, (press, first), &swipes, pages);
    }
    let mut ends = Vec::with_capacity(swipes.len());
    for step in &swipes {
        let Some(points) = swipe_ends(step) else {
            return Err(range(
                Some(step.index),
                format!(
                    "the effect of step {} is no executed swipe with its two points on record",
                    step.index
                ),
            ));
        };
        ends.push((step.index, points));
    }
    losses(recording, (press, first), &swipes)?;
    let mut first_run = None;
    let mut back_seen = false;
    let mut moves = Vec::with_capacity(ends.len());
    for (index, (from, to)) in ends {
        let moved = json!({"first": first, "at": index, "from": from, "to": to});
        let Some((axis, positive)) = run_of(from, to) else {
            return Err(scan_invalid(
                press,
                ScanProblem::MoveAxisUnclear,
                format!(
                    "the swipe of step {index} from {},{} to {},{} runs clearly along neither axis \
                     (its move along one axis is not at least {AXIS_RATIO} times its move across \
                     it); nothing was written",
                    from.x, from.y, to.x, to.y
                ),
                moved,
            ));
        };
        let (first_axis, first_positive) = *first_run.get_or_insert((axis, positive));
        if axis != first_axis {
            return Err(scan_invalid(
                press,
                ScanProblem::MoveAxisUnclear,
                format!(
                    "the swipe of step {index} runs along another axis than the first swipe of \
                     step {first}; nothing was written"
                ),
                moved,
            ));
        }
        let direction = if positive == first_positive {
            FoldDirection::Forward
        } else {
            FoldDirection::Back
        };
        if direction == FoldDirection::Forward && back_seen {
            return Err(scan_invalid(
                press,
                ScanProblem::MoveAfterBack,
                format!(
                    "the swipe of step {index} runs forward again after a swipe back: the \
                     demonstration goes forward as often as needed, then back as often as needed, \
                     then presses; nothing was written"
                ),
                moved,
            ));
        }
        back_seen |= direction == FoldDirection::Back;
        moves.push(FoldedMove {
            step: index,
            direction,
        });
    }
    let Some((axis, _)) = first_run else {
        return Err(range(None, "the range holds no swipe".to_owned()));
    };
    Ok((axis, moves))
}

/// What a step of the range `first..press` of the fold of the press step `press` would lose, step
/// by step, each with its word ([`would_lose`]), and (fix round 1) an optional step a stopped
/// recording inserted after it after the stop and has not given up (`would_lose_inserted`), and
/// (#506 T2) a press step inserted before it.
fn losses(
    recording: &LabRecording,
    (press, first): (u32, u32),
    swipes: &[&RecordingStep],
) -> LabResult<()> {
    for step in swipes {
        if let Some((problem, what)) = would_lose(step) {
            return Err(scan_invalid(
                press,
                problem,
                format!(
                    "step {} {what}, which the fold would lose: a folded step is no step of the \
                     package; take it off first, or fold another range; nothing was written",
                    step.index
                ),
                json!({"first": first, "at": step.index}),
            ));
        }
        // Fix round 1: an optional step a stopped recording inserted after a swipe of the range
        // would run after no step of the package.
        if let Some(inserted) = recording
            .steps
            .iter()
            .find(|other| other.kept_on_path() && other.inserted_after == Some(step.index))
        {
            return Err(scan_invalid(
                press,
                ScanProblem::WouldLoseInserted,
                format!(
                    "step {} has the optional step {} inserted after it after the stop, which the \
                     fold would lose: a folded step is no step of the package for it to run after; \
                     give it up first (remove_inserted {}), or fold another range; nothing was \
                     written",
                    step.index, inserted.index, inserted.index
                ),
                json!({"first": first, "at": step.index, "inserted": inserted.index}),
            ));
        }
        // #506 T2: so would a press step inserted before a swipe of the range, which presses on
        // that swipe's page.
        if let Some(inserted) = recording
            .steps
            .iter()
            .find(|other| other.kept_on_path() && other.inserted_before == Some(step.index))
        {
            return Err(scan_invalid(
                press,
                ScanProblem::WouldLoseInserted,
                format!(
                    "step {} has the press step {} inserted before it after the stop, which the \
                     fold would lose: a folded step has no page of the package for it to press on; \
                     give it up first (remove_inserted {}), or fold another range; nothing was \
                     written",
                    step.index, inserted.index, inserted.index
                ),
                json!({"first": first, "at": step.index, "inserted": inserted.index}),
            ));
        }
    }
    Ok(())
}

/// #500 SEEK-REC (`contracts/lab-recording.md`, "A paged choice: straight to the wanted page"):
/// the checks of `fold_scan {step: press, first, pages}` after the press step's own, in order:
/// the two boxes, each inside the recording's frame and apart from the other (the Lab's own
/// reading, `validation_failed`); every step between an executed tap (`fold_range_invalid`); what
/// a folded step would lose ([`losses`]); then each tap by the box its point lies in: in neither
/// (`tap_outside_controls`); a tap on the back control before any on the forward control
/// (`back_before_forward`: the demonstration starts on the list's first page); a tap on the
/// forward control after one on the back control (`move_after_back`). The fold's axis is the one
/// `pages` states, the axis the list's rows run along on each page.
fn planned_page_fold(
    recording: &LabRecording,
    (press, first): (u32, u32),
    taps: &[&RecordingStep],
    pages: &FoldPagesSpec,
) -> LabResult<(FoldAxis, Vec<FoldedMove>)> {
    let boxes = [("forward", pages.forward), ("back", pages.back)];
    if let Some((word, _)) = boxes
        .iter()
        .find(|(_, rect)| rect.width < 1 || rect.height < 1)
    {
        return Err(invalid(
            "validation_failed",
            format!("pages.{word}: a rectangle needs width and height >= 1"),
        ));
    }
    if let Some(size) = recording.coordinate_space
        && let Some((word, _)) = boxes
            .iter()
            .find(|(_, rect)| !super::frames::rect_inside(*rect, size))
    {
        return Err(invalid(
            "validation_failed",
            format!(
                "pages.{word} does not lie inside the {}x{} frame",
                size.width, size.height
            ),
        ));
    }
    if overlap(pages.forward, pages.back) {
        return Err(invalid(
            "validation_failed",
            "pages.forward and pages.back overlap: each tap is told forward or back by the one \
             box its point lies in",
        ));
    }
    let mut points = Vec::with_capacity(taps.len());
    for step in taps {
        let point = step
            .click
            .as_ref()
            .and_then(|click| click.execution.as_ref())
            .map(|execution| execution.point)
            .filter(|_| one_tap(step));
        let Some(point) = point else {
            return Err(scan_invalid(
                press,
                ScanProblem::FoldRangeInvalid,
                format!(
                    "fold_scan with pages folds the taps on the page controls recorded from step \
                     {first} to step {press} - 1 into the press of step {press}, and the effect of \
                     step {} is no executed tap; nothing was written",
                    step.index
                ),
                json!({"first": first, "at": step.index}),
            ));
        };
        points.push((step.index, point));
    }
    losses(recording, (press, first), taps)?;
    let mut forward_seen = false;
    let mut back_seen = false;
    let mut moves = Vec::with_capacity(points.len());
    for (index, point) in points {
        let tapped = json!({"first": first, "at": index, "point": point,
                            "forward": pages.forward, "back": pages.back});
        let direction = if inside(point, pages.forward) {
            FoldDirection::Forward
        } else if inside(point, pages.back) {
            FoldDirection::Back
        } else {
            return Err(scan_invalid(
                press,
                ScanProblem::TapOutsideControls,
                format!(
                    "the tap of step {index} at {},{} lies in neither page control (pages.forward, \
                     pages.back): a fold of page taps holds taps on the two controls alone; \
                     nothing was written",
                    point.x, point.y
                ),
                tapped,
            ));
        };
        if direction == FoldDirection::Back && !forward_seen {
            return Err(scan_invalid(
                press,
                ScanProblem::BackBeforeForward,
                format!(
                    "the tap of step {index} is on the back control before any tap on the forward \
                     control: the demonstration starts on the list's first page, taps forward to \
                     its last page, then back to the wanted page (a list that opens on the page \
                     last shown is set to its first page before the recording); nothing was \
                     written"
                ),
                tapped,
            ));
        }
        if direction == FoldDirection::Forward && back_seen {
            return Err(scan_invalid(
                press,
                ScanProblem::MoveAfterBack,
                format!(
                    "the tap of step {index} is on the forward control after a tap on the back \
                     control: the demonstration taps forward to the list's last page, then back \
                     to the wanted page, then presses; nothing was written"
                ),
                tapped,
            ));
        }
        forward_seen |= direction == FoldDirection::Forward;
        back_seen |= direction == FoldDirection::Back;
        moves.push(FoldedMove {
            step: index,
            direction,
        });
    }
    Ok((pages.axis, moves))
}

/// Whether `point` lies in `rect`.
fn inside(point: RecordPoint, rect: RecordRect) -> bool {
    i64::from(point.x) >= i64::from(rect.x)
        && i64::from(point.y) >= i64::from(rect.y)
        && i64::from(point.x) < i64::from(rect.x) + i64::from(rect.width)
        && i64::from(point.y) < i64::from(rect.y) + i64::from(rect.height)
}

/// Whether the rectangles `a` and `b` share a pixel.
fn overlap(a: RecordRect, b: RecordRect) -> bool {
    let apart = |start: i32, extent: i32, other: i32, other_extent: i32| {
        i64::from(start) + i64::from(extent) <= i64::from(other)
            || i64::from(other) + i64::from(other_extent) <= i64::from(start)
    };
    !(apart(a.x, a.width, b.x, b.width) || apart(a.y, a.height, b.y, b.height))
}

/// Why `step` cannot be in a fold's range: dropped, converted into a transition, or folded into
/// another press step or holding a fold already; `None` when it can. (Fix round 1: a step inserted
/// after the stop has its own word, `inserted_in_range`, in [`planned_fold`].)
fn off_path(step: &RecordingStep) -> Option<String> {
    if step.dropped {
        return Some("dropped".to_owned());
    }
    if step.converted_to_transition {
        return Some("converted into a transition".to_owned());
    }
    fold_of(step).map(|press| format!("in the fold of step {press} already"))
}

/// Whether the effect of `step` is one executed tap: a performed click without a gesture, and no
/// application operation.
fn one_tap(step: &RecordingStep) -> bool {
    step.application.is_none()
        && step
            .click
            .as_ref()
            .is_some_and(|click| click.executed() && click.gesture.is_none())
}

/// The two points of the executed swipe of `step`, as its execution holds them: a performed drag
/// with its end on record, and no application operation; `None` for any other effect.
fn swipe_ends(step: &RecordingStep) -> Option<(RecordPoint, RecordPoint)> {
    if step.application.is_some() {
        return None;
    }
    let click = step.click.as_ref().filter(|click| click.executed())?;
    if !matches!(click.gesture, Some(ClickGesture::Drag { .. })) {
        return None;
    }
    let execution = click.execution.as_ref()?;
    Some((execution.point, execution.to_point?))
}

/// What a folded `step` would lose, with its word: marks of its own, its page's name, its
/// optional flag, a choice (marked or refined by a select), a transition after its effect.
fn would_lose(step: &RecordingStep) -> Option<(ScanProblem, &'static str)> {
    [
        (
            !step.marks.is_empty(),
            ScanProblem::WouldLoseMarks,
            "has marks of its own",
        ),
        (
            step.page.is_some(),
            ScanProblem::WouldLosePage,
            "names its page",
        ),
        (
            step.optional.is_some(),
            ScanProblem::WouldLoseOptional,
            "is optional",
        ),
        (
            step.choice.is_some() || step.select.is_some(),
            ScanProblem::WouldLoseChoice,
            "holds a choice",
        ),
        (
            step.transition.is_some(),
            ScanProblem::WouldLoseTransition,
            "has a transition after its effect",
        ),
    ]
    .into_iter()
    .find(|(lost, _, _)| *lost)
    .map(|(_, problem, what)| (problem, what))
}

/// The axis a swipe from `from` to `to` runs clearly along and whether it runs towards larger
/// coordinates: vertical when its vertical move is not zero and at least [`AXIS_RATIO`] times its
/// horizontal move, horizontal the other way round; `None` when neither holds.
fn run_of(from: RecordPoint, to: RecordPoint) -> Option<(FoldAxis, bool)> {
    let across = i64::from(to.x) - i64::from(from.x);
    let down = i64::from(to.y) - i64::from(from.y);
    let (moved_x, moved_y) = (across.unsigned_abs(), down.unsigned_abs());
    if moved_y > 0 && moved_y >= moved_x.saturating_mul(AXIS_RATIO) {
        Some((FoldAxis::Vertical, down > 0))
    } else if moved_x > 0 && moved_x >= moved_y.saturating_mul(AXIS_RATIO) {
        Some((FoldAxis::Horizontal, across > 0))
    } else {
        None
    }
}
