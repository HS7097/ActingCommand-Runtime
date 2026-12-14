// SPDX-License-Identifier: AGPL-3.0-only

//! #500 SEEK-REC (`contracts/lab-recording.md`, "A paged choice: straight to the wanted page"): a
//! choice in a list of pages turned by two page controls, recorded as it was played: the list
//! opened on its first page, a tap on the forward control to each next page up to the last one,
//! taps on the back control to the wanted page, the press on the wanted row. `fold_scan` with
//! `pages` folds those taps into the press step, each told forward or back by the box its point
//! lies in (`fold::planned_page_fold`). The press step's select states the kind `seek` (`rows`, and
//! `scan {list, start, stop: "seek"}`, `start` the region of the mark that tells the pages apart,
//! at the same place on each page) and names the pressed name; a rule gives the value of its
//! variable, which has no default. `record stop` generates it as a select over a scan that seeks
//! its page (`contracts/selection-graph.md`, "A scan that seeks its page"): the advance a tap on
//! the forward control, its reverse a tap on the back control, the page order's checks each page's
//! mark cut from that page's screen, its `seek` the variable and the names each page showed.
//!
//! - **The members of each page** are the names the kernel's dry run read on that page's first
//!   screen; a name read on two pages, or one of the select's names read on none, is refused, and
//!   a page shown again after a tap back must show the same names.
//! - **The pages' marks** are compared on every screen: each page's own mark must clear the
//!   threshold by a margin, every other page's must stay below it by a margin.
//! - **The kernel's offline entry** (`dry_run_scan_decide`, called, never copied) turns from the
//!   first page to each page with one of that page's names as the rule's value, and from the last
//!   page back to the pressed page with the pressed name, as demonstrated: each must stop early on
//!   that page, read every one of its names and no other, and decide the name it was given.

use super::{
    ANCHOR, Admitted, COVERAGE_INCOMPLETE, DECISION_MISMATCH, MAX_INSTANCES, MAX_VIEWPORTS, NAME,
    Numbers, POSITION_UNREAD, PROBE_INSTANCE, ROWS_NOT_FOUND, Refusals, ScanRecord, ScreenRows,
    across, admitted_probe, after_of, along, asset_of, bare_document, coverage_word,
    first_decision_failed, frame_of, judge_live_frame, kernel_failure, live_checks, loaded_of,
    mismatch, names_read, offline_of, owned_frame, public_decision, rect_json, region_json,
    relative, rows_and_scan, screen_missing, target_id, unread_rows, unsigned, with_scan,
};
use crate::LabOcr;
use crate::codes::{LabCode, SelectProblem};
use crate::recording::crosscheck::{
    Failures, FirstDecision, FrameCache, Locus, evaluator_bundle, public_frames,
};
use crate::recording::frames::{LoadedFrame, crop_png, read_stored_frame};
use crate::recording::generate::{Plan, PlanStep, SELECT_FEATURE, select_policy_document};
use crate::recording::marks::MarkRejection;
use crate::recording::model::{
    FoldAxis, FoldDirection, FoldPages, LabRecording, RecordRect, RecordingStep, ScanDecision,
    ScanMarkScore, ScanNumber, ScanNumberOrigin, ScanNumberSource, ScanNumberValue, ScanPageMarks,
    ScanPages, ScanRegion, ScanScreen, ScanScreenRole, ScanSeekRun, ScanSelfTestOutcome,
    SelectRowsSpec, SelectScanSpec, SelectScanState, SelectSelfTest, SelectSpec, SelfTestStatus,
    StepScanFold, StepSelect,
};
use crate::recording::ready::press_frame;
use crate::recording::select::{
    NAME_UNREAD, SELECT_REJECTION_ID, SELF_TEST_ERROR, SelectChecked, SelectFrame, SelectProbe,
    decide, select_invalid,
};
use crate::recording::steps::{live_primary, step_ref};
use crate::recording::store::{blocked, invalid};
use actingcommand_contract::{
    InstanceFactContext, InstanceFactSnapshot, LabError, LabResult, ScanCoverageState,
};
use actingcommand_execution_kernel::{
    PreparedContainedTask, ScanDryRunDecided, dry_run_scan_decide,
};
use actingcommand_recognition::color_digest::FRAME_CHANGE_MAX_MILLI;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// The words of the self-test's refusals that only a paged choice has (`record_mark_rejected` with
/// `{id: "select", reason}`; `record stop`'s `record_step_self_mismatch` with `reason`): a name read
/// on two pages; a name of the select read on no page; a page's screen, or the offline entry's run
/// to it, that does not read exactly that page's names; two pages' marks that no threshold tells
/// apart by the margin; a page's own mark that does not clear the threshold by the margin.
const NAME_ON_TWO_PAGES: &str = "seek_name_on_two_pages";
const NAME_ON_NO_PAGE: &str = "seek_name_on_no_page";
const MEMBER_UNREAD: &str = "seek_member_unread";
const PAGE_MARKS_ALIKE: &str = "seek_page_marks_alike";
const PAGE_MARK_UNMATCHED: &str = "seek_page_mark_unmatched";
/// The margin, in thousandths, by which a page's own mark clears the page marks' threshold and
/// every other page's mark stays below it, on every screen of the demonstration.
const MARGIN_MILLI: i64 = 30;
/// The highest threshold of a template, in thousandths.
const MOST_MILLI: u64 = 1000;
/// The bound of a paged choice's coverage viewports: its scan reads one page (the kernel admits no
/// fewer than 2).
const VIEWPORTS: u64 = 2;
/// What `seek_name_on_no_page` tells the agent to do.
const NO_PAGE_HINT: &str = "every name of the select is a value of its variable, and the kernel \
    takes a value only on exactly one page: take the name out of names, or record the business \
    again so that the demonstration shows the page that holds it; a row the anchor did not find, \
    or one the list's region cuts, reads no name (give scan.numbers.anchor_threshold_milli lower \
    when the rows' anchors score below the threshold, or scan.list whole around every row)";
/// What `seek_page_marks_alike` tells the agent to do.
const ALIKE_HINT: &str = "the page marks of two pages are too alike: give start the region of a \
    mark that differs from page to page (a page number, a title), or give \
    scan.numbers.page_mark_threshold_milli between the closest other page's score and the own \
    page's, the margin from each; a tap the list absorbed shows one page twice: record the \
    business again";

/// #500 SEEK-REC: the part of the template of page `page`'s mark, `page_00` the first.
fn page_part(page: u32) -> String {
    format!("page_{page:02}")
}

/// The screens that show each page first, page 0 first: the first screen and those after a tap on
/// the forward control.
fn page_screens(screens: &[ScanScreen]) -> Vec<&ScanScreen> {
    screens
        .iter()
        .filter(|screen| screen.role != ScanScreenRole::Back)
        .collect()
}

/// How many pages the demonstration of `state` showed.
fn page_count(state: &SelectScanState) -> u32 {
    u32::try_from(page_screens(&state.screens).len()).unwrap_or(u32::MAX)
}

/// The screens of the demonstrated way to the pressed page: the last page's, then the screen after
/// each tap on the back control.
fn pressed_way(state: &SelectScanState) -> Vec<&ScanScreen> {
    page_screens(&state.screens)
        .last()
        .copied()
        .into_iter()
        .chain(
            state
                .screens
                .iter()
                .filter(|screen| screen.role == ScanScreenRole::Back),
        )
        .collect()
}

