// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #308 slice SEL-L4b: admission of a select step's `scan` (frozen selector model S0
//! v2.1 §1.7, §1.8, §2.1). A package declares `scan` from this slice on; these static checks
//! refuse a declaration whose numbers cannot hold before any run reads it. Each refusal is a
//! `key=value` detail of `contained_task_select_invalid`.

use super::{
    AxisRect, DeclaredAdvance, DeclaredRect, DeclaredReposition, DeclaredSeek, Moves,
    ScanDeclaration,
};
use actingcommand_contract::{
    CandidateLayoutKind, CandidateRect, PackageVariable, ScanAxis, VARIABLE_FACT_KEY_PREFIX,
    VariableKind, option_off_one_page,
};
use actingcommand_recognition_pack::{
    CandidateLayout, RecognitionEvaluator, RecognitionTarget, UnknownIdentityHandling,
};
use actingcommand_selection_policy::{SelectionPolicy, SortDirection, TieBreakKey};
use std::collections::BTreeSet;

/// The longest `settle.interval_ms` (`contracts/selection-graph.md`: 1..=5000). It shared the
/// capture interval's bound until PERF-B1 moved that one to the configuration; it is unchanged.
const MAX_SETTLE_INTERVAL_MS: u64 = 5_000;

/// The writer's provisional ceiling of both viewport bounds (S0 §2.1, §8).
const MAX_SCAN_VIEWPORTS: u32 = 128;

/// Workflow #482 SC (`contracts/selection-graph.md`, "The window of a step"): what a scan declares
/// that bounds how far one advance may move its list, its declaration's members alone: the axis,
/// the tracking area (`track.area`), one card (the layout's `instance_rect`), the most two
/// neighbouring rows lie apart along the axis (`track.spacing.max_axis_gap_px`), the cards of a row
/// (`track.spacing.columns`), the pairs an alignment needs (`track.min_overlap_instances`) and the
/// position tolerance (`track.position_tolerance_px`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScanOverlapGeometry {
    pub axis: ScanAxis,
    pub area: CandidateRect,
    pub instance: CandidateRect,
    pub max_axis_gap_px: u32,
    pub columns: u32,
    pub min_overlap_instances: u32,
    pub position_tolerance_px: u32,
}

/// Workflow #482 SC: the window of a scan's step ([`overlap_window`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScanOverlapWindow {
    /// The whole rows two neighbouring viewports must share for an alignment to find its pairs:
    /// `ceil(min_overlap_instances / columns)`, at least one.
    pub rows: u32,
    /// `a − e − rows × P` (`a` the area's and `e` the card's extent along the axis, `P` the largest
    /// gap between two rows): the largest move of the list between two neighbouring viewports at
    /// which `rows` whole rows lie inside the tracking area of both, at every phase of the list.
    pub overlap_px: i64,
    /// `overlap_px − t` (`t` the tolerance): the largest step an advance may declare, since an
    /// alignment takes a move up to its largest step plus the tolerance.
    pub max_step_px: i64,
}

/// Workflow #482 SC (`contracts/selection-graph.md`, "The window of a step"): the one window of a
/// scan's step, from its declaration alone ([`ScanOverlapGeometry`]). An alignment pairs the cards
/// that lie whole inside the tracking area on both viewports; a move of the list by `d` leaves an
/// interval `a − e − d` long in which a row must start to lie whole in both, and rows that lie at
/// most `P` apart start `rows` times in every interval `rows × P` long. So a move of at most
/// `overlap_px` always leaves the rows an alignment needs, and a longer one leaves them or not by
/// where the rows happen to lie. Admission does not judge it (it holds the largest step to `b − e`
/// as before); `package check` warns on an advance beyond it, and the Lab's recording takes it as
/// the largest step it writes and the longest swipe and content step it accepts.
pub fn overlap_window(geometry: ScanOverlapGeometry) -> ScanOverlapWindow {
    let area = AxisRect::of(geometry.axis, geometry.area).axis_extent;
    let extent = AxisRect::of(geometry.axis, geometry.instance).axis_extent;
    let rows = geometry
        .min_overlap_instances
        .div_ceil(geometry.columns.max(1))
        .max(1);
    let overlap_px = area - extent - i64::from(rows) * i64::from(geometry.max_axis_gap_px);
    ScanOverlapWindow {
        rows,
        overlap_px,
        max_step_px: overlap_px - i64::from(geometry.position_tolerance_px),
    }
}