/// The templates a paged choice declares: the row's anchor and every page's mark.
pub(super) fn template_parts(state: &SelectScanState) -> Vec<String> {
    std::iter::once(ANCHOR.to_owned())
        .chain((0..page_count(state)).map(page_part))
        .collect()
}

/// #500 SEEK-REC: whether the number `name` is one a scan of the kind `seeks` takes: a scrolling
/// select's advance is a drag (its steps and duration), a paged choice's a tap (its page step and
/// its page marks' threshold). LAB-SCAN-GEOM: the anchor's threshold is either kind's.
pub(super) fn number_of_kind(name: ScanNumber, seeks: bool) -> bool {
    match name {
        ScanNumber::AdvanceMinContentStepPx
        | ScanNumber::AdvanceMaxContentStepPx
        | ScanNumber::AdvanceDurationMs => !seeks,
        ScanNumber::PageStepPx | ScanNumber::PageMarkThresholdMilli => seeks,
        _ => true,
    }
}

/// #500 SEEK-REC: whether the number `name` is a threshold in thousandths.
pub(super) fn thousandths(name: ScanNumber) -> bool {
    matches!(
        name,
        ScanNumber::AnchorThresholdMilli | ScanNumber::PageMarkThresholdMilli
    )
}

/// #500 SEEK-REC: the shape of a paged choice's request beside a scrolling select's
/// (`scan::validate_scan_shape`): no end mark (`end_with_seek`: its pages' marks are its ends);
/// neither `wanted.default` nor `wanted.fixed` (`wanted_value_with_seek`: a rule gives the value);
/// no `on_empty_key` (`on_empty_with_seek`: it reads one page, and a value its page does not show
/// fails the run); a `pressed` name (`seek_pressed_missing`: no default stands for it).
pub(super) fn validate_shape(
    step: Option<u32>,
    select: &SelectSpec,
    scan: &SelectScanSpec,
) -> LabResult<()> {
    let refuse = |problem: SelectProblem, message: &str| {
        Err(select_invalid(
            step,
            problem,
            format!("{message}; nothing was written"),
        ))
    };
    if scan.end.is_some() {
        return refuse(
            SelectProblem::EndWithSeek,
            "the request's scan turns pages (stop seek) and gives an end mark: a paged choice's \
             ends are its first and last pages' marks, cut at start; leave end out",
        );
    }
    if select.wanted.default.is_some() || select.wanted.fixed.is_some() {
        return refuse(
            SelectProblem::WantedValueWithSeek,
            "the request's scan turns pages (stop seek) and its wanted gives a default or fixed \
             names: a rule gives the value of a paged choice's variable, which has no default; \
             give wanted its name alone, and the demonstrated name as pressed",
        );
    }
    if select.on_empty_key.is_some() {
        return refuse(
            SelectProblem::OnEmptyWithSeek,
            "the request's scan turns pages (stop seek) and gives an on_empty_key: a paged choice \
             reads the one page that holds the value, so a run never ends normally where the page \
             does not show it; it fails there. Leave on_empty_key out",
        );
    }
    if select.pressed.is_none() {
        return refuse(
            SelectProblem::SeekPressedMissing,
            "the request's scan turns pages (stop seek) and names no pressed name: a paged \
             choice's variable has no default to stand for the name the demonstration pressed; \
             give pressed",
        );
    }
    Ok(())
}

/// The recording's own default template threshold, in thousandths.
pub(super) fn default_threshold(recording: &LabRecording) -> u64 {
    let milli = (recording.defaults.template_threshold.clamp(0.0, 1.0) * 1000.0).round();
    milli as u64
}

/// A template's score in thousandths.
fn milli(score: f32) -> i64 {
    (f64::from(score) * 1000.0).round() as i64
}

/// A threshold in thousandths as a template target writes it.
pub(super) fn fraction(milli: u64) -> f64 {
    u32::try_from(milli).map_or(1.0, |milli| f64::from(milli) / 1000.0)
}