/// The largest finger displacement along `axis` a drag between random points of `from` and
/// `to` allows, taken at the rectangles' extremes.
fn finger_displacement(axis: ScanAxis, from: DeclaredRect, to: DeclaredRect) -> i64 {
    let (from, to) = (
        AxisRect::of(axis, from.candidate()),
        AxisRect::of(axis, to.candidate()),
    );
    (from.axis_end() - to.axis)
        .abs()
        .max((to.axis_end() - from.axis).abs())
}

impl ScanDeclaration {
    /// The layout feature whose identity identifies a position.
    pub(in crate::contained_task) fn identity_feature(&self) -> &str {
        &self.identity_feature
    }

    /// The scan's own time limit, which replaces the step timeout (S0 §1.7).
    pub(in crate::contained_task) const fn max_ms(&self) -> u64 {
        self.bounds.max_ms
    }

    /// Workflow #428 S168-4: whether the scan declares `early_stop`, which a list reading refuses:
    /// every position is read.
    pub(in crate::contained_task) const fn declares_early_stop(&self) -> bool {
        self.early_stop.is_some()
    }

    /// Workflow #463 K-c: whether the scan declares `end`, which a list reading requires: it reads
    /// to the end of its list and has no early stop.
    pub(in crate::contained_task) const fn declares_end(&self) -> bool {
        self.end.is_some()
    }

    /// Workflow #482 SC: how far the scan's declared largest step exceeds the window of its step
    /// ([`overlap_window`]) with a card of `instance`, the layout's `instance_rect`, when it does;
    /// `None` when it lies inside it, and for a page flip by page-order evidence, whose pages need
    /// not overlap. `package` revision 42: such a flip's seek that declares a drag within its
    /// sought page is measured by that drag's largest step, whose frames align by overlap. Nothing
    /// of admission reads it.
    pub(in crate::contained_task) fn step_beyond_overlap(
        &self,
        instance: CandidateRect,
    ) -> Option<i64> {
        let declared = match &self.advance {
            DeclaredAdvance::Drag {
                max_content_step_px,
                ..
            } => *max_content_step_px,
            DeclaredAdvance::Rect {
                max_content_step_px: Some(maximum),
                ..
            } => *maximum,
            DeclaredAdvance::Rect { .. } => match self.within_page() {
                Some(DeclaredAdvance::Drag {
                    max_content_step_px,
                    ..
                }) => *max_content_step_px,
                _ => return None,
            },
        };
        let track = self.track;
        let window = overlap_window(ScanOverlapGeometry {
            axis: self.axis,
            area: track.area.candidate(),
            instance,
            max_axis_gap_px: track.spacing.max_axis_gap_px,
            columns: track.spacing.columns,
            min_overlap_instances: track.min_overlap_instances,
            position_tolerance_px: track.position_tolerance_px,
        });
        let beyond = i64::from(declared) - window.max_step_px;
        (beyond > 0).then_some(beyond)
    }

    /// Workflow #500 SEEK: the page a select step's scan seeks by a variable, its `page_order`'s
    /// `seek`.
    fn seek(&self) -> Option<&DeclaredSeek> {
        match &self.advance {
            DeclaredAdvance::Rect {
                page_order: Some(order),
                ..
            } => order.seek.as_ref(),
            DeclaredAdvance::Rect { .. } | DeclaredAdvance::Drag { .. } => None,
        }
    }

    /// `package` revision 42: the drag within the sought page its seek declares, as written.
    fn within_page(&self) -> Option<&DeclaredAdvance> {
        self.seek().and_then(|seek| seek.within_page.as_deref())
    }