/// #500 SEEK-REC (`contracts/lab-recording.md`, "A paged choice: straight to the wanted page"):
/// every number of a paged choice's scan and layout, in this order, each the request's given value
/// or the one the Lab writes (`b` and `e` the list's and the row's extents along the fold's axis,
/// `c` the list's extent across it, `N` the pages the demonstration showed): the reposition's
/// largest step `b − e` (`list_and_row`); the settle's interval, the first forward tap's after
/// loop's, and its timeout, twice the longest time a tap's screen took to be captured after it
/// plus the interval (`first_forward_tap`, `fold_taps`); the tolerance, the edge margin and the
/// signature's grid from the row, the signature distance and the one overlapping row, as a
/// scrolling select's; one column (`generator`), and the spacing written as the list's extents, `b`
/// along the axis and the trailing gap, `c` across it (`list_and_row`: the scan reads one page,
/// whose rows the self-test proves read whole, page by page); the most anchors a page's screen
/// showed plus 2, at most 64 (`screens`; before they are read, 64); the coverage viewports 2
/// (`generator`), the flips `2 (N − 1)`, 1 to 128 (`pages`: one tap the list absorbs per page); the
/// scan's time, the viewports and the flips and one more, each a tap and its settle, plus one
/// screen's reads of every anchor (`scan_moves`); the page step `b` (`list_and_row`); the anchor's
/// threshold, the recording's default template threshold (`recording_defaults`); the page marks'
/// threshold, that default or the closest other page's score plus the margin, whichever is higher,
/// at most 1000 (`page_marks`; before the marks are compared, the default).
fn numbers(
    index: u32,
    spec: &SelectSpec,
    (axis, pages): (FoldAxis, u32),
    taps: &[(&RecordingStep, FoldDirection)],
    screens: Option<&[ScreenRows]>,
    (default, closest): (u64, Option<i64>),
) -> LabResult<Vec<ScanNumberValue>> {
    let (rows, scan) = rows_and_scan(spec)?;
    let mut numbers = Numbers {
        index,
        given: &scan.numbers,
        taken: Vec::new(),
    };
    let (_, list_length) = along(axis, scan.list);
    let (_, list_cross) = across(axis, scan.list);
    let (_, row_length) = along(axis, rows.row);
    let (_, row_cross) = across(axis, rows.row);
    let length = unsigned(list_length).max(1);
    let cross = unsigned(list_cross).max(1);
    let room = unsigned(list_length - row_length).max(1);
    let first_forward = taps
        .iter()
        .find(|(_, direction)| *direction == FoldDirection::Forward)
        .map(|(tap, _)| *tap);
    let waited = taps
        .iter()
        .map(|(tap, _)| after_of(tap).map(|record| record.waited_ms))
        .collect::<Option<Vec<_>>>()
        .and_then(|waited| waited.into_iter().max());
    numbers.take_labelled(
        ScanNumber::RepositionMaxContentStepPx,
        ScanNumberSource::ListAndRow,
        Some(room),
        ScanNumberOrigin::Derived,
    )?;
    let interval = numbers.take(
        ScanNumber::SettleIntervalMs,
        ScanNumberSource::FirstForwardTap,
        first_forward
            .and_then(after_of)
            .and_then(|record| record.interval_ms),
    )?;
    let timeout = numbers.take_labelled(
        ScanNumber::SettleTimeoutMs,
        ScanNumberSource::FoldTaps,
        waited.map(|waited| waited.saturating_mul(2).saturating_add(interval)),
        ScanNumberOrigin::Derived,
    )?;
    let tolerance = numbers.take_labelled(
        ScanNumber::PositionTolerancePx,
        ScanNumberSource::Row,
        Some((unsigned(row_length) / 10).max(2)),
        ScanNumberOrigin::Derived,
    )?;
    numbers.take_labelled(
        ScanNumber::EdgeMarginPx,
        ScanNumberSource::Row,
        Some(tolerance),
        ScanNumberOrigin::Derived,
    )?;
    let cells = (unsigned(row_cross) / unsigned(row_length).max(1)).clamp(1, 8);
    let (columns, signature_rows) = match axis {
        FoldAxis::Vertical => (cells, 1),
        FoldAxis::Horizontal => (1, cells),
    };
    numbers.take_labelled(
        ScanNumber::SignatureColumns,
        ScanNumberSource::Row,
        Some(columns),
        ScanNumberOrigin::Derived,
    )?;
    numbers.take_labelled(
        ScanNumber::SignatureRows,
        ScanNumberSource::Row,
        Some(signature_rows),
        ScanNumberOrigin::Derived,
    )?;
    numbers.take_labelled(
        ScanNumber::SignatureMaxDistanceMilli,
        ScanNumberSource::FrameChangeBound,
        Some(u64::from(FRAME_CHANGE_MAX_MILLI)),
        ScanNumberOrigin::Default,
    )?;
    numbers.take_labelled(
        ScanNumber::MinOverlapInstances,
        ScanNumberSource::Generator,
        Some(1),
        ScanNumberOrigin::Default,
    )?;
    numbers.take_labelled(
        ScanNumber::SpacingColumns,
        ScanNumberSource::Generator,
        Some(1),
        ScanNumberOrigin::Default,
    )?;
    for (name, extent) in [
        (ScanNumber::SpacingMaxAxisGapPx, length),
        (ScanNumber::SpacingMaxTrailingGapPx, length),
        (ScanNumber::SpacingMaxCrossLeadPx, cross),
        (ScanNumber::SpacingMaxCrossGapPx, cross),
    ] {
        numbers.take_labelled(
            name,
            ScanNumberSource::ListAndRow,
            Some(extent),
            ScanNumberOrigin::Derived,
        )?;
    }
    let shown = screens.map_or(MAX_INSTANCES, |screens| {
        screens
            .iter()
            .map(|screen| u64::try_from(screen.anchors).unwrap_or(u64::MAX))
            .max()
            .unwrap_or(0)
            .saturating_add(2)
            .min(MAX_INSTANCES)
    });
    let instances = numbers.take_labelled(
        ScanNumber::MaxInstances,
        ScanNumberSource::Screens,
        Some(shown),
        ScanNumberOrigin::Derived,
    )?;
    let viewports = numbers.take_labelled(
        ScanNumber::MaxViewports,
        ScanNumberSource::Generator,
        Some(VIEWPORTS),
        ScanNumberOrigin::Default,
    )?;
    let flips = numbers.take_labelled(
        ScanNumber::MaxRepositionViewports,
        ScanNumberSource::Pages,
        Some(
            u64::from(pages.saturating_sub(1))
                .saturating_mul(2)
                .clamp(1, MAX_VIEWPORTS),
        ),
        ScanNumberOrigin::Derived,
    )?;
    numbers.take_labelled(
        ScanNumber::MaxMs,
        ScanNumberSource::ScanMoves,
        Some(
            viewports
                .saturating_add(flips)
                .saturating_add(1)
                .saturating_mul(timeout)
                .saturating_add(instances.saturating_mul(spec.read.timeout_ms)),
        ),
        ScanNumberOrigin::Derived,
    )?;
    numbers.take_labelled(
        ScanNumber::PageStepPx,
        ScanNumberSource::ListAndRow,
        Some(length),
        ScanNumberOrigin::Derived,
    )?;
    numbers.take_labelled(
        ScanNumber::AnchorThresholdMilli,
        ScanNumberSource::RecordingDefaults,
        Some(default),
        ScanNumberOrigin::Default,
    )?;
    let marks = closest.map_or(default, |closest| {
        unsigned(closest.saturating_add(MARGIN_MILLI))
            .max(default)
            .min(MOST_MILLI)
    });
    numbers.take_labelled(
        ScanNumber::PageMarkThresholdMilli,
        ScanNumberSource::PageMarks,
        Some(marks),
        ScanNumberOrigin::Derived,
    )?;
    Ok(numbers.taken)
}

// ---- Generation -----------------------------------------------------------------------------

/// #500 SEEK-REC: the `scan` member of a paged choice's operation, every member the declaration
/// requires (`contracts/selection-graph.md`, "Declaration"; "A scan that seeks its page"): the
/// advance a tap in the forward control's box, its reverse a tap in the back control's, with the
/// page order's checks (each page's mark, page 0 first), its page step and, once the pages' names
/// are read, its `seek` (the variable, the names each page showed); the reposition the same taps;
/// the settle, the track and the bounds of its numbers; the start check page 0's mark and the end
/// check the last page's. No `early_stop`, no `on_empty`.
pub(super) fn add_member(
    declared: &mut Value,
    plan: &Plan,
    step: &PlanStep,
    spec: &SelectSpec,
    state: &SelectScanState,
) -> LabResult<()> {
    let (rows, scan) = rows_and_scan(spec)?;
    let pages = state.pages.as_ref().ok_or_else(|| {
        invalid(
            "validation_failed",
            "a paged choice's scan holds no page controls",
        )
    })?;
    let number = |name: ScanNumber| state.number(name);
    let checks = (0..page_count(state))
        .map(|page| target_id(plan, step, &page_part(page)))
        .collect::<Vec<_>>();
    let (Some(start), Some(end)) = (checks.first().cloned(), checks.last().cloned()) else {
        return Err(invalid("validation_failed", "a paged choice shows no page"));
    };
    let mut order = json!({"checks": checks, "page_step_px": number(ScanNumber::PageStepPx)});
    if !pages.members.is_empty() {
        order["seek"] = json!({"variable": spec.wanted.name, "members": pages.members});
    }
    let member = json!({
        "identity_feature": SELECT_FEATURE,
        "axis": match state.axis {
            FoldAxis::Vertical => "vertical",
            FoldAxis::Horizontal => "horizontal",
        },
        "advance": {
            "kind": "rect",
            "rect": rect_json(pages.forward),
            "back_rect": rect_json(pages.back),
            "page_order": order
        },
        "reposition": {
            "kind": "rect",
            "rect": rect_json(pages.forward),
            "back_rect": rect_json(pages.back),
            "max_content_step_px": number(ScanNumber::RepositionMaxContentStepPx)
        },
        "settle": {
            "interval_ms": number(ScanNumber::SettleIntervalMs),
            "timeout_ms": number(ScanNumber::SettleTimeoutMs)
        },
        "track": {
            "area": rect_json(scan.list),
            "edge_margin_px": number(ScanNumber::EdgeMarginPx),
            "signature": {
                "rect": relative(rows, rows.row),
                "columns": number(ScanNumber::SignatureColumns),
                "rows": number(ScanNumber::SignatureRows)
            },
            "signature_max_distance_milli": number(ScanNumber::SignatureMaxDistanceMilli),
            "position_tolerance_px": number(ScanNumber::PositionTolerancePx),
            "min_overlap_instances": number(ScanNumber::MinOverlapInstances),
            "spacing": {
                "max_axis_gap_px": number(ScanNumber::SpacingMaxAxisGapPx),
                "columns": number(ScanNumber::SpacingColumns),
                "max_trailing_gap_px": number(ScanNumber::SpacingMaxTrailingGapPx),
                "max_cross_lead_px": number(ScanNumber::SpacingMaxCrossLeadPx),
                "max_cross_gap_px": number(ScanNumber::SpacingMaxCrossGapPx)
            }
        },
        "start": {"check": start, "rewind": true},
        "end": {"check": end},
        "bounds": {
            "max_viewports": number(ScanNumber::MaxViewports),
            "max_reposition_viewports": number(ScanNumber::MaxRepositionViewports),
            "max_ms": number(ScanNumber::MaxMs)
        }
    });
    declared
        .as_object_mut()
        .ok_or_else(|| invalid("validation_failed", "a select's declaration is no object"))?
        .insert("scan".to_owned(), member);
    Ok(())
}