    /// Workflow #500 SEEK: whether the scan seeks its page by a variable, which a list reading
    /// refuses: it reads every page.
    pub(in crate::contained_task) fn declares_seek(&self) -> bool {
        self.seek().is_some()
    }

    /// Workflow #500 SEEK: the fact key under which a run reads the variable the scan seeks its
    /// page by (`session.dispatch.parameter.<variable>`), whose rows the step's pinned facts hold
    /// beside the record lists its policy declares; `None` for a scan that does not seek.
    pub(in crate::contained_task) fn seek_fact_key(&self) -> Option<String> {
        self.seek()
            .map(|seek| format!("{VARIABLE_FACT_KEY_PREFIX}{}", seek.variable))
    }

    /// Workflow #500 SEEK (`contracts/selection-graph.md`, "A scan that seeks its page"): the
    /// static checks of a select step's scan that seeks its page, beside those of S0 §2.1
    /// ([`Self::admission_refusal`], which also holds one group of `members` per page check), on
    /// the step's `layout`, the package's declared `variables` and whether the step may end empty
    /// (`ends_empty`: it declares `on_empty`, or it opens a round of a linear loop); the first that
    /// fails, as its detail, or `None`, also for a scan that does not seek. In this order: the step
    /// does not end empty (a scan that reads one page never covers its list); every member is an
    /// entry of the identity feature's dictionary; the variable is one the package declares, of
    /// the type `ordered` with `min_count` and `max_count` 1 (one key a run reads); every option
    /// of it lies on exactly one page (the contract crate's `option_off_one_page`).
    pub(in crate::contained_task) fn seek_refusal(
        &self,
        layout: &CandidateLayout,
        variables: &[PackageVariable],
        ends_empty: bool,
    ) -> Option<String> {
        let seek = self.seek()?;
        let refused = |detail: String| Some(format!("scan seek {detail}"));
        if ends_empty {
            return refused("on_empty=declared".to_owned());
        }
        let entries = layout
            .features
            .iter()
            .find(|feature| feature.name == self.identity_feature)
            .and_then(|feature| feature.identity.as_ref())
            .map(|identity| {
                identity
                    .entries
                    .iter()
                    .map(|entry| entry.id.as_str())
                    .collect::<BTreeSet<_>>()
            })
            .unwrap_or_default();
        if let Some(member) = seek
            .members
            .iter()
            .flatten()
            .find(|member| !entries.contains(member.as_str()))
        {
            return refused(format!("member={member} identity=undeclared"));
        }
        let Some(variable) = variables
            .iter()
            .find(|variable| variable.name == seek.variable)
        else {
            return refused("variable=undeclared".to_owned());
        };
        if !matches!(
            variable.kind,
            VariableKind::Ordered {
                min_count: 1,
                max_count: 1,
                ..
            }
        ) {
            return refused("variable=not_one_ordered_key".to_owned());
        }
        if let Some((option, pages)) = option_off_one_page(variable, &seek.members) {
            return refused(format!("option={option} pages={pages}"));
        }
        None
    }