/// #500 SEEK-REC: the template targets of a paged choice: the row's anchor, searched in the list,
/// at the anchor's threshold; every page's mark, searched at the request's `start`, unmoved, at the
/// page marks' threshold, so that it passes only on its own page.
pub(super) fn template_targets(
    plan: &Plan,
    step: &PlanStep,
    spec: &SelectSpec,
    state: &SelectScanState,
) -> LabResult<Vec<Value>> {
    let (_, scan) = rows_and_scan(spec)?;
    let template = |part: &str, region: RecordRect, threshold: ScanNumber| {
        json!({
            "id": target_id(plan, step, part),
            "template": asset_of(plan, step, part),
            "region": region_json(region),
            "threshold": fraction(state.number(threshold)),
            "provenance": {
                "source": "lab_record",
                "record_id": plan.record_id,
                "step": step.number,
                "record_index": step.step.index,
                "select": part
            }
        })
    };
    let mut targets = vec![template(
        ANCHOR,
        scan.list,
        ScanNumber::AnchorThresholdMilli,
    )];
    for page in 0..page_count(state) {
        targets.push(template(
            &page_part(page),
            scan.start,
            ScanNumber::PageMarkThresholdMilli,
        ));
    }
    Ok(targets)
}

/// #500 SEEK-REC: the templates of a paged choice cut from its screens in `cache`: the anchor from
/// the first screen, each page's mark from that page's first screen, at the request's `start`.
pub(super) fn crops(
    plan: &Plan,
    step: &PlanStep,
    spec: &SelectSpec,
    state: &SelectScanState,
    cache: &FrameCache,
) -> LabResult<Vec<(String, Vec<u8>)>> {
    let (rows, scan) = rows_and_scan(spec)?;
    let shown = page_screens(&state.screens);
    let first = shown
        .first()
        .ok_or_else(|| invalid("validation_failed", "a paged choice has no screen"))?;
    let mut crops = vec![(
        target_id(plan, step, ANCHOR),
        crop_png(loaded_of(cache, &first.frame)?, rows.anchor)?,
    )];
    for (page, screen) in shown.iter().enumerate() {
        let part = page_part(u32::try_from(page).unwrap_or(u32::MAX));
        crops.push((
            target_id(plan, step, &part),
            crop_png(loaded_of(cache, &screen.frame)?, scan.start)?,
        ));
    }
    Ok(crops)
}

// ---- The screens ----------------------------------------------------------------------------

/// The screens of the demonstration of the fold `fold` of taps on page controls of the press step
/// `press`, in order: the first screen (the first tap's screen before it, page 0), then the screen
/// after each tap, forward (the next page) or back (the page before), each with its page and the
/// regions taken from it (the list on every one; the row, its anchor, its name, its click box and
/// the page's mark on the first; the page's mark on each screen after a forward tap).
fn page_screens_of(
    recording: &LabRecording,
    press: &RecordingStep,
    fold: &StepScanFold,
    rows: SelectRowsSpec,
) -> LabResult<Vec<ScanScreen>> {
    let index = press.index;
    let first = step_ref(recording, fold.first).ok_or_else(|| screen_missing(index, None))?;
    let first_id = press_frame(first)
        .or_else(|| live_primary(first).map(|frame| frame.frame_id.clone()))
        .ok_or_else(|| screen_missing(index, None))?;
    let mut regions = vec![
        ScanRegion::List,
        ScanRegion::Row,
        ScanRegion::Anchor,
        ScanRegion::Name,
    ];
    if rows.click.is_some() {
        regions.push(ScanRegion::Click);
    }
    regions.push(ScanRegion::PageMark);
    let mut screens = vec![ScanScreen {
        frame: frame_of(recording, index, &first_id)?,
        step: fold.first,
        role: ScanScreenRole::First,
        regions,
        names: Vec::new(),
        content_offset_px: None,
        page: Some(0),
    }];
    let mut page = 0_u32;
    for moved in &fold.moves {
        let tap = step_ref(recording, moved.step).ok_or_else(|| screen_missing(index, None))?;
        let after = tap
            .click
            .as_ref()
            .and_then(|click| click.execution.as_ref())
            .and_then(|execution| execution.after_frame.clone())
            .ok_or_else(|| screen_missing(index, None))?;
        let (role, regions) = match moved.direction {
            FoldDirection::Forward => {
                page = page.saturating_add(1);
                (
                    ScanScreenRole::Forward,
                    vec![ScanRegion::List, ScanRegion::PageMark],
                )
            }
            FoldDirection::Back => {
                page = page.saturating_sub(1);
                (ScanScreenRole::Back, vec![ScanRegion::List])
            }
        };
        screens.push(ScanScreen {
            frame: frame_of(recording, index, &after)?,
            step: moved.step,
            role,
            regions,
            names: Vec::new(),
            content_offset_px: None,
            page: Some(page),
        });
    }
    Ok(screens)
}

/// What one page's screen, or one run of the offline entry to it, read against `expected`, the
/// page's names: `{missing, other}`, the names of the page it did not read and the names it read
/// that are not the page's, each in order; `None` when it read exactly the page's names.
fn member_difference<'a>(
    expected: &[String],
    read: impl IntoIterator<Item = &'a str>,
) -> Option<Value> {
    let read = read.into_iter().collect::<BTreeSet<_>>();
    let missing = expected
        .iter()
        .filter(|name| !read.contains(name.as_str()))
        .collect::<Vec<_>>();
    let other = read
        .iter()
        .filter(|name| !expected.iter().any(|known| known.as_str() == **name))
        .collect::<Vec<_>>();
    (!missing.is_empty() || !other.is_empty()).then(|| json!({"missing": missing, "other": other}))
}

/// The names each page shows, page 0 first: the names read on its first screen, each once; a name
/// read on two pages (`seek_name_on_two_pages`), a name of the select read on no page
/// (`seek_name_on_no_page`) and a screen after a tap back that does not read exactly its page's
/// names (`seek_member_unread`) are refused.
fn page_members(spec: &SelectSpec, screens: &[ScanScreen]) -> Result<Vec<Vec<String>>, Refusals> {
    let mut members: Vec<Vec<String>> = Vec::new();
    let mut on_page = BTreeMap::new();
    let mut refusals = Vec::new();
    for (page, screen) in page_screens(screens).into_iter().enumerate() {
        let page = u32::try_from(page).unwrap_or(u32::MAX);
        let mut names = Vec::new();
        for name in &screen.names {
            if names.contains(name) {
                continue;
            }
            if let Some(other) = on_page.get(name.as_str()) {
                refusals.push((
                    NAME_ON_TWO_PAGES,
                    json!({"name": name, "pages": [other, page],
                           "frame_id": screen.frame.frame_id}),
                ));
                continue;
            }
            on_page.insert(name.as_str(), page);
            names.push(name.clone());
        }
        members.push(names);
    }
    let missing = spec
        .names
        .iter()
        .map(|name| name.id.as_str())
        .filter(|id| !on_page.contains_key(id))
        .collect::<Vec<_>>();
    if !missing.is_empty() {
        refusals.push((
            NAME_ON_NO_PAGE,
            json!({"names": missing, "hint": NO_PAGE_HINT}),
        ));
    }
    for screen in screens
        .iter()
        .filter(|screen| screen.role == ScanScreenRole::Back)
    {
        let page = screen.page.unwrap_or_default();
        let expected = usize::try_from(page)
            .ok()
            .and_then(|page| members.get(page));
        if let Some(expected) = expected
            && let Some(mut detail) =
                member_difference(expected, screen.names.iter().map(String::as_str))
        {
            detail["frame_id"] = json!(screen.frame.frame_id);
            detail["page"] = json!(page);
            refusals.push((MEMBER_UNREAD, detail));
        }
    }
    if refusals.is_empty() {
        Ok(members)
    } else {
        Err(refusals)
    }
}

/// How the pages' marks of the probe `admitted` (`count` pages) score on every screen of
/// `screens`, by the probe's own evaluator: the highest score of a page's mark on a screen of
/// another page and the lowest on a screen of its own page; a mark that cannot be evaluated on a
/// screen is `self_test_error`.
fn page_marks(
    admitted: &Admitted,
    screens: &[ScanScreen],
    count: u32,
    cache: &FrameCache,
    ocr: &LabOcr,
) -> LabResult<Result<ScanPageMarks, Refusals>> {
    let bundle = evaluator_bundle(&admitted.entries, ocr)?;
    let loaded_bundle = bundle.loaded_bundle();
    let evaluator = loaded_bundle.evaluator().ok_or_else(|| {
        invalid(
            "validation_failed",
            "the probe package gives no recognition evaluator",
        )
    })?;
    let first = admitted
        .plan
        .steps
        .first()
        .ok_or_else(|| invalid("validation_failed", "the probe package has no step"))?;
    let mut closest: Option<ScanMarkScore> = None;
    let mut own: Option<ScanMarkScore> = None;
    let mut refusals = Vec::new();
    for screen in screens {
        let Some(page) = screen.page else {
            continue;
        };
        let loaded = loaded_of(cache, &screen.frame)?;
        for mark in 0..count {
            let target = target_id(&admitted.plan, first, &page_part(mark));
            let score = match evaluator.evaluate_target(&loaded.scene, &target) {
                Ok(evaluation) => evaluation.template.map(|template| milli(template.score)),
                Err(error) => {
                    refusals.push((
                        SELF_TEST_ERROR,
                        json!({"frame_id": screen.frame.frame_id, "target": target,
                               "error": error.to_string()}),
                    ));
                    continue;
                }
            };
            let Some(score_milli) = score else {
                refusals.push((
                    SELF_TEST_ERROR,
                    json!({"frame_id": screen.frame.frame_id, "target": target,
                           "error": "the page's mark gives no template score"}),
                ));
                continue;
            };
            let scored = ScanMarkScore {
                mark,
                screen: page,
                frame_id: screen.frame.frame_id.clone(),
                score_milli,
            };
            if mark == page {
                if own
                    .as_ref()
                    .is_none_or(|lowest| score_milli < lowest.score_milli)
                {
                    own = Some(scored);
                }
            } else if closest
                .as_ref()
                .is_none_or(|highest| score_milli > highest.score_milli)
            {
                closest = Some(scored);
            }
        }
    }
    Ok(if refusals.is_empty() {
        Ok(ScanPageMarks { closest, own })
    } else {
        Err(refusals)
    })
}

/// The refusal of the pages' marks `marks` at the page marks' threshold of `state` (`T`), with the
/// margin `M`: `seek_page_marks_alike`, the two pages named, when another page's mark scores above
/// `T − M` on a screen, or no threshold lies `M` above it and `M` below the lowest score of a page's
/// own mark; else `seek_page_mark_unmatched`, the page and its screen named, when a page's own mark
/// scores below `T + M` on a screen of its page; `None` when neither holds.
fn marks_refusal(marks: &ScanPageMarks, state: &SelectScanState) -> Option<(&'static str, Value)> {
    let threshold = i64::try_from(state.number(ScanNumber::PageMarkThresholdMilli)).unwrap_or(0);
    let own = marks.own.as_ref();
    if let Some(closest) = &marks.closest {
        let alike = closest.score_milli + MARGIN_MILLI > threshold
            || own.is_some_and(|own| closest.score_milli + 2 * MARGIN_MILLI > own.score_milli);
        if alike {
            let mut pages = [closest.mark, closest.screen];
            pages.sort_unstable();
            return Some((
                PAGE_MARKS_ALIKE,
                json!({"pages": pages, "frame_id": closest.frame_id,
                       "score_milli": closest.score_milli,
                       "own_score_milli": own.map(|own| own.score_milli),
                       "threshold_milli": threshold, "margin_milli": MARGIN_MILLI,
                       "hint": ALIKE_HINT}),
            ));
        }
    }
    if let Some(own) = own
        && own.score_milli < threshold + MARGIN_MILLI
    {
        return Some((
            PAGE_MARK_UNMATCHED,
            json!({"page": own.screen, "frame_id": own.frame_id, "score_milli": own.score_milli,
                   "threshold_milli": threshold, "margin_milli": MARGIN_MILLI}),
        ));
    }
    None
}

// ---- The kernel's offline entry -------------------------------------------------------------

/// The kernel's offline entry (`dry_run_scan_decide`, called, never copied) of the select
/// `operation` of `prepared` over the screens `shown`, each fed twice as a run captures it (the
/// frame dispatched and its settle, then each page turned to and its settle), with the package's
/// variable `variable` given the one key `value` as a rule hands it, an empty fact snapshot at
/// `now_unix_ms`, and the step's sealed policy. A failure of the run is its outcome, with the
/// kernel's code and detail.
fn seek_run(
    prepared: &PreparedContainedTask,
    operation: &str,
    (variable, value): (&str, &str),
    shown: &[&LoadedFrame],
    now_unix_ms: u64,
) -> LabResult<Result<ScanDryRunDecided, Value>> {
    let mut frames = Vec::with_capacity(shown.len() * 2);
    for loaded in shown {
        frames.push(owned_frame(loaded)?);
        frames.push(owned_frame(loaded)?);
    }
    let snapshot = InstanceFactSnapshot {
        snapshot_id: "lab.record.select".to_owned(),
        ledger_position: 0,
        context: InstanceFactContext {
            instance_id: PROBE_INSTANCE.to_owned(),
            server_id: String::new(),
            game_id: String::new(),
        },
        records: Vec::new(),
    };
    let values = prepared
        .given_variable_values(&[(variable.to_owned(), json!([value]))])
        .map_err(|refusal| {
            invalid(
                "validation_failed",
                format!(
                    "the paged choice's variable '{variable}' takes no value ['{value}']: \
                     {refusal:?}"
                ),
            )
        })?;
    let parameters = prepared.default_run_parameters().with_variables(values);
    Ok(dry_run_scan_decide(
        prepared,
        operation,
        frames,
        (&snapshot, now_unix_ms),
        &parameters,
        None,
    )
    .map_err(|error| kernel_failure(&error)))
}