    /// The static checks of S0 §2.1 on the step's `layout`, `policy` and the evaluator's targets,
    /// in a frame of `frame` (the package's coordinate space) and a task of `task_timeout_ms`;
    /// the first that fails, as its detail, or `None`. Workflow #428 S168-4: a list reading has
    /// no policy, so the policy's own check (its last tie-break key) is not made for it.
    pub(in crate::contained_task) fn admission_refusal(
        &self,
        layout: &CandidateLayout,
        policy: Option<&SelectionPolicy>,
        evaluator: &RecognitionEvaluator,
        frame: (u32, u32),
        task_timeout_ms: u64,
    ) -> Option<String> {
        let refused = |detail: &str| Some(format!("scan {detail}"));
        if layout.kind != CandidateLayoutKind::RepeatedAnchor {
            return refused("layout=not_repeated_anchor");
        }
        // Workflow #404 FS-1: a scan tracks its instances and their signatures at the declared
        // offsets from each match, unscaled, so its anchor may not declare `scales` (a mask
        // changes no geometry and is taken).
        if evaluator.pack().targets.iter().any(|target| {
            matches!(target, RecognitionTarget::Template(template)
                if Some(template.id.as_str()) == layout.anchor.as_deref()
                    && template.scales.is_some())
        }) {
            return refused("anchor=scaled");
        }
        if !layout
            .features
            .iter()
            .any(|feature| feature.name == self.identity_feature && feature.identity.is_some())
        {
            return refused("identity_feature=undeclared");
        }
        if layout.unknown_identity != UnknownIdentityHandling::Reject {
            return refused("unknown_identity=not_reject");
        }
        // S0 §1.8: consensus over more than one frame would need captures after the settle pair.
        if layout.required_frames() > 1 {
            return refused("consensus=multi_frame");
        }
        // The policy's last tie-break key orders equal duplicate rows (S0 §2.1).
        if let Some(policy) = policy
            && !matches!(
                policy.tie_break.last(),
                Some(TieBreakKey::CandidateId {
                    direction: SortDirection::LowestFirst
                })
            )
        {
            return refused("tie_break=last_not_candidate_id_lowest_first");
        }
        if let Err(refusal) = Moves::of(self) {
            return refused(refusal.detail().trim_start_matches("scan "));
        }
        let Some(instance_rect) = layout.instance_rect else {
            return refused("instance_rect=absent");
        };
        let frame_width = i32::try_from(frame.0).unwrap_or(i32::MAX);
        let frame_height = i32::try_from(frame.1).unwrap_or(i32::MAX);
        let signature = self.track.signature;
        if !(1..=8).contains(&signature.columns) || !(1..=8).contains(&signature.rows) {
            return refused("signature=grid_invalid");
        }
        let inside = |inner: CandidateRect, outer: CandidateRect| {
            inner.width > 0
                && inner.height > 0
                && inner.x >= outer.x
                && inner.y >= outer.y
                && i64::from(inner.x) + i64::from(inner.width)
                    <= i64::from(outer.x) + i64::from(outer.width)
                && i64::from(inner.y) + i64::from(inner.height)
                    <= i64::from(outer.y) + i64::from(outer.height)
        };
        let instance = CandidateRect {
            x: instance_rect.x,
            y: instance_rect.y,
            width: instance_rect.width,
            height: instance_rect.height,
        };
        if !inside(signature.rect.candidate(), instance) {
            return refused("signature=outside_instance_rect");
        }
        let settle = self.settle;
        let bounds = self.bounds;
        if !(1..=MAX_SETTLE_INTERVAL_MS).contains(&settle.interval_ms)
            || settle.timeout_ms < settle.interval_ms
            || settle.timeout_ms > bounds.max_ms
        {
            return refused("settle=invalid");
        }
        if !(2..=MAX_SCAN_VIEWPORTS).contains(&bounds.max_viewports)
            || !(1..=MAX_SCAN_VIEWPORTS).contains(&bounds.max_reposition_viewports)
        {
            return refused("bounds=viewports_invalid");
        }
        if bounds.max_ms == 0 || bounds.max_ms > task_timeout_ms {
            return refused("max_ms=outside_task_timeout");
        }
        let track = self.track;
        let spacing = track.spacing;
        if track.min_overlap_instances == 0
            || spacing.columns == 0
            || [
                spacing.max_axis_gap_px,
                spacing.max_trailing_gap_px,
                spacing.max_cross_lead_px,
                spacing.max_cross_gap_px,
            ]
            .contains(&0)
        {
            return refused("track=count_invalid");
        }
        // The tracking area: readable_band ⊆ area ⊆ frame, a margin of at least one tolerance,
        // and a core at least one instance long on the axis.
        let frame_rect = CandidateRect {
            x: 0,
            y: 0,
            width: frame_width,
            height: frame_height,
        };
        let band = layout
            .readable_band
            .map_or(frame_rect, |band| CandidateRect {
                x: band.x,
                y: band.y,
                width: band.width,
                height: band.height,
            });
        let area = track.area.candidate();
        if !inside(area, frame_rect) || !inside(band, area) {
            return refused("track_area=outside");
        }
        let axis = self.axis;
        let extent = AxisRect::of(axis, instance).axis_extent;
        let area_axis = AxisRect::of(axis, area);
        let margin = i64::from(track.edge_margin_px);
        if track.edge_margin_px < track.position_tolerance_px
            || area_axis.axis_extent - 2 * margin < extent
        {
            return refused("track_area=core_too_short");
        }
        // The steps (S0 §2.1 static checks): the finger displacement of a drag at most its
        // declared largest step; an advance step at most b - e and at least 1 px; a reposition
        // step at most b.
        let room = AxisRect::of(axis, band).axis_extent - extent;
        let band_extent = AxisRect::of(axis, band).axis_extent;
        let advance = match &self.advance {
            DeclaredAdvance::Drag {
                from,
                to,
                min_content_step_px,
                max_content_step_px,
                ..
            } => {
                if finger_displacement(axis, *from, *to) > i64::from(*max_content_step_px) {
                    return refused("advance=finger_beyond_max_step");
                }
                Some((*min_content_step_px, *max_content_step_px))
            }
            DeclaredAdvance::Rect {
                min_content_step_px,
                max_content_step_px,
                ..
            } => min_content_step_px.zip(*max_content_step_px),
        };
        if let Some((minimum, maximum)) = advance
            && (minimum == 0 || minimum > maximum || i64::from(maximum) > room)
        {
            return refused("advance=steps_invalid");
        }
        // `package` revision 42: the drag within a sought page (a drag, its pause and brake already
        // judged with the moves): its two rectangles in the frame, its finger displacement at most
        // its largest step, and its steps as a drag advance's, 1 ≤ min ≤ max ≤ b − e, with
        // min ≤ 2t + 1 (t the position tolerance): a page read by the drag has no end check, so its
        // last move onto the foot is often shorter than a step, and only then do the window of no
        // move and the window of a step join (`ScanSession::within_window`, which stays as it is).
        if let Some(DeclaredAdvance::Drag {
            from,
            to,
            min_content_step_px,
            max_content_step_px,
            ..
        }) = self.within_page()
        {
            if !inside(from.candidate(), frame_rect) || !inside(to.candidate(), frame_rect) {
                return refused("seek within_page=outside_frame");
            }
            if finger_displacement(axis, *from, *to) > i64::from(*max_content_step_px) {
                return refused("seek within_page=finger_beyond_max_step");
            }
            if *min_content_step_px == 0
                || min_content_step_px > max_content_step_px
                || i64::from(*max_content_step_px) > room
                || i64::from(*min_content_step_px) > 2 * i64::from(track.position_tolerance_px) + 1
            {
                return refused("seek within_page=steps_invalid");
            }
        }
        let reposition_max = match &self.reposition {
            DeclaredReposition::Drag {
                from,
                to,
                max_content_step_px,
                ..
            } => {
                if finger_displacement(axis, *from, *to) > i64::from(*max_content_step_px) {
                    return refused("reposition=finger_beyond_max_step");
                }
                *max_content_step_px
            }
            DeclaredReposition::Rect {
                max_content_step_px,
                ..
            } => *max_content_step_px,
        };
        if reposition_max == 0 || i64::from(reposition_max) > band_extent {
            return refused("reposition=step_invalid");
        }
        // Every check the scan judges is a target of the pack.
        let page_checks: &[String] = match &self.advance {
            DeclaredAdvance::Rect {
                page_order: Some(order),
                ..
            } => order.checks.as_slice(),
            _ => &[],
        };
        if std::iter::once(&self.start.check)
            .chain(self.end.as_ref().map(|end| &end.check))
            .chain(page_checks)
            .any(|check| evaluator.target_kind(check).is_err())
        {
            return refused("check=undeclared");
        }
        None
    }
}