/// The refusals of the offline entry's run `decided` to the page `page`, given `name`, the page's
/// names `members`: its coverage not stopped early on that page (`scan_coverage_incomplete`),
/// positions it could not read (`scan_position_unread`), a decision other than `name`
/// (`scan_decision_mismatch`), and names it read other than exactly the page's
/// (`seek_member_unread`); with the run as the select keeps it.
fn judge_run(
    page: u32,
    name: &str,
    members: &[String],
    decided: &ScanDryRunDecided,
) -> LabResult<(ScanSeekRun, Refusals)> {
    let run = offline_of(decided)?;
    let mut refusals = Vec::new();
    if run.coverage != ScanCoverageState::EarlyStopped {
        refusals.push((
            COVERAGE_INCOMPLETE,
            json!({"page": page, "coverage": run.coverage}),
        ));
    }
    if !run.unknown.is_empty() {
        refusals.push((
            POSITION_UNREAD,
            json!({"page": page, "positions": run.unknown}),
        ));
    }
    let chose =
        matches!(&run.decision, ScanDecision::Selected { name: chosen, .. } if chosen == name);
    if !chose {
        refusals.push((
            DECISION_MISMATCH,
            json!({"page": page, "pressed": name, "decision": run.decision.clone()}),
        ));
    }
    let read = decided
        .scan
        .members
        .iter()
        .map(|member| member.identity.as_str())
        .chain(decided.scan.gated_out.iter().map(String::as_str))
        .chain(
            decided
                .scan
                .unknown
                .iter()
                .filter_map(|unknown| unknown.identity.as_deref()),
        );
    if let Some(mut detail) = member_difference(members, read) {
        detail["page"] = json!(page);
        refusals.push((MEMBER_UNREAD, detail));
    }
    Ok((
        ScanSeekRun {
            page,
            name: name.to_owned(),
            flips: decided.scan.rewind_viewports,
            coverage: run.coverage,
            decision: run.decision,
        },
        refusals,
    ))
}

/// What the offline entry's runs of a paged choice give: the run to each page, the run along the
/// demonstrated way to the pressed page as the select's outcome, and every refusal of them.
struct Runs {
    runs: Vec<ScanSeekRun>,
    pressed: Option<ScanSelfTestOutcome>,
    refusals: Refusals,
}

/// #500 SEEK-REC: the kernel's offline entry over a paged choice's screens (one judgement, the
/// mark-time self-test's and the self-check `selects`'): for each page, from the first page over
/// the screens after the forward taps up to it, the first of its names as the rule's value; then
/// along the demonstrated way, from the last page back over the screens after the taps back, the
/// pressed name. Each run is judged by [`judge_run`]; its refusals carry the page or the pressed
/// name and the frames it read.
fn seek_runs(
    (prepared, operation): (&PreparedContainedTask, &str),
    (spec, state): (&SelectSpec, &SelectScanState),
    cache: &FrameCache,
    instant: u64,
) -> LabResult<Runs> {
    let members = state
        .pages
        .as_ref()
        .map(|pages| pages.members.as_slice())
        .unwrap_or_default();
    let variable = spec.wanted.name.as_str();
    let forward = page_screens(&state.screens);
    let ids_of = |shown: &[&ScanScreen]| {
        shown
            .iter()
            .map(|screen| screen.frame.frame_id.clone())
            .collect::<Vec<_>>()
    };
    let loaded_of_all = |shown: &[&ScanScreen]| {
        shown
            .iter()
            .map(|screen| loaded_of(cache, &screen.frame))
            .collect::<LabResult<Vec<_>>>()
    };
    let mut runs = Vec::with_capacity(members.len());
    let mut refusals: Refusals = Vec::new();
    for (index, names) in members.iter().enumerate() {
        let page = u32::try_from(index).unwrap_or(u32::MAX);
        let Some(shown) = forward.get(..=index) else {
            refusals.push((
                SELF_TEST_ERROR,
                json!({"page": page, "error": "the demonstration holds no screen of the page"}),
            ));
            continue;
        };
        let ids = ids_of(shown);
        // A page that shows no name has no run to it (the mark-time self-test refuses it first).
        let Some(name) = names.first() else {
            refusals.push((ROWS_NOT_FOUND, json!({"page": page, "frames": ids})));
            continue;
        };
        match seek_run(
            prepared,
            operation,
            (variable, name.as_str()),
            &loaded_of_all(shown)?,
            instant,
        )? {
            Err(failure) => refusals.push((
                SELF_TEST_ERROR,
                json!({"page": page, "frames": ids, "failure": failure}),
            )),
            Ok(decided) => {
                let (run, judged) = judge_run(page, name, names, &decided)?;
                for (reason, mut detail) in judged {
                    detail["frames"] = json!(ids);
                    refusals.push((reason, detail));
                }
                runs.push(run);
            }
        }
    }
    let way = pressed_way(state);
    let ids = ids_of(&way);
    let pressed_page = way
        .last()
        .and_then(|screen| screen.page)
        .unwrap_or_default();
    let page_names = usize::try_from(pressed_page)
        .ok()
        .and_then(|page| members.get(page))
        .map(Vec::as_slice)
        .unwrap_or_default();
    let pressed = spec.pressed_name();
    let mut outcome = None;
    match seek_run(
        prepared,
        operation,
        (variable, pressed),
        &loaded_of_all(&way)?,
        instant,
    )? {
        Err(failure) => refusals.push((
            SELF_TEST_ERROR,
            json!({"pressed": pressed, "frames": ids, "failure": failure}),
        )),
        Ok(decided) => {
            let (run, judged) = judge_run(pressed_page, pressed, page_names, &decided)?;
            for (reason, mut detail) in judged {
                detail["frames"] = json!(ids);
                refusals.push((reason, detail));
            }
            outcome = Some(ScanSelfTestOutcome {
                coverage: run.coverage,
                positions: decided.scan.positions,
                pressed: run.decision,
                steps: Vec::new(),
                absent: None,
            });
        }
    }
    Ok(Runs {
        runs,
        pressed: outcome,
        refusals,
    })
}

// ---- The self-test at mark time -------------------------------------------------------------

/// #500 SEEK-REC: the self-test of a paged choice at mark time, after the rules a scrolling select
/// shares with it (`scan::check_scan_select`: the fold, and every region inside the frame, the row
/// inside the list, the anchor, the name region and the click box inside the row): an OCR model
/// reads the names (`lab_ocr_unavailable`); the numbers ([`numbers`]). On a probe that seeks no page
/// yet (`kernel_refused` otherwise): every screen read by the kernel's dry run of the step, each
/// row its anchor finds in the list reading a known name, and every page showing rows
/// (`select_name_unread`, `self_test_error`, `scan_rows_not_found`); every page's mark scored on
/// every screen; each page's names ([`page_members`]: `seek_name_on_two_pages`,
/// `seek_name_on_no_page`, `seek_member_unread`); the pages' marks told apart at their threshold
/// ([`marks_refusal`]: `seek_page_marks_alike`, `seek_page_mark_unmatched`). Then, on the probe
/// that seeks its page: on the step's own live frames the pressed name selecting a row whose click
/// box holds the press, as a scrolling select's (`select_pressed_absent`, `select_press_mismatch`,
/// `select_check_failed`), and the offline entry's runs ([`seek_runs`]).
pub(super) fn check(
    recording: &LabRecording,
    probe: SelectProbe,
    frames: &[SelectFrame<'_>],
    ocr: &LabOcr,
    (mut current, fold, pages): (StepSelect, &StepScanFold, FoldPages),
) -> LabResult<SelectChecked> {
    let index = probe.step.index;
    let spec = current.declaration.clone();
    let (rows, _) = rows_and_scan(&spec)?;
    let mut screens = page_screens_of(recording, &probe.step, fold, rows)?;
    if ocr.ocr_provider().is_none() {
        return Err(ocr.unavailable_error(None).unwrap_or_else(|| {
            blocked(
                LabCode::LabOcrUnavailable.as_str(),
                format!(
                    "the paged choice of step {index} reads the names of its pages' rows with the \
                     OCR model"
                ),
            )
        }));
    }
    let mut cache = FrameCache::new();
    for screen in &screens {
        if !cache.contains_key(&screen.frame.sha256) {
            cache.insert(
                screen.frame.sha256.clone(),
                read_stored_frame(&screen.frame)?,
            );
        }
    }
    // #482 S1: the checks' colours and digests measured on the list's first screen.
    if !spec.checks.is_empty() {
        let first = screens.first().ok_or_else(|| screen_missing(index, None))?;
        current.measured =
            crate::recording::checks::measure(&spec, loaded_of(&cache, &first.frame)?)?;
    }
    let mut taps = Vec::with_capacity(fold.moves.len());
    for moved in &fold.moves {
        let tap = step_ref(recording, moved.step).ok_or_else(|| screen_missing(index, None))?;
        taps.push((tap, moved.direction));
    }
    // The first forward tap's point, the demonstration's advance, kept as a scrolling select keeps
    // its first swipe's two points.
    let point = taps
        .iter()
        .find(|(_, direction)| *direction == FoldDirection::Forward)
        .and_then(|(tap, _)| tap.click.as_ref())
        .and_then(|click| click.execution.as_ref())
        .map(|execution| execution.point)
        .ok_or_else(|| screen_missing(index, None))?;
    let count = u32::try_from(page_screens(&screens).len()).unwrap_or(u32::MAX);
    let default = default_threshold(recording);
    let mut state = SelectScanState {
        axis: fold.axis,
        advance_from: point,
        advance_to: point,
        screens: screens.clone(),
        numbers: numbers(
            index,
            &spec,
            (fold.axis, count),
            &taps,
            None,
            (default, None),
        )?,
        outcome: None,
        pages: Some(ScanPages {
            forward: pages.forward,
            back: pages.back,
            members: Vec::new(),
            marks: None,
            runs: Vec::new(),
        }),
    };
    let instant = recording.record_started_at_unix_ms;
    let mut rejections = Vec::new();
    let reject = |rejections: &mut Vec<MarkRejection>, reason: &str, detail: Value| {
        rejections.push(MarkRejection::new(SELECT_REJECTION_ID, reason, detail));
    };

    // Every screen read by the kernel's dry run of the step, on a probe that seeks no page yet.
    let reading = admitted_probe(
        recording,
        &with_scan(&probe.step, &current, &state),
        probe.marks.clone(),
        &probe.crops,
        &cache,
        ocr,
    )?;
    let mut read_rows = Vec::with_capacity(screens.len());
    for screen in &mut screens {
        let frame_id = screen.frame.frame_id.clone();
        let loaded = loaded_of(&cache, &screen.frame)?;
        let decided = match decide(
            &reading.prepared,
            &reading.operation,
            &loaded.frame,
            None,
            &[],
            instant,
        )? {
            Ok(decided) => decided,
            Err(failure) => {
                reject(
                    &mut rejections,
                    SELF_TEST_ERROR,
                    json!({"frame_id": frame_id, "failure": failure}),
                );
                continue;
            }
        };
        for (instance, cause) in unread_rows(&decided) {
            reject(
                &mut rejections,
                NAME_UNREAD,
                decided.with_blocks(
                    json!({"frame_id": frame_id, "row": instance, "cause": cause}),
                    instance,
                ),
            );
        }
        let actionable = decided
            .instances
            .iter()
            .filter(|instance| instance.actionable)
            .map(|instance| instance.rect)
            .collect::<Vec<_>>();
        if actionable.is_empty() {
            reject(
                &mut rejections,
                ROWS_NOT_FOUND,
                json!({"frame_id": frame_id, "page": screen.page}),
            );
        }
        screen.names = names_read(&decided, fold.axis);
        // A paged choice measures no spacing on its screens (its spacing is its list's extents).
        read_rows.push(ScreenRows {
            role: screen.role,
            anchors: decided.instances.len(),
            rows: actionable,
            tracked: Vec::new(),
        });
    }
    let marks = match page_marks(&reading, &screens, count, &cache, ocr)? {
        Ok(marks) => Some(marks),
        Err(refusals) => {
            for (reason, detail) in refusals {
                reject(&mut rejections, reason, detail);
            }
            None
        }
    };
    if !rejections.is_empty() {
        return Ok(SelectChecked {
            select: current,
            click_rect: None,
            rejections,
        });
    }
    let members = match page_members(&spec, &screens) {
        Ok(members) => members,
        Err(refusals) => {
            for (reason, detail) in refusals {
                reject(&mut rejections, reason, detail);
            }
            return Ok(SelectChecked {
                select: current,
                click_rect: None,
                rejections,
            });
        }
    };
    state.screens.clone_from(&screens);
    let closest = marks
        .as_ref()
        .and_then(|marks| marks.closest.as_ref())
        .map(|closest| closest.score_milli);
    state.numbers = numbers(
        index,
        &spec,
        (fold.axis, count),
        &taps,
        Some(read_rows.as_slice()),
        (default, closest),
    )?;
    if let Some(marks) = &marks
        && let Some((reason, detail)) = marks_refusal(marks, &state)
    {
        reject(&mut rejections, reason, detail);
        return Ok(SelectChecked {
            select: current,
            click_rect: None,
            rejections,
        });
    }
    if let Some(kept) = state.pages.as_mut() {
        kept.members = members;
        kept.marks = marks;
    }

    // The pressed name on the step's own live frames, on the probe that seeks its page.
    let checked = admitted_probe(
        recording,
        &with_scan(&probe.step, &current, &state),
        probe.marks.clone(),
        &probe.crops,
        &cache,
        ocr,
    )?;
    let first = checked
        .plan
        .steps
        .first()
        .ok_or_else(|| invalid("validation_failed", "the probe package has no step"))?;
    let pressed_document = (!spec.keeps_pressed_alone())
        .then(|| select_policy_document(&checked.plan, first, &spec, spec.pressed_name()));
    let unchecked = bare_document(&checked.plan, first, &spec);
    let executed = probe
        .step
        .click
        .as_ref()
        .filter(|click| click.executed())
        .and_then(|click| click.execution.as_ref())
        .map(|execution| execution.point);
    let mut decisions = Vec::new();
    let mut click_rect = None;
    for frame in frames {
        let judged = judge_live_frame(
            (&checked.prepared, checked.operation.as_str()),
            (
                index,
                frame.entry.frame_id.as_str(),
                &frame.loaded.frame,
                frame.entry.role == "primary",
            ),
            &spec,
            (pressed_document.as_ref(), unchecked.as_ref(), executed),
            instant,
        )?;
        match judged {
            Err(refusals) => {
                for (reason, detail) in refusals {
                    reject(&mut rejections, reason, detail);
                }
            }
            Ok(live) => {
                if let Some(rect) = live.click_rect {
                    click_rect = Some(rect);
                }
                decisions.push(live.decision);
            }
        }
    }

    // The kernel's offline entry to each page, and along the demonstrated way to the pressed one.
    if rejections.is_empty() {
        let judged = seek_runs(
            (&checked.prepared, checked.operation.as_str()),
            (&spec, &state),
            &cache,
            instant,
        )?;
        for (reason, detail) in judged.refusals {
            reject(&mut rejections, reason, detail);
        }
        if let Some(kept) = state.pages.as_mut() {
            kept.runs = judged.runs;
        }
        state.outcome = judged.pressed;
    }
    if rejections.is_empty() && click_rect.is_none() {
        return Err(invalid(
            "validation_failed",
            format!("step {index} has no live primary frame for its select"),
        ));
    }
    Ok(SelectChecked {
        select: StepSelect {
            self_test: SelectSelfTest {
                status: SelfTestStatus::Passed,
                reason: None,
                frames: decisions,
            },
            scan: Some(state),
            ..current
        },
        click_rect,
        rejections,
    })
}

// ---- The self-checks of `record stop` -------------------------------------------------------

/// #500 SEEK-REC, self-check item 8 for a paged choice: its live frames as a scrolling select's
/// ([`live_checks`]); on every screen of the demonstration the step's page the one page of the
/// package that passes (`self_test_error`), every row reading a known name (`select_name_unread`)
/// and the screen reading exactly its page's names (`seek_member_unread`); and the offline entry's
/// runs ([`seek_runs`]). Each failure is `record_step_self_mismatch` with its `reason`, met by
/// `failures`; the step's entry (`item`) gains `frames` and `scan {screens, coverage, positions,
/// pressed, seeks}`; a public recording's provenance records the coverage and the pressed name's
/// decision without its position, as a scrolling select's ([`ScanRecord`]).
pub(super) fn checks(
    prepared: &PreparedContainedTask,
    plan: &Plan,
    (step, select, state): (&PlanStep, &StepSelect, &SelectScanState),
    cache: &FrameCache,
    failures: &mut Failures,
    item: &mut Value,
) -> LabResult<ScanRecord> {
    let spec = &select.declaration;
    let operation = plan.operation_id(step);
    let instant = plan.generated_at_unix_ms;
    let on = |frames: &[String]| Locus {
        page: step.page.clone(),
        ..Locus::on_step(step).with_frames(frames)
    };
    let decisions = live_checks(prepared, plan, (step, spec), cache, failures)?;
    item["frames"] = json!(decisions);
    let members = state
        .pages
        .as_ref()
        .map(|pages| pages.members.as_slice())
        .unwrap_or_default();
    let mut screens = Vec::with_capacity(state.screens.len());
    for screen in &state.screens {
        let ids = std::slice::from_ref(&screen.frame.frame_id);
        let frame_id = Some(screen.frame.frame_id.as_str());
        let loaded = loaded_of(cache, &screen.frame)?;
        match decide(prepared, &operation, &loaded.frame, None, &[], instant)? {
            Err(failure) => failures.fail(
                on(ids),
                mismatch(step, frame_id, SELF_TEST_ERROR, json!({"failure": failure})),
            )?,
            Ok(decided) => {
                for (row, cause) in unread_rows(&decided) {
                    failures.fail(
                        on(ids).with_target(&target_id(plan, step, NAME)),
                        mismatch(
                            step,
                            frame_id,
                            NAME_UNREAD,
                            decided.with_blocks(json!({"row": row, "cause": cause}), row),
                        ),
                    )?;
                }
                let names = names_read(&decided, state.axis);
                // Each page's screen reads that page's names and no other page's.
                let expected = screen
                    .page
                    .and_then(|page| usize::try_from(page).ok())
                    .and_then(|page| members.get(page));
                if let Some(expected) = expected
                    && let Some(mut detail) =
                        member_difference(expected, names.iter().map(String::as_str))
                {
                    detail["page"] = json!(screen.page);
                    failures.fail(on(ids), mismatch(step, frame_id, MEMBER_UNREAD, detail))?;
                }
                screens.push(json!({
                    "frame_id": screen.frame.frame_id,
                    "step": screen.step,
                    "role": screen.role,
                    "page": screen.page,
                    "names": names
                }));
            }
        }
    }
    let ids = state
        .screens
        .iter()
        .map(|screen| screen.frame.frame_id.clone())
        .collect::<Vec<_>>();
    let first_id = ids.first().map(String::as_str);
    let judged = seek_runs(
        (prepared, operation.as_str()),
        (spec, state),
        cache,
        instant,
    )?;
    for (reason, detail) in judged.refusals {
        failures.fail(on(ids.as_slice()), mismatch(step, first_id, reason, detail))?;
    }
    let mut result = json!({"screens": screens});
    // #463 PRIV-SCAN: what a public recording's provenance records of the scan, built apart.
    let mut kept = json!({});
    if let Some(outcome) = &judged.pressed {
        result["coverage"] = json!(outcome.coverage);
        result["positions"] = json!(outcome.positions);
        result["pressed"] = json!(outcome.pressed);
        kept["coverage"] = json!(coverage_word(outcome.coverage));
        kept["pressed"] = public_decision(&outcome.pressed);
    }
    result["seeks"] = json!(judged.runs);
    item["scan"] = result;
    Ok(ScanRecord {
        frames: public_frames(&decisions),
        scan: kept,
    })
}

/// #500 SEEK-REC, self-check item 3 for a paged choice at step 1: the kernel's offline entry along
/// the demonstrated way to the pressed page with the pressed name as the value a rule hands the
/// variable (it has no default): stopped early there with every position read and the pressed name
/// selected, `{status: "would_select", operation_label, name, position, value, frames}`; anything
/// else is `record_artifact_admission_failed`, met by `failures` (step 1, those screens).
pub(super) fn first_decision(
    prepared: &PreparedContainedTask,
    plan: &Plan,
    (first, select, state): (&PlanStep, &StepSelect, &SelectScanState),
    cache: &FrameCache,
    failures: &mut Failures,
) -> LabResult<FirstDecision> {
    let operation = plan.operation_id(first);
    let spec = &select.declaration;
    let way = pressed_way(state);
    let ids = way
        .iter()
        .map(|screen| screen.frame.frame_id.clone())
        .collect::<Vec<_>>();
    let loaded = way
        .iter()
        .map(|screen| loaded_of(cache, &screen.frame))
        .collect::<LabResult<Vec<_>>>()?;
    let mut refuse = |error: LabError| -> LabResult<FirstDecision> {
        failures.fail(Locus::on_step(first).with_frames(&ids), error)?;
        Ok(FirstDecision {
            value: Value::Null,
            warning: None,
        })
    };
    let pressed = spec.pressed_name();
    let decided = match seek_run(
        prepared,
        &operation,
        (spec.wanted.name.as_str(), pressed),
        &loaded,
        plan.generated_at_unix_ms,
    )? {
        Ok(decided) => decided,
        Err(failure) => {
            return refuse(first_decision_failed(
                "the offline entry of step 1's paged choice fails along the way to its pressed \
                 page"
                    .to_owned(),
                json!({"frames": ids, "failure": failure}),
            ));
        }
    };
    let run = offline_of(&decided)?;
    match &run.decision {
        ScanDecision::Selected { name, position }
            if run.coverage == ScanCoverageState::EarlyStopped && run.unknown.is_empty() =>
        {
            Ok(FirstDecision {
                value: json!({
                    "status": "would_select",
                    "operation_label": operation,
                    "name": name,
                    "position": position,
                    "value": pressed,
                    "frames": ids
                }),
                warning: None,
            })
        }
        other => refuse(first_decision_failed(
            "the paged choice of step 1 selects no row on its pressed page, and the run would \
             fail there"
                .to_owned(),
            json!({"frames": ids, "coverage": run.coverage, "unknown": run.unknown,
                   "decision": other}),
        )),
    }
}
