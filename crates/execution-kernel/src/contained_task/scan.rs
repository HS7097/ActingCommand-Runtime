// SPDX-License-Identifier: AGPL-3.0-only

//! The scan session of a select step (Workflow #308 slice SEL-L3; frozen selector model S0 v2.1
//! §2.1–§2.6).
//!
//! A scan select reads a list that does not fit one screen. The session settles the step's
//! dispatched frame, confirms the start of the list (rewinding toward it when the declaration
//! allows), and then reads one coverage viewport after another, each brought by one declared
//! advance drag, until the declared end check passes. Every viewport after the first is aligned
//! against the coverage viewport before it: anchors pair by their signatures, the pairs' offsets
//! cluster, and exactly one consistent cluster must lie inside the window the motion admits.
//! Positions are the tracked instances in content coordinates; the first complete reading of a
//! position fixes it, and each viewport evaluates the positions it fixed with the one pinned
//! fact snapshot and instant. Coverage is proven, never assumed: the bands overlap (one
//! corrective reverse advance per gap), the spacing checks find missed anchors, and every
//! position that was seen was also read. A scan that declares `early_stop` stops before the end
//! once no unknown position and no position not yet seen could outrank the best member (§3.3).
//!
//! Every number comes from the declaration; the Runtime has no default. Every failure is a
//! registered code (§2.7). Slice SEL-L4b (`select`) adds what follows the coverage checks: the
//! decision over the members, the unknown-instance rules of §3.2, the return to the chosen member,
//! its confirmation on a fresh frame and the v2 projection of the record; it also admits the
//! declaration from a package. Every drag is a real input, recorded as a `task.effect_intent` of
//! the select step and followed by no `task.effect_completed`; the one completed effect of the
//! step follows its selecting tap.
//!
//! Slice SEL-L3b (Workflow #308; forced compromises E-10, E-11, E-12) widens how a scan moves.
//! The list may run along either axis: every rule reads positions along the declared axis and
//! across it. A drag may end with a pause, a brake across the axis, or both, so that the list
//! keeps no fling (the input `single_touch_drag_with_pause_and_brake_v1`). A list may also be
//! paged by a tap (`rect`, with `back_rect` for the reverse move): its pages align by their
//! overlap within the declared steps, as drags do, or, when they do not overlap, by page-order
//! evidence: one declared check per page, of which exactly one passes on each viewport, and each
//! move shows the same page or the next one.
//!
//! Workflow #463 K-c (the owner's ruling on board #463, option A of question 221): a select that
//! knows the item it wants scrolls straight to it, so its recording never reaches the list's end.
//! Its scan may declare no `end` when it declares `early_stop`: it never reaches complete coverage,
//! its decision is acted on only once the early stop holds, and where the list stops moving before
//! that (the repeats that fail a scan with `end` `selection_scan_end_unconfirmed`) it fails
//! `selection_scan_early_stop_unreached`. A lower preference it read is not pressed, because
//! without positive evidence of the list's end nothing says that no better item follows.
//!
//! Workflow #503 LIST-C (`package` revision 30): a scan's `end` may write `require_stationary:
//! true`. Its end check then ends the coverage only on the forward viewport on which the list has
//! stopped moving by the judgement above (the second consecutive forward viewport that repeats the
//! one before it) and the check passes there: a pass on a viewport after which the list still
//! moves counts for nothing, and a list that stops where the check does not pass fails
//! `selection_scan_end_unconfirmed` as before. Every viewport is read and aligned as before.
//!
//! Workflow #500 SEEK (`package` revision 37): a select step's scan paged by page-order evidence
//! may declare `seek`, the variable of its package whose first key it seeks and the keys each page
//! shows. Such a scan does not rewind: it pins the sought page from the facts, places its first
//! frame on any one page, flips straight toward the sought page, each frame judged by its page
//! checks alone, and reads that page as its one coverage viewport (`ScanSession::run_seek`). A scan
//! without `seek` runs exactly as before.
//!
//! The drag within the sought page (`package` revision 42): a `seek` may also declare `within_page`,
//! a drag of the shape of a drag advance that moves the list inside the sought page. When the first
//! frame of that page decides by the rules above (its early stop holds and its own coverage checks
//! pass there), nothing changes. Otherwise that frame leaves the coverage, the drag reversed brings
//! the page to its top (two frames in a row that do not move), and the page is read again from
//! there as any scan reads its list, aligned by overlap within the drag's steps, until its early
//! stop holds or two forward frames in a row do not move (its foot: the coverage is complete once
//! every key of the page's group of `members` was read). Every frame of it is judged by its guard
//! and by its page checks (exactly one passes, the sought page's); its return moves by that drag
//! alone, never by a flip (`ScanSession::run_within`). A seek without `within_page` runs exactly as
//! before.
//!
//! Workflow #392 DA-2b-S (`contracts/display-adapter.md` sections 4 and 8): on a translated frame a
//! session reads the frame's scale frame, where recognition finds the anchors, and its geometry is
//! placed there once, by the step's dispatched frame's map (`ScanSession::place_on`). Fix round 1
//! (the coordinator's ruling of 2026-12-03): the tracking area and the layout's readable band are
//! the rulers the session measures by, so each moves whole with the zone of its centre and keeps
//! its size. Viewports are measured, paired, joined and judged at the end at those places; every
//! length (a step, the tolerance, a margin, a gap, a card's extent) stays in base pixels, the scale
//! frame's. Its moves are drawn in base pixels and leave through the frame's map as every input
//! does. Fix round 2 (the coordinator's ruling of 2026-12-03): a drag the session can make is drawn
//! only in the part of the base the map moves within the position tolerance of the tracking area
//! (its boxes cut to it, never to the tracking area, and nothing cut for a brake; a drag with a box
//! that keeps nothing there is refused before the scan sends anything).
//!
//! REDRAG-FAR: a forward drag made right after a forward viewport that repeated the one before it
//! (its press may have fallen on a strip of the list that takes no finger) is marked so, and the
//! source presses it in the part of its `from` box away from where the forward drag before it
//! pressed (`online::far_part`). Two such viewports in a row still end the scan as before.
//!
//! A drag's pause as a range (`package` revision 52; the coordinator's work order of 12-20): a
//! drag's `pause_ms` may also be written `{"min_ms": a, "max_ms": b}`, and each drag then holds one
//! whole number of milliseconds drawn from a to b by its own action seed, apart from its points
//! ([`ScanPause::drawn`]); its effect intent and its input carry the number drawn. A pause written
//! as a whole number holds as written, byte for byte as before.

mod admission;
mod online;
mod select;
// REDRAG-FAR: the press of the forward drag after a forward viewport that did not move.
#[cfg(test)]
#[path = "gate_redrag_far.rs"]
mod gate_redrag_far;
// `package` revision 52: a drag's pause written as a range, drawn per drag.
#[cfg(test)]
#[path = "gate_scan_hold_range.rs"]
mod gate_scan_hold_range;

pub use admission::{ScanOverlapGeometry, ScanOverlapWindow, overlap_window};
pub(super) use online::RuntimeScanSource;
#[cfg(test)]
pub(super) use online::run_scan;
pub use online::{
    dry_run_list_reading, dry_run_scan, dry_run_scan_decide, dry_run_scan_with_tables, replay_scan,
    replay_scan_with_tables,
};
pub(super) use select::{
    CellPlace, IdentityState, PassedOverCell, ScanSelectEnd, ScanSelection, SelectionKind,
    bound_inputs, cell_blocking, decision_blocking, ends_passed_over, passed_over_row,
    record_bound, result_blocked,
};

use super::display_gate::ScanDrawPart;
use super::list_reading::{
    ListDryRunPosition, ListPositionAnswer, ListPositionRead, ListUnreadCause,
};
use super::{
    ClickRect, ContainedTaskError, ContainedTaskRunError, next_xorshift64,
    normalized_xorshift64_state,
};
use crate::codes::{ExecutionKernelCode, ExecutionKernelLocation};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    CandidateFeature, CandidateFeatureMap, CandidateRect, CandidateUnknownReason, DisplayAnchor,
    DisplayMapKind, FrameId, MAX_INPUT_DURATION_MS, ORDERED_VARIABLE_KEY_COLUMN,
    ORDERED_VARIABLE_RANK_COLUMN, ScanAxis, ScanCoverageState, ScanStartEvidence, ScanUnknownCause,
    ScanViewportMotion, TaskSelectionUnknownCheck, VARIABLE_FACT_KEY_PREFIX, page_holding,
};
use actingcommand_display_adapter::DisplayMap;
use actingcommand_recognition::color_digest::{self, ColorDigest};
use actingcommand_recognition_pack::{
    CandidateLayout, CandidateNameMark, CandidateNameReading, CandidatePictureReading, PackRegion,
};
use actingcommand_selection_policy::{
    Candidate, CandidateStatus, FieldDomain, ScalarValue, SelectionDecision, SelectionFactEntry,
    SelectionFactSnapshot, SelectionOutcome, SelectionPolicy, SelectionTables, SortDirection,
    TieBreakKey, UpperBound, evaluate_with_tables, upper_bound_with_tables,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

const SELECT_INVALID: ExecutionKernelCode = ExecutionKernelCode::ContainedTaskSelectInvalid;

/// A select step's `scan` (frozen model S0 v2.1 §2.1): how the list moves, how a viewport
/// settles, which anchors are tracked and how they align, how the start and the end of the list
/// are proven, and the bounds of the session. Every member is required but `early_stop` and, beside
/// it (Workflow #463 K-c), `end`; the Runtime has no default. Slice SEL-L4b reads it from the step's
/// `select` and admits it (the static checks of §2.1); the session takes it as admitted.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScanDeclaration {
    /// The layout's identity feature whose reading identifies a position.
    identity_feature: String,
    axis: ScanAxis,
    advance: DeclaredAdvance,
    reposition: DeclaredReposition,
    settle: DeclaredSettle,
    track: DeclaredTrack,
    start: DeclaredStart,
    /// Workflow #463 K-c: absent only in a select's scan that declares `early_stop` (the
    /// declaration gate refuses it otherwise, and a list reading's or one beside `on_empty`); such
    /// a scan never passes an end check.
    #[serde(default)]
    end: Option<DeclaredEnd>,
    bounds: DeclaredBounds,
    /// Stop before the end once no position that was not read could outrank the best member
    /// (S0 §3.3).
    #[serde(default)]
    early_stop: Option<DeclaredEarlyStop>,
}

/// How a scan may stop before the end of its list (S0 §3.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum DeclaredEarlyStop {
    UpperBound,
}

/// A rectangle of the declaration, in frame pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct DeclaredRect {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

impl DeclaredRect {
    const fn click(self) -> ClickRect {
        ClickRect {
            x: self.x,
            y: self.y,
            width: self.width,
            height: self.height,
        }
    }

    const fn candidate(self) -> CandidateRect {
        CandidateRect {
            x: self.x,
            y: self.y,
            width: self.width,
            height: self.height,
        }
    }
}

/// A drag's brake (Workflow #308 SEL-L3b): after the drag's end and its pause, the touch moves
/// `cross_px` across the scan's axis (signed, in frame pixels) over `duration_ms` and is then
/// released, so that the list keeps no fling along the axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct DeclaredBrake {
    cross_px: i32,
    duration_ms: u64,
}

/// A drag's pause as the package writes it (`pause_ms`, Workflow #308 SEL-L3b): a whole number of
/// milliseconds, held as written; or (`package` revision 52, the coordinator's work order of 12-20)
/// `{"min_ms": a, "max_ms": b}`, of which each drag holds one whole number from a to b drawn by its
/// own seed ([`ScanPause::drawn`]). `a = b` is the number a written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
enum DeclaredPause {
    Fixed(u64),
    Range(DeclaredPauseRange),
}

/// The range a drag's pause is drawn from: its least and its most milliseconds, both held.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct DeclaredPauseRange {
    min_ms: u64,
    max_ms: u64,
}

impl DeclaredPause {
    /// The pause the declaration's drags hold.
    const fn pause(self) -> ScanPause {
        match self {
            Self::Fixed(ms) => ScanPause::fixed(ms),
            Self::Range(range) => ScanPause {
                min_ms: range.min_ms,
                max_ms: range.max_ms,
            },
        }
    }
}

/// The evidence a page-flip advance aligns by when its pages do not overlap (Workflow #308
/// SEL-L3b): `checks[k]` is the check target that passes on page k, page 0 being the list's
/// start, and page k's content starts `page_step_px` times k along the axis. Workflow #500 SEEK
/// (`package` revision 37): and, optionally, the page a select step seeks by a variable (`seek`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct DeclaredPageOrder {
    checks: Vec<String>,
    page_step_px: u32,
    #[serde(default)]
    seek: Option<DeclaredSeek>,
}

/// Workflow #500 SEEK (`contracts/selection-graph.md`, "A scan that seeks its page"): a select
/// step's scan paged by page-order evidence that goes straight to the page of the key its package's
/// variable `variable` ranks first: `members[k]` are the option values page k shows, one group per
/// page check. The scan does not rewind to page 0: it places its first frame on any one page, flips
/// toward the sought page by the advance's `rect` or `back_rect`, and reads that page alone.
/// `package` revision 42: `within_page`, when present, is the drag that moves the list inside the
/// sought page, read as an advance is read; admission takes only a drag (`kind: drag`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct DeclaredSeek {
    variable: String,
    members: Vec<Vec<String>>,
    #[serde(default)]
    within_page: Option<Box<DeclaredAdvance>>,
}

/// How a scan moves the list forward. `drag` (S0 §2.1): a drag between random points of two
/// rectangles, with the measured smallest and largest content displacement of a full drag
/// mid-list; a corrective move is this drag with `from` and `to` swapped. SEL-L3b lets it end
/// with a pause (`pause_ms`, `package` revision 52: a whole number or a range), a brake, or both.
/// `rect` (SEL-L3b, the page flip of S0 §8 item 3): a tap in `rect`, whose corrective is a tap in
/// `back_rect`; its pages align by their overlap within the declared steps, or, with `page_order`
/// and no steps, by page-order evidence.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum DeclaredAdvance {
    Drag {
        from: DeclaredRect,
        to: DeclaredRect,
        duration_ms: u64,
        #[serde(default)]
        pause_ms: Option<DeclaredPause>,
        #[serde(default)]
        brake: Option<DeclaredBrake>,
        min_content_step_px: u32,
        max_content_step_px: u32,
    },
    Rect {
        rect: DeclaredRect,
        back_rect: DeclaredRect,
        #[serde(default)]
        min_content_step_px: Option<u32>,
        #[serde(default)]
        max_content_step_px: Option<u32>,
        #[serde(default)]
        page_order: Option<DeclaredPageOrder>,
    },
}

/// The longer move a rewind takes reversed (and SEL-L4b's return in either direction): a drag,
/// optionally with a pause (`package` revision 52: a whole number or a range) and a brake, or
/// (SEL-L3b) a tap in `rect`, whose reverse is a tap in `back_rect`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum DeclaredReposition {
    Drag {
        from: DeclaredRect,
        to: DeclaredRect,
        duration_ms: u64,
        #[serde(default)]
        pause_ms: Option<DeclaredPause>,
        #[serde(default)]
        brake: Option<DeclaredBrake>,
        max_content_step_px: u32,
    },
    Rect {
        /// The forward move, which only a return toward the end takes (SEL-L4b).
        rect: DeclaredRect,
        back_rect: DeclaredRect,
        max_content_step_px: u32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct DeclaredSettle {
    interval_ms: u64,
    timeout_ms: u64,
}

/// The color digest of a rectangle relative to the anchor match: an instance's signature.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct DeclaredSignature {
    rect: DeclaredRect,
    columns: u32,
    rows: u32,
}

/// The distances that find a missed anchor (§2.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct DeclaredSpacing {
    max_axis_gap_px: u32,
    columns: u32,
    max_trailing_gap_px: u32,
    max_cross_lead_px: u32,
    max_cross_gap_px: u32,
}

/// Which anchors are tracked and how they pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct DeclaredTrack {
    area: DeclaredRect,
    edge_margin_px: u32,
    signature: DeclaredSignature,
    signature_max_distance_milli: u32,
    position_tolerance_px: u32,
    min_overlap_instances: u32,
    spacing: DeclaredSpacing,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct DeclaredStart {
    check: String,
    rewind: bool,
}

/// The end of the list: the check that passes on its foot, and (Workflow #503 LIST-C, `package`
/// revision 30) whether the coverage also waits for the list to have stopped moving. The member is
/// written only `true` (the declaration gate refuses `false`, as it refuses a pool entry's `other`
/// written `false`); absent, the end check alone ends the coverage, as before.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct DeclaredEnd {
    check: String,
    #[serde(default)]
    require_stationary: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct DeclaredBounds {
    max_viewports: u32,
    max_reposition_viewports: u32,
    max_ms: u64,
}

actingcommand_contract::outcome_vocabulary! {
    /// Why an alignment found no shift (the vocabulary `scan_alignment_failure`, S0 §2.4 step 5).
    pub(super) enum ScanAlignmentFailure: "scan_alignment_failure" {
        /// No cluster of pairs reaches `min_overlap_instances`.
        TooFewMatches => "too_few_matches",
        /// No consistent cluster, for any other reason.
        NoConsistentShift => "no_consistent_shift",
        /// Two or more consistent clusters lie inside the motion's window.
        AmbiguousShift => "ambiguous_shift",
        /// No consistent cluster lies inside the window, but one lies outside it.
        UnexpectedDisplacement => "unexpected_displacement",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// Which spacing check found a missed anchor (the vocabulary `scan_spacing_failure`, S0
    /// §2.5).
    pub(super) enum ScanSpacingFailure: "scan_spacing_failure" {
        /// Two consecutive rows lie further apart than `max_axis_gap_px`.
        AxisGap => "axis_gap",
        /// A row holds another number of positions than `spacing.columns`.
        RowShort => "row_short",
        /// The first row starts further from the band's leading edge than `max_axis_gap_px`.
        LeadingGap => "leading_gap",
        /// The last row starts further from the band's trailing edge than `max_trailing_gap_px`.
        TrailingGap => "trailing_gap",
        /// A row's first position or the next one lies too far across the axis.
        CrossGap => "cross_gap",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// Which bound of a scan ran out (the vocabulary `scan_bound`, S0 §2.5).
    pub(super) enum ScanBound: "scan_bound" {
        /// `max_viewports`: the coverage viewports.
        CoverageViewports => "coverage_viewports",
        /// `max_reposition_viewports`: the rewind (and return) viewports.
        RepositionViewports => "reposition_viewports",
        /// `max_ms`, or the task's own deadline when it comes first.
        Duration => "duration",
    }
}

/// One instance of a viewport's G7 projection: its instance rectangle in frame coordinates, its
/// signature when the signature rectangle lies in the frame, whether it is actionable, and its
/// features (none when it is not actionable). Workflow #503 LIST-A: and whether the identity
/// mapping marked its identity feature none of the wanted keys, which only the source of a list
/// reading that declares `others: pass_over` asks (`false` everywhere else).
/// Workflow #503 LIST-A3: and the read of its identity feature's name as the identity mapping
/// judged it, which only the source of a list reading's dry run keeps (`None` everywhere else).
#[derive(Debug, Clone, PartialEq)]
pub(super) struct ScanReadInstance {
    pub(super) rect: CandidateRect,
    pub(super) signature: Option<ColorDigest>,
    pub(super) actionable: bool,
    pub(super) features: CandidateFeatureMap,
    pub(super) passed_over: bool,
    pub(super) name_read: Option<ScanNameRead>,
}

/// Workflow #503 LIST-A3 (`contracts/resource-readings.md`, "List readings", "Offline"): one read
/// of an instance's name as the identity mapping judged it: the read's mark
/// (`CandidateLayout::name_mark`) and the mapping's reading of each OCR sample the projection mapped
/// it from (`CandidateLayout::name_readings`). Kept in memory by a list reading's dry run only.
/// Workflow #503 LIST-B: and, for a picture identity read from the layout's pool, what the mapping
/// judged of each sample beside the projection (`CandidatePoolJudgements::samples`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ScanNameRead {
    pub(super) mark: CandidateNameMark,
    pub(super) samples: Vec<CandidateNameReading>,
    pub(super) pictures: Vec<CandidatePictureReading>,
}

/// A settled viewport frame, read once: its instances, the start and end checks, and the frame's
/// identity when the runtime gave one; since 0.12.206, for a layout that declares
/// `instance_suppress_iou_milli`, also how many anchor matches that took out of its instances.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct ScanReading {
    pub(super) instances: Vec<ScanReadInstance>,
    pub(super) start_check: bool,
    pub(super) end_check: bool,
    pub(super) frame_id: Option<FrameId>,
    pub(super) suppressed_instances: Option<u32>,
}

/// Why a move is made: a forward advance, the corrective reverse advance of a gap, a reversed
/// reposition toward the start, or (SEL-L4b, S0 §2.2 `Return`) a move toward the chosen member:
/// the declared `reposition` or `advance`, toward the start or the end of the list. Workflow #500
/// SEEK: or a page flip toward the page a scan seeks, the advance's tap toward the end or its
/// reverse toward the start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ScanDragMotion {
    Advance,
    Corrective,
    Rewind,
    Return {
        reposition: bool,
        toward_start: bool,
    },
    Seek {
        toward_start: bool,
    },
    /// `package` revision 42: the drag within the sought page of a seek, toward the end of the
    /// page or (`toward_start`) reversed, whatever it is made for (to the top, forward, a
    /// corrective, a return).
    WithinPage {
        toward_start: bool,
    },
}

/// A brake across the scan's axis (Workflow #308 SEL-L3b): the displacement (x, y) in frame
/// pixels from the drag's end, and its duration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ScanBrake {
    pub(super) displacement: (i32, i32),
    pub(super) duration_ms: u64,
}

/// How long a held drag stays still at its end before its brake or its release (Workflow #308
/// SEL-L3b; `package` revision 52, the coordinator's work order of 12-20): from `min_ms` to
/// `max_ms` milliseconds, both held. A pause written as a whole number has the two equal, and so
/// does a drag that declares a brake and no pause (0).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ScanPause {
    pub(super) min_ms: u64,
    pub(super) max_ms: u64,
}

impl ScanPause {
    /// A pause of exactly `ms`.
    pub(super) const fn fixed(ms: u64) -> Self {
        Self {
            min_ms: ms,
            max_ms: ms,
        }
    }

    /// The pause one drag holds, drawn as its points are drawn, from its own action seed
    /// (`action_seed`: the step's seed mixed with the drag's index), so that a replay draws it
    /// again: a whole number of milliseconds uniform from `min_ms` to `max_ms`, the remainder of
    /// one xorshift64 draw by the range's length (as a box's point is drawn), from a state of its
    /// own (`pause_seed`), so that the drag's points are drawn as they were. A pause of equal
    /// bounds is that number, nothing drawn. Without a seed, as such a drag presses its boxes'
    /// centres, the middle of the range, rounded down.
    pub(super) fn drawn(self, action_seed: Option<u64>) -> u64 {
        if self.max_ms <= self.min_ms {
            return self.min_ms;
        }
        let spread = self.max_ms - self.min_ms;
        let Some(action_seed) = action_seed else {
            return self.min_ms + spread / 2;
        };
        let mut state = normalized_xorshift64_state(pause_seed(action_seed));
        self.min_ms + next_xorshift64(&mut state) % spread.saturating_add(1)
    }
}

/// The seed a held drag's pause is drawn from: the drag's own action seed mixed once more
/// (SplitMix64's finalizer, over another constant than `online::drag_seed`'s), so that the pause
/// and the drag's points, which the action seed itself draws, are drawn apart.
fn pause_seed(action_seed: u64) -> u64 {
    let mut value = action_seed ^ 0xd1b5_4a32_d192_ed03;
    value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    value ^ (value >> 31)
}

/// What one move of a scan does on the device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ScanInput {
    /// A drag between random points of `from` and `to`, released at its end (a swipe).
    Drag {
        from: ClickRect,
        to: ClickRect,
        duration_ms: u64,
    },
    /// A drag between random points of `from` and `to` that holds still at its end for the pause
    /// `pause` draws ([`ScanPause::drawn`]) and then, with a brake, moves by the brake's
    /// displacement before the release (Workflow #308 SEL-L3b,
    /// `single_touch_drag_with_pause_and_brake_v1`).
    HeldDrag {
        from: ClickRect,
        to: ClickRect,
        duration_ms: u64,
        pause: ScanPause,
        brake: Option<ScanBrake>,
    },
    /// A tap at a random point of `rect`: a page flip (Workflow #308 SEL-L3b).
    Tap { rect: ClickRect },
}

/// Workflow #392 DA-2b-S fix round 2: which box of a drag keeps nothing in the part of the base a
/// scan's drags are drawn in: its press box (`from`) or its end box (`to`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DragBox {
    From,
    To,
}

impl ScanInput {
    /// Workflow #392 DA-2b-S fix round 2 (the coordinator's ruling of 2026-12-03, which replaces
    /// fix round 1's part of the tracking area; `contracts/display-adapter.md` section 8, "Scans"):
    /// this move drawn only in `part`, the part of the base a translated frame's map moves within the
    /// scan's position tolerance of its tracking area: a drag's two boxes cut to it along both axes.
    /// A box inside the part already is kept as it is, so its points are drawn as before for the
    /// same seed. Nothing is cut for a brake: its end follows from the drag's end by a length, which
    /// the host keeps a length. A tap (a page flip) is drawn in its own box, as every tap. `Err`
    /// names the box that keeps nothing, the press box first.
    fn drawn_in(self, part: ScanDrawPart) -> Result<Self, DragBox> {
        let cut = |rect: ClickRect, which: DragBox| cut_to(rect, part).ok_or(which);
        Ok(match self {
            Self::Drag {
                from,
                to,
                duration_ms,
            } => Self::Drag {
                from: cut(from, DragBox::From)?,
                to: cut(to, DragBox::To)?,
                duration_ms,
            },
            Self::HeldDrag {
                from,
                to,
                duration_ms,
                pause,
                brake,
            } => Self::HeldDrag {
                from: cut(from, DragBox::From)?,
                to: cut(to, DragBox::To)?,
                duration_ms,
                pause,
                brake,
            },
            Self::Tap { .. } => self,
        })
    }

    /// Workflow #522 S4e (`contracts/display-adapter.md` section 8, "Scans"; the coordinator's
    /// rulings of 12-20 on anchored scans, items 2 to 4): this move as the session draws it on a
    /// translated frame under `map`. Without an anchor (`part` given) it is drawn only in `part`
    /// ([`Self::drawn_in`]), a drag with a box that keeps nothing there refused
    /// `translation_unsupported` ([`super::display_gate::scan_draw_refused`]), as before. With the
    /// anchor its layout declares (no part) it is drawn as declared, since its drags follow the
    /// tracking area's anchor: each box of a drag must lie wholly inside the scale frame where the
    /// anchor places it ([`super::display_gate::scan_box_fits`]). Fix round 1 (items 11 and 13): so
    /// must a page flip's tap box, which the scan declares and which follows the layout's anchor
    /// too. `(from, to, tap)` names the move's declared press and end boxes and its tap box.
    fn placed_on(
        self,
        map: &DisplayMap,
        (part, anchor): (Option<ScanDrawPart>, Option<DisplayAnchor>),
        layout_id: &str,
        (from, to, tap): (&str, &str, &str),
    ) -> Result<Self, ContainedTaskError> {
        let Some(part) = part else {
            let boxes = match self {
                Self::Drag {
                    from: pressed,
                    to: released,
                    ..
                }
                | Self::HeldDrag {
                    from: pressed,
                    to: released,
                    ..
                } => [Some((pressed, from)), Some((released, to))],
                Self::Tap { rect } => [Some((rect, tap)), None],
            };
            for (rect, declared) in boxes.into_iter().flatten() {
                super::display_gate::scan_box_fits(map, rect, anchor, || {
                    format!("layout={layout_id} scan {declared}=outside_scale_frame")
                })?;
            }
            return Ok(self);
        };
        self.drawn_in(part).map_err(|which| {
            let declared = match which {
                DragBox::From => from,
                DragBox::To => to,
            };
            super::display_gate::scan_draw_refused(
                map,
                format!("layout={layout_id} scan {declared}=moved_unlike_track_area"),
            )
        })
    }
}

/// Workflow #392 DA-2b-S fix round 2: `rect` cut, along each axis, to `part`; `None` when nothing
/// is left along either axis.
fn cut_to(rect: ClickRect, part: ScanDrawPart) -> Option<ClickRect> {
    let span = |start: i32, length: i32, (low, high): (i64, i64)| {
        let first = i64::from(start).max(low);
        let end = (i64::from(start) + i64::from(length)).min(high);
        if end <= first {
            return None;
        }
        Some((i32::try_from(first).ok()?, i32::try_from(end - first).ok()?))
    };
    let (x, width) = span(rect.x, rect.width, part.across)?;
    let (y, height) = span(rect.y, rect.height, part.down)?;
    Some(ClickRect {
        x,
        y,
        width,
        height,
    })
}

/// One move of the attempt; `index` counts the moves of the attempt and varies the action seed.
/// REDRAG-FAR: `after_repeat` marks a forward drag (`Advance`, never a page flip's tap) made right
/// after a forward viewport that repeated the one before it, the list not having moved; the source
/// presses it away from the press of the forward drag it sent before. Every other move is unmarked.
#[derive(Debug, Clone, Copy)]
pub(super) struct ScanDrag {
    pub(super) motion: ScanDragMotion,
    pub(super) input: ScanInput,
    pub(super) index: u32,
    pub(super) after_repeat: bool,
}

/// The moves, steps and page-order evidence a session takes from its declaration, resolved once
/// (S0 §2.1; Workflow #308 SEL-L3b).
#[derive(Debug, Clone, Copy)]
struct Moves<'a> {
    advance: ScanInput,
    corrective: ScanInput,
    rewind: ScanInput,
    /// The reposition toward the end, which only a return takes (SEL-L4b).
    reposition_forward: ScanInput,
    /// `advance`'s smallest and largest content step.
    advance_steps: (i64, i64),
    /// `reposition`'s largest content step.
    reposition_max: i64,
    /// The page checks and the page step, when the pages align by page-order evidence.
    page_order: Option<(&'a [String], i64)>,
    /// Workflow #500 SEEK: the page a select step seeks by a variable, beside `page_order`.
    seek: Option<&'a DeclaredSeek>,
    /// `package` revision 42: the seek's drag within its sought page, when it declares one.
    within: Option<WithinMoves>,
}

/// `package` revision 42: the drag within a sought page as inputs, both ways, and its smallest and
/// largest content step.
#[derive(Debug, Clone, Copy)]
struct WithinMoves {
    forward: ScanInput,
    reverse: ScanInput,
    steps: (i64, i64),
}

/// A drag of the declaration as an input: a swipe, or, with a pause or a brake, the held drag
/// whose brake moves across `axis` (a brake without a pause pauses 0).
fn drag_input(
    axis: ScanAxis,
    (from, to, duration_ms): (DeclaredRect, DeclaredRect, u64),
    pause: Option<DeclaredPause>,
    brake: Option<DeclaredBrake>,
) -> ScanInput {
    if pause.is_none() && brake.is_none() {
        return ScanInput::Drag {
            from: from.click(),
            to: to.click(),
            duration_ms,
        };
    }
    ScanInput::HeldDrag {
        from: from.click(),
        to: to.click(),
        duration_ms,
        pause: pause.map_or(ScanPause::fixed(0), DeclaredPause::pause),
        brake: brake.map(|brake| ScanBrake {
            displacement: match axis {
                ScanAxis::Vertical => (brake.cross_px, 0),
                ScanAxis::Horizontal => (0, brake.cross_px),
            },
            duration_ms: brake.duration_ms,
        }),
    }
}

/// Whether a drag's pause and brake are usable: a declared brake moves and takes time, and a
/// declared pause holds. `package` revision 52 (the coordinator's work order of 12-20): a pause, a
/// whole number or a range, holds at least 1 ms at its least and no less at its most than at its
/// least, and the drag (`duration_ms`), its pause taken at its most and its brake together last no
/// longer than the contract's bound of an input's duration (`MAX_INPUT_DURATION_MS`).
fn held_drag_valid(
    duration_ms: u64,
    pause: Option<DeclaredPause>,
    brake: Option<DeclaredBrake>,
) -> bool {
    let brake_valid = brake.is_none_or(|brake| brake.cross_px != 0 && brake.duration_ms > 0);
    let Some(pause) = pause.map(DeclaredPause::pause) else {
        return brake_valid;
    };
    let longest = duration_ms
        .saturating_add(pause.max_ms)
        .saturating_add(brake.map_or(0, |brake| brake.duration_ms));
    brake_valid && (1..=pause.max_ms).contains(&pause.min_ms) && longest <= MAX_INPUT_DURATION_MS
}

/// Why a declaration's moves cannot be resolved (the detail of `contained_task_select_invalid`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MovesInvalid {
    AdvanceHold,
    AdvanceRectSteps,
    RepositionHold,
    SeekMembers,
    WithinPageNotDrag,
    WithinPageHold,
}

impl MovesInvalid {
    const fn detail(self) -> &'static str {
        match self {
            Self::AdvanceHold => "scan advance=drag hold=invalid",
            Self::AdvanceRectSteps => "scan advance=rect steps_or_page_order=invalid",
            Self::RepositionHold => "scan reposition=drag hold=invalid",
            Self::SeekMembers => "scan seek members=not_one_group_per_page_check",
            Self::WithinPageNotDrag => "scan seek within_page=not_drag",
            Self::WithinPageHold => "scan seek within_page=hold_invalid",
        }
    }
}

impl<'a> Moves<'a> {
    /// Resolves the declaration's `advance` and `reposition`. A page-flip advance has either
    /// both steps or `page_order` (with at least one check and a page step of at least 1 px),
    /// never both; a declared pause and a declared brake are usable (`held_drag_valid`: since
    /// `package` revision 52, a pause of a whole number or a range, its most within the input's
    /// bound). Workflow #500 SEEK: a `page_order` that seeks its page holds one group of members per
    /// page check. `package` revision 42: a seek's `within_page` is a drag, its pause and brake as an
    /// advance's.
    fn of(scan: &'a ScanDeclaration) -> Result<Self, MovesInvalid> {
        let axis = scan.axis;
        let seek = match &scan.advance {
            DeclaredAdvance::Rect {
                page_order: Some(order),
                ..
            } => order.seek.as_ref(),
            DeclaredAdvance::Rect { .. } | DeclaredAdvance::Drag { .. } => None,
        };
        let (advance, corrective, advance_steps, page_order) = match &scan.advance {
            DeclaredAdvance::Drag {
                from,
                to,
                duration_ms,
                pause_ms,
                brake,
                min_content_step_px,
                max_content_step_px,
            } => {
                if !held_drag_valid(*duration_ms, *pause_ms, *brake) {
                    return Err(MovesInvalid::AdvanceHold);
                }
                (
                    drag_input(axis, (*from, *to, *duration_ms), *pause_ms, *brake),
                    drag_input(axis, (*to, *from, *duration_ms), *pause_ms, *brake),
                    (
                        i64::from(*min_content_step_px),
                        i64::from(*max_content_step_px),
                    ),
                    None,
                )
            }
            DeclaredAdvance::Rect {
                rect,
                back_rect,
                min_content_step_px,
                max_content_step_px,
                page_order,
            } => {
                let (steps, order) = match (min_content_step_px, max_content_step_px, page_order) {
                    (Some(min), Some(max), None) => ((i64::from(*min), i64::from(*max)), None),
                    (None, None, Some(order))
                        if !order.checks.is_empty() && order.page_step_px > 0 =>
                    {
                        if seek.is_some_and(|seek| seek.members.len() != order.checks.len()) {
                            return Err(MovesInvalid::SeekMembers);
                        }
                        let step = i64::from(order.page_step_px);
                        ((step, step), Some((order.checks.as_slice(), step)))
                    }
                    _ => return Err(MovesInvalid::AdvanceRectSteps),
                };
                (
                    ScanInput::Tap { rect: rect.click() },
                    ScanInput::Tap {
                        rect: back_rect.click(),
                    },
                    steps,
                    order,
                )
            }
        };
        let (rewind, reposition_forward, reposition_max) = match scan.reposition {
            DeclaredReposition::Drag {
                from,
                to,
                duration_ms,
                pause_ms,
                brake,
                max_content_step_px,
            } => {
                if !held_drag_valid(duration_ms, pause_ms, brake) {
                    return Err(MovesInvalid::RepositionHold);
                }
                (
                    drag_input(axis, (to, from, duration_ms), pause_ms, brake),
                    drag_input(axis, (from, to, duration_ms), pause_ms, brake),
                    max_content_step_px,
                )
            }
            DeclaredReposition::Rect {
                rect,
                back_rect,
                max_content_step_px,
            } => (
                ScanInput::Tap {
                    rect: back_rect.click(),
                },
                ScanInput::Tap { rect: rect.click() },
                max_content_step_px,
            ),
        };
        let within = match seek.and_then(|seek| seek.within_page.as_deref()) {
            None => None,
            Some(DeclaredAdvance::Drag {
                from,
                to,
                duration_ms,
                pause_ms,
                brake,
                min_content_step_px,
                max_content_step_px,
            }) => {
                if !held_drag_valid(*duration_ms, *pause_ms, *brake) {
                    return Err(MovesInvalid::WithinPageHold);
                }
                Some(WithinMoves {
                    forward: drag_input(axis, (*from, *to, *duration_ms), *pause_ms, *brake),
                    reverse: drag_input(axis, (*to, *from, *duration_ms), *pause_ms, *brake),
                    steps: (
                        i64::from(*min_content_step_px),
                        i64::from(*max_content_step_px),
                    ),
                })
            }
            Some(DeclaredAdvance::Rect { .. }) => return Err(MovesInvalid::WithinPageNotDrag),
        };
        Ok(Self {
            advance,
            corrective,
            rewind,
            reposition_forward,
            advance_steps,
            reposition_max: i64::from(reposition_max),
            page_order,
            seek,
            within,
        })
    }
}

/// What a scan session reads frames from and drags through: the runtime of a select step, or a
/// saved frame sequence. Every capture keeps the dispatched frame's page and geometry, or fails.
pub(super) trait ScanSource {
    type Error;

    /// The monotonic time since the session began.
    fn elapsed(&mut self) -> Duration;

    /// The instance rectangles of the step's dispatched frame F1.
    fn dispatched(&mut self) -> Result<Vec<CandidateRect>, ContainedTaskRunError<Self::Error>>;

    /// Waits `interval`, captures a fresh frame of the step's page and geometry, and returns
    /// its instance rectangles (anchor matching only).
    fn capture(
        &mut self,
        interval: Duration,
    ) -> Result<Vec<CandidateRect>, ContainedTaskRunError<Self::Error>>;

    /// The latest frame as a viewport: the step's guard on it, the start and end checks and the
    /// layout's projection.
    fn viewport(&mut self) -> Result<ScanReading, ContainedTaskRunError<Self::Error>>;

    /// The step's guard alone on the latest frame (SEL-L4b): `Confirm` judges it before it reads
    /// F2, so a refusal is recorded as the guard's (S0 §3.4 P8). A viewport read after it on the
    /// same frame does not judge it again. A source whose viewports judge no guard passes.
    fn guard(&mut self) -> Result<(), ContainedTaskRunError<Self::Error>> {
        Ok(())
    }

    /// One move, recorded as an effect intent of the step and bound to the latest frame.
    fn drag(&mut self, drag: ScanDrag) -> Result<(), ContainedTaskRunError<Self::Error>>;

    /// The indices of the declared page checks that pass on the latest frame (Workflow #308
    /// SEL-L3b): the evidence a page-flip advance without overlap aligns by. A source that reads
    /// no page checks refuses.
    fn page_checks(
        &mut self,
        _checks: &[String],
    ) -> Result<Vec<u32>, ContainedTaskRunError<Self::Error>> {
        Err(ContainedTaskError::with_detail(
            SELECT_INVALID.code(),
            "scan page_order=unread_by_source",
        )
        .into())
    }

    /// Workflow #428 S168-4: the end check passed on the latest frame, a coverage viewport (the
    /// start or a forward one); a list reading's evidence names that frame. A source that keeps
    /// no evidence of it does nothing. Workflow #503 LIST-C: called once, for the viewport that
    /// ends the list, so for a scan whose end requires the list to be stationary only on the
    /// forward viewport on which it stopped moving and the check passed.
    fn end_passed(&mut self) -> Result<(), ContainedTaskRunError<Self::Error>> {
        Ok(())
    }
}

/// How a scan session ended without a failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ScanEnd {
    /// The evaluator aborted: at `Pin` over the declared lists (`coverage` `not_started`, path
    /// P2) or in a viewport (`incomplete`, path P3). The decision is the record's.
    Aborted {
        decision: Box<SelectionDecision>,
        coverage: ScanCoverageState,
    },
    /// The start and end checks passed, every gap closed, the spacing checks passed and every
    /// seen position was read: the coverage is complete and `Decide` may evaluate the members.
    Covered,
    /// The early-stop test held at a coverage viewport (S0 §3.3): no unknown position and no
    /// position not yet seen could outrank the best member. Every position before that
    /// viewport's band was read, and the spacing checks passed on the rows before it. Workflow
    /// #500 SEEK: or a scan that seeks its page read that page, its one coverage viewport, by the
    /// same checks; the list's other pages are not seen.
    EarlyStopped,
    /// Workflow #428 S168-4: a list reading read one position more than its list may hold
    /// (`MAX_LIST_READING_ROWS`); the scan stopped at that viewport and nothing is cut to fit.
    RowsExceeded,
}

/// An upper bound (S0 §3.3) as an ordered value: `None` (no eligible identity, or nothing to
/// bound) lies below every score and `Unbounded` above every score.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::contained_task) enum Bound {
    None,
    Max(i64),
    Unbounded,
}

impl From<UpperBound> for Bound {
    fn from(bound: UpperBound) -> Self {
        match bound {
            UpperBound::NoneEligible => Self::None,
            UpperBound::Max(milli) => Self::Max(milli),
            UpperBound::Unbounded => Self::Unbounded,
        }
    }
}

/// What the early-stop test reads (S0 §3.3): the domain of every policy field, built from the
/// layout, the identity domain, the bound over the whole domain for positions not yet seen,
/// and whether the policy's first tie-break key is `candidate_id lowest_first`.
#[derive(Debug, Clone)]
struct EarlyStop {
    field_domains: BTreeMap<String, FieldDomain>,
    identities: Vec<String>,
    unseen: Bound,
    first_key_lowest_id: bool,
}

/// One rectangle split along the scan's axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AxisRect {
    axis: i64,
    axis_extent: i64,
    cross: i64,
    cross_extent: i64,
}

impl AxisRect {
    fn of(axis: ScanAxis, rect: CandidateRect) -> Self {
        let (x, y) = (i64::from(rect.x), i64::from(rect.y));
        let (width, height) = (i64::from(rect.width), i64::from(rect.height));
        match axis {
            ScanAxis::Vertical => Self {
                axis: y,
                axis_extent: height,
                cross: x,
                cross_extent: width,
            },
            ScanAxis::Horizontal => Self {
                axis: x,
                axis_extent: width,
                cross: y,
                cross_extent: height,
            },
        }
    }

    const fn axis_end(self) -> i64 {
        self.axis + self.axis_extent
    }

    const fn cross_end(self) -> i64 {
        self.cross + self.cross_extent
    }

    const fn within(self, outer: Self) -> bool {
        self.axis >= outer.axis
            && self.axis_end() <= outer.axis_end()
            && self.cross >= outer.cross
            && self.cross_end() <= outer.cross_end()
    }
}

/// The geometry every viewport shares: the tracking area and its core, the readable band, the
/// instance extent on the axis and the position tolerance.
#[derive(Debug, Clone, Copy)]
struct ScanGeometry {
    area: AxisRect,
    /// The area shrunk by `edge_margin_px` at its two axis edges, on the axis.
    core: (i64, i64),
    band: AxisRect,
    /// `e`: the extent of `instance_rect` on the axis.
    extent: i64,
    /// The frame's extent on the axis.
    frame_axis: i64,
    tolerance: i64,
}

impl ScanGeometry {
    /// Whether an instance that starts at `axis` (frame coordinates) lies inside the core.
    const fn in_core(&self, axis: i64) -> bool {
        axis >= self.core.0 && axis + self.extent <= self.core.1
    }
}

/// SETTLE-PAIR: whether every point of `previous` (axis, cross) pairs with a point of `current`
/// of its own, each pair within `tolerance` on both axes: a matching that covers `previous` in
/// the graph of the pairs within the tolerance, found by augmenting paths (Kuhn). Each point in
/// turn takes a point near it that is free, or one whose holder can move on to another; a point
/// that finds none leaves no such pairing, so the search stops there. Never nearest first: the
/// nearest point of one may be the only point near another.
fn pair_one_to_one(previous: &[(i64, i64)], current: &[(i64, i64)], tolerance: i64) -> bool {
    let near = previous
        .iter()
        .map(|before| {
            current
                .iter()
                .enumerate()
                .filter_map(|(index, after)| {
                    ((before.0 - after.0).abs() <= tolerance
                        && (before.1 - after.1).abs() <= tolerance)
                        .then_some(index)
                })
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    // The point of `previous` each point of `current` is paired with so far.
    let mut holders: Vec<Option<usize>> = vec![None; current.len()];
    (0..previous.len()).all(|point| {
        let mut visited = vec![false; current.len()];
        augment(point, &near, &mut holders, &mut visited)
    })
}

/// One augmenting path of [`pair_one_to_one`] from `point` of `previous`: a point of `current`
/// near it, not yet visited on this search, that is free or whose holder finds another such point
/// in turn; every pair along the path then shifts by one.
fn augment(
    point: usize,
    near: &[Vec<usize>],
    holders: &mut [Option<usize>],
    visited: &mut [bool],
) -> bool {
    for &candidate in &near[point] {
        if visited[candidate] {
            continue;
        }
        visited[candidate] = true;
        let holder = holders[candidate];
        if holder.is_none_or(|other| augment(other, near, holders, visited)) {
            holders[candidate] = Some(point);
            return true;
        }
    }
    false
}

/// One tracked instance of a viewport: inside the tracking area, in frame coordinates.
#[derive(Debug, Clone, PartialEq)]
struct TrackedInstance {
    rect: AxisRect,
    signature: ColorDigest,
    /// The Known identity this viewport read, when the instance is actionable.
    identity: Option<String>,
    actionable: bool,
    features: CandidateFeatureMap,
    /// Workflow #503 LIST-A: the mapping marked this viewport's read none of the wanted keys.
    passed_over: bool,
    /// Workflow #503 LIST-A3: the read of its name, where the source kept it.
    name_read: Option<ScanNameRead>,
}

/// One instance an alignment pairs against, in content coordinates: a tracked instance of a
/// coverage viewport, or a position of the content map.
struct Reference<'a> {
    axis: i64,
    cross: i64,
    signature: &'a ColorDigest,
    identity: Option<&'a str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Pair {
    reference: usize,
    current: usize,
    /// The content offset of the current frame this pair proposes.
    offset: i64,
}

/// An alignment that found no single shift: why, and the pairs of the best cluster.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AlignmentRejected {
    failure: ScanAlignmentFailure,
    best: usize,
}

/// What the evaluator said about a fixed position in the viewport that fixed it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    Member {
        score_milli: Option<i64>,
    },
    GatedOut,
    UnknownDropped,
    /// Workflow #357 DB-2 (M-357a v1.1 §4.3): dropped only by the table's own static data. It is
    /// listed among the candidates with its verdict, never chosen, and is no unknown instance.
    StaticTableDrop,
}

#[derive(Debug, Clone, PartialEq)]
enum PositionState {
    /// Tracked, never actionable.
    Unread,
    /// Read, without a complete reading so far.
    Incomplete,
    /// The first complete reading fixed it in `viewport`; the evaluator's verdict follows.
    Fixed {
        viewport: u32,
        features: CandidateFeatureMap,
        verdict: Option<Verdict>,
    },
    /// A later Known reading of a policy-read feature differed from the fixed one.
    Contradicted,
}

/// One position of the content map (§2.6): a tracked instance's rectangle in content
/// coordinates; rectangles within the tolerance are one position.
#[derive(Debug, Clone, PartialEq)]
struct Position {
    /// First-seen order among all tracked positions of the attempt.
    index: u32,
    rect: AxisRect,
    /// The signature of the position's first tracked occurrence.
    signature: ColorDigest,
    first_seen_viewport: u32,
    first_read_viewport: Option<u32>,
    /// The Known identity: the fixed one, or the one an unknown position kept.
    identity: Option<String>,
    /// Why the identity read Unknown, while no Known identity was read.
    identity_unknown: Option<CandidateUnknownReason>,
    state: PositionState,
    /// Workflow #503 LIST-A: some actionable read of the position was marked none of the wanted
    /// keys, and some was not.
    none_of_the_keys: bool,
    read_otherwise: bool,
    /// Workflow #503 LIST-A3: the reads of its name the source kept, one per coverage viewport
    /// that read it, in order (a list reading's dry run keeps them; every other session none).
    reads: Vec<ListPositionRead>,
}

/// Workflow #503 LIST-A (`contracts/resource-readings.md`, "List readings", "A list of the wanted
/// keys only"): what one position a list reading read at least once gives its list.
#[derive(Debug, Clone, Copy)]
pub(super) enum ListPosition<'a> {
    /// Its fixed reading: one row.
    Row(&'a CandidateFeatureMap),
    /// No fixed reading: never complete, contradicted later, or, in a list that passes over, a
    /// position whose reads the mapping marked none of the wanted keys in one viewport and not in
    /// another. The list is not read whole.
    Unread,
    /// In a list that declares `others: pass_over`: every read of the position was marked none of
    /// the wanted keys. It makes no row and leaves the list whole.
    PassedOver,
}

/// One coverage viewport (start, forward or corrective).
#[derive(Debug, Clone, PartialEq)]
struct CoverageViewport {
    motion: ScanViewportMotion,
    offset: i64,
    tracked: u32,
    readable: u32,
    unknown: u32,
    frame_id: Option<FrameId>,
    end_check: bool,
    suppressed: Option<u32>,
}

/// A value of a reading compared across viewports: its type and value, never its confidence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KnownValue<'a> {
    Boolean(bool),
    Integer(i64),
    Identity(&'a str),
}

fn known_value(feature: &CandidateFeature) -> Option<KnownValue<'_>> {
    match feature {
        CandidateFeature::Boolean { value, .. } => Some(KnownValue::Boolean(*value)),
        CandidateFeature::Integer { value, .. } => Some(KnownValue::Integer(*value)),
        CandidateFeature::Identity { value, .. } => Some(KnownValue::Identity(value.as_str())),
        CandidateFeature::Unknown { .. } => None,
    }
}

/// The evaluator's fields of one reading: a boolean, an integer or an identity as the
/// projection carries it; Unknown features are absent.
fn candidate_fields(
    features: &CandidateFeatureMap,
) -> std::collections::BTreeMap<String, ScalarValue> {
    features
        .iter()
        .filter_map(|(name, feature)| {
            let value = match feature {
                CandidateFeature::Boolean { value, .. } => ScalarValue::Boolean(*value),
                CandidateFeature::Integer { value, .. } => ScalarValue::Integer(*value),
                CandidateFeature::Identity { value, .. } => ScalarValue::String(value.clone()),
                CandidateFeature::Unknown { .. } => return None,
            };
            Some((name.clone(), value))
        })
        .collect()
}

/// The lower median offset of a cluster sorted by offset.
fn median(cluster: &[Pair]) -> i64 {
    cluster
        .get(cluster.len().saturating_sub(1) / 2)
        .map_or(0, |pair| pair.offset)
}

/// Whether `offset` lies in one of the window's closed intervals.
fn in_window(window: &[(i64, i64)], offset: i64) -> bool {
    window
        .iter()
        .any(|&(low, high)| low <= offset && offset <= high)
}

/// The alignment of `current` (frame coordinates) against `reference` (content coordinates)
/// within `window` (S0 §2.4 steps 3–5): the content offset of the current frame, or why no
/// single offset holds. `region` is the content interval on the axis in which the reference
/// holds every instance (the core of a reference viewport, or the covered extent of the content
/// map). A cluster is consistent when every reference instance its offset places inside the
/// current core, and every current core instance it places inside `region`, has its pair: the
/// overlap is matched completely, and instances that enter the frame for the first time need
/// none.
fn align(
    geometry: &ScanGeometry,
    track: &DeclaredTrack,
    (reference, region): (&[Reference<'_>], (i64, i64)),
    current: &[TrackedInstance],
    window: &[(i64, i64)],
) -> Result<i64, AlignmentRejected> {
    let tolerance = geometry.tolerance;
    let mut pairs = Vec::new();
    for (reference_index, known) in reference.iter().enumerate() {
        for (current_index, instance) in current.iter().enumerate() {
            if (known.cross - instance.rect.cross).abs() > tolerance {
                continue;
            }
            if let (Some(kept), Some(read)) = (known.identity, instance.identity.as_deref())
                && kept != read
            {
                continue;
            }
            let Ok(distance) = color_digest::distance(known.signature, &instance.signature, &[])
            else {
                continue;
            };
            if distance.mean_milli > track.signature_max_distance_milli {
                continue;
            }
            pairs.push(Pair {
                reference: reference_index,
                current: current_index,
                offset: known.axis - instance.rect.axis,
            });
        }
    }
    pairs.sort_by_key(|pair| (pair.offset, pair.reference, pair.current));
    // Split between neighbours more than one tolerance apart, then merge adjacent clusters
    // whose medians lie within two tolerances, so that jitter never splits one shift.
    let mut clusters: Vec<Vec<Pair>> = Vec::new();
    for pair in pairs {
        match clusters.last_mut() {
            Some(cluster)
                if cluster
                    .last()
                    .is_some_and(|last| pair.offset - last.offset <= tolerance) =>
            {
                cluster.push(pair);
            }
            _ => clusters.push(vec![pair]),
        }
    }
    while let Some(index) = (1..clusters.len()).find(|&index| {
        (median(&clusters[index]) - median(&clusters[index - 1])).abs() <= 2 * tolerance
    }) {
        let merged = clusters.remove(index);
        clusters[index - 1].extend(merged);
    }
    let minimum = usize::try_from(track.min_overlap_instances).unwrap_or(usize::MAX);
    let consistent = |cluster: &[Pair]| {
        let offset = median(cluster);
        let mut references = BTreeSet::new();
        let mut currents = BTreeSet::new();
        for pair in cluster {
            if !references.insert(pair.reference) || !currents.insert(pair.current) {
                return false;
            }
        }
        cluster.len() >= minimum
            && reference.iter().enumerate().all(|(index, known)| {
                !geometry.in_core(known.axis - offset) || references.contains(&index)
            })
            && current.iter().enumerate().all(|(index, instance)| {
                let content = instance.rect.axis + offset;
                let referenced = content >= region.0 && content + geometry.extent <= region.1;
                !geometry.in_core(instance.rect.axis) || !referenced || currents.contains(&index)
            })
    };
    let best = clusters.iter().map(Vec::len).max().unwrap_or(0);
    let mut inside = Vec::new();
    let mut outside = 0_usize;
    for cluster in &clusters {
        if !consistent(cluster.as_slice()) {
            continue;
        }
        let offset = median(cluster);
        if in_window(window, offset) {
            inside.push(offset);
        } else {
            outside += 1;
        }
    }
    let failure = match inside.as_slice() {
        [offset] => return Ok(*offset),
        [_, _, ..] => ScanAlignmentFailure::AmbiguousShift,
        [] if outside > 0 => ScanAlignmentFailure::UnexpectedDisplacement,
        [] if best < minimum => ScanAlignmentFailure::TooFewMatches,
        [] => ScanAlignmentFailure::NoConsistentShift,
    };
    Err(AlignmentRejected { failure, best })
}

/// The first gap of the coverage bands (content intervals), as the pixels by which a band
/// starts too late to overlap the union before it by `extent`.
fn coverage_gap(bands: &[(i64, i64)], extent: i64) -> Option<i64> {
    let mut sorted = bands.to_vec();
    sorted.sort_unstable();
    let mut bands = sorted.into_iter();
    let (_, mut reach) = bands.next()?;
    for (start, end) in bands {
        let needed = reach - extent;
        if start > needed {
            return Some(start - needed);
        }
        reach = reach.max(end);
    }
    None
}

fn u32_of(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

/// Workflow #500 SEEK: the key the record list `fact_key` of an `ordered` variable ranks first in
/// `facts`, its row of `rank` 1, when the facts hold that list.
fn first_ranked<'f>(facts: &'f SelectionFactSnapshot, fact_key: &str) -> Option<&'f str> {
    let Some(SelectionFactEntry::RecordList { rows, .. }) = facts.facts.get(fact_key) else {
        return None;
    };
    rows.iter().find_map(|row| {
        match (
            row.get(ORDERED_VARIABLE_RANK_COLUMN),
            row.get(ORDERED_VARIABLE_KEY_COLUMN),
        ) {
            (Some(ScalarValue::Integer(1)), Some(ScalarValue::String(key))) => Some(key.as_str()),
            _ => None,
        }
    })
}

/// Workflow #428 S168-4: the facts of a list reading's session, which evaluates no policy and so
/// reads none.
static NO_FACTS: SelectionFactSnapshot = SelectionFactSnapshot {
    snapshot_id: String::new(),
    snapshot_at_unix_ms: 0,
    facts: BTreeMap::new(),
};

/// One scan session over one source (S0 §2.2 from `Pin` to `Decide`'s coverage checks).
pub(super) struct ScanSession<'a> {
    scan: &'a ScanDeclaration,
    /// The declaration's moves, steps and page-order evidence (Workflow #308 SEL-L3b).
    moves: Moves<'a>,
    /// The page of the latest coverage viewport, when the pages align by page-order evidence.
    page: i64,
    layout_id: &'a str,
    /// The layout (SEL-L4b: its page, click and features for the decision and the record).
    layout: &'a CandidateLayout,
    /// The dispatched frame's size.
    frame: (u32, u32),
    /// The select step's sealed policy; `None` for a list reading (Workflow #428 S168-4), which
    /// evaluates nothing.
    policy: Option<&'a SelectionPolicy>,
    /// Workflow #428 S168-4: the most positions a list reading may read; reading one more ends
    /// the scan with [`ScanEnd::RowsExceeded`]. `None` for a select step.
    row_limit: Option<usize>,
    /// Workflow #503 LIST-A: the list reading declares `others: pass_over`; `false` for every other
    /// session, which reads every position as before. Workflow #482 K1-S1: or the select step does.
    pass_over: bool,
    /// Workflow #482 K1-S2: the select step that passes over declares `on_empty.passed_over_key`,
    /// so an empty decision whose every unknown position it passed over ends there
    /// (`select::ScanSession::select`); `false` for every other session.
    passed_over_end: bool,
    /// Workflow #357 DB-2: the shared tables `policy` declares, fixed for the attempt.
    tables: &'a SelectionTables,
    facts: &'a SelectionFactSnapshot,
    now_unix_ms: u64,
    /// The features the policy reads.
    read_fields: Vec<String>,
    /// The layout's features that declare consensus and its identity features: the kernel
    /// keeps an instance whose consensus is unresolved, or whose identity is not an identity,
    /// out of the evaluator, so such a reading is never complete.
    consensus_features: Vec<String>,
    identity_features: Vec<String>,
    geometry: ScanGeometry,
    /// `max_ms`, or the task's remaining time when that is shorter.
    budget: Duration,
    positions: Vec<Position>,
    viewports: Vec<CoverageViewport>,
    /// The coverage viewports' bands in content coordinates.
    bands: Vec<(i64, i64)>,
    /// The tracked instances of the latest coverage viewport, and its offset.
    previous: Vec<TrackedInstance>,
    previous_offset: i64,
    rewind_viewports: u32,
    /// The viewports a return to the chosen member settled (SEL-L4b); with the rewind viewports
    /// they count toward `max_reposition_viewports`.
    return_viewports: u32,
    drags: u32,
    start: Option<ScanStartEvidence>,
    forward_repeats: u32,
    /// The early-stop test's inputs, when the scan declares `early_stop`.
    early_stop: Option<EarlyStop>,
    /// The coverage viewport at which the early-stop test held.
    stopped_at: Option<u32>,
    /// Workflow #500 SEEK: the page a scan that seeks its page seeks, pinned from the facts
    /// ([`Self::pin_seek`]); `None` until then, and for every other scan.
    sought: Option<i64>,
    /// `package` revision 42: the scan reads its sought page by the drag within it
    /// ([`Self::run_within`]), so every frame of it, F2 included, is judged by its page checks;
    /// `false` for every other scan, and for a seek decided on its first frame of the sought page,
    /// whose F2 is judged as before. Its return moves by that drag alone either way, the scan
    /// declaring it (`Self::return_to`).
    within: bool,
}

/// The early-stop test's inputs (S0 §3.3): every policy field's domain from the layout
/// (`passed` boolean, `measure_milli` 0..=1000, `ocr_integer` its declared range, the scan's
/// identity feature the identity itself), the identity feature's entries, and the bound over
/// the whole domain, which the pinned facts and instant fix for the attempt.
fn early_stop_inputs(
    scan: &ScanDeclaration,
    layout: &CandidateLayout,
    policy: &SelectionPolicy,
    tables: &SelectionTables,
    facts: &SelectionFactSnapshot,
    now_unix_ms: u64,
) -> Result<EarlyStop, ContainedTaskError> {
    let invalid = |detail: String| {
        ContainedTaskError::with_detail(
            SELECT_INVALID.code(),
            format!("layout={} {detail}", layout.id),
        )
    };
    // SEL-L4b: the same inputs bound the unknown instances at `Decide` (S0 §3.2 rule 3).
    let (field_domains, identities) =
        select::bound_inputs(layout, policy, Some(&scan.identity_feature))
            .map_err(|detail| invalid(format!("scan early_stop {detail}")))?;
    let unseen = upper_bound_with_tables(
        policy,
        tables,
        facts,
        now_unix_ms,
        &identities,
        &field_domains,
    )
    .map_err(|error| invalid(format!("scan early_stop bound={error}")))?;
    Ok(EarlyStop {
        field_domains,
        identities,
        unseen: unseen.into(),
        first_key_lowest_id: matches!(
            policy.tie_break.first(),
            Some(TieBreakKey::CandidateId {
                direction: SortDirection::LowestFirst
            })
        ),
    })
}

impl<'a> ScanSession<'a> {
    /// [`Self::with_tables`] for a document that declares no shared table.
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        scan: &'a ScanDeclaration,
        layout: &'a CandidateLayout,
        policy: &'a SelectionPolicy,
        facts: &'a SelectionFactSnapshot,
        now_unix_ms: u64,
        frame: (u32, u32),
        task_remaining: Duration,
    ) -> Result<Self, ContainedTaskError> {
        Self::with_tables(
            scan,
            layout,
            policy,
            SelectionTables::none(),
            facts,
            now_unix_ms,
            frame,
            task_remaining,
        )
    }

    /// A session over `layout` (the step's `repeated_anchor` layout) with the step's admitted
    /// `scan`, its sealed `policy` and the shared tables it declares, and the facts and instant
    /// pinned for the whole attempt. `frame` is the dispatched frame's size; `task_remaining`, the
    /// task's time left when the step started, caps `max_ms`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn with_tables(
        scan: &'a ScanDeclaration,
        layout: &'a CandidateLayout,
        policy: &'a SelectionPolicy,
        tables: &'a SelectionTables,
        facts: &'a SelectionFactSnapshot,
        now_unix_ms: u64,
        frame: (u32, u32),
        task_remaining: Duration,
    ) -> Result<Self, ContainedTaskError> {
        let read_fields = policy
            .fields
            .iter()
            .map(|field| field.name.clone())
            .collect();
        Self::build(
            scan,
            layout,
            (Some(policy), read_fields),
            (tables, facts, now_unix_ms),
            frame,
            task_remaining,
        )
    }

    /// Workflow #428 S168-4 (`contracts/resource-readings.md`, "List readings", step 1): the
    /// session of a list reading over `layout`, with no policy: nothing is evaluated, so nothing
    /// stops it before the end check, and a position's reading is complete once its identity and
    /// every feature of `columns` read Known. Reading a position beyond the
    /// `MAX_LIST_READING_ROWS` a list holds ends the scan ([`ScanEnd::RowsExceeded`]).
    pub(super) fn for_list(
        scan: &'a ScanDeclaration,
        layout: &'a CandidateLayout,
        columns: Vec<String>,
        frame: (u32, u32),
        task_remaining: Duration,
    ) -> Result<Self, ContainedTaskError> {
        if scan.early_stop.is_some() {
            return Err(ContainedTaskError::with_detail(
                SELECT_INVALID.code(),
                format!("layout={} scan early_stop=declared", layout.id),
            ));
        }
        // Workflow #500 SEEK: a list reading reads every page; only a select step seeks one.
        if scan.declares_seek() {
            return Err(ContainedTaskError::with_detail(
                SELECT_INVALID.code(),
                format!("layout={} scan seek=declared", layout.id),
            ));
        }
        let mut session = Self::build(
            scan,
            layout,
            (None, columns),
            (SelectionTables::none(), &NO_FACTS, 0),
            frame,
            task_remaining,
        )?;
        session.row_limit = Some(actingcommand_contract::MAX_LIST_READING_ROWS);
        session.consensus_features = Vec::new();
        session.identity_features = Vec::new();
        Ok(session)
    }

    /// Workflow #392 DA-2b-S (`contracts/display-adapter.md` sections 4 and 8): the session's
    /// geometry on the scale frame of the step's dispatched frame, whose map is `map`, for the whole
    /// scan. Fix round 1 (the coordinator's ruling of 2026-12-03): under a translation the tracking
    /// area (`track.area`) and the layout's `readable_band` are the rulers the session measures by,
    /// so each is a positional box, moved whole with the zone of its centre and its size kept, and
    /// the session measures, pairs, joins and ends its viewports at those places; the band of a
    /// layout that declares none is the whole scale frame already (`frame` is the scene's size).
    /// The margins, the tolerance, the steps, the gaps and a card's extent stay in base pixels,
    /// which are the scale frame's. Fix round 2 (the coordinator's ruling of 2026-12-03, which
    /// replaces fix round 1's part of the tracking area): every drag the session can make is then
    /// drawn only in the part of the base the map moves within the scan's position tolerance of the
    /// tracking area (`display_gate::scan_draw_part`, not cut to the tracking area): each of its
    /// boxes is cut to that part along both axes, a box inside it kept as it is and nothing cut for
    /// a brake, so both ends move alike within the tolerance. The drags it can make: a select
    /// step's every one (its return takes the reposition either way; `package` revision 42: and the
    /// drag within the page its scan seeks, both ways, named `advance.page_order.seek.within_page`
    /// with its box); a list reading's advance and
    /// its reverse, and its rewind only when its start declares `rewind`, never the reposition
    /// forward. A drag it can make with a box that keeps nothing there is `display_map_unresolved`
    /// (`translation_unsupported`) at stage `display_input_map`, its detail naming the declared
    /// drag and box, before the scan sends anything. A page flip's tap is drawn in its own box, as
    /// every tap. Under the identity and a pure scale, whose scale frame is the base, nothing
    /// changes. A box the map refuses is `display_map_unresolved` at stage `display_region_map`;
    /// admission keeps both boxes inside the base, which the frame gate's maps place inside the
    /// scale frame.
    ///
    /// Workflow #522 S4e (`package` 55; the coordinator's rulings of 12-20 on anchored scans, items
    /// 1 to 4): a scan whose layout declares its anchor (`display_anchor`) places its tracking area
    /// and its layout's band whole with that anchor, each wholly inside the scale frame (and checks
    /// its layout's shared read's rectangle so), else `display_map_unresolved` (`outside_frame`) at
    /// `display_region_map`; its drags follow the tracking area's anchor, so none is cut to a part
    /// or refused for its zones: each is drawn as declared and every box of every drag the session
    /// can make must lie wholly inside the scale frame where the anchor places it, else
    /// `display_map_unresolved` (`outside_frame`) at `display_input_map` naming the drag and its
    /// box, before the scan sends anything. Fix round 1 (items 11 and 13): so must the box of every
    /// page flip it can make, which follows the layout's anchor too. A scan whose layout declares
    /// none, as before, byte for byte.
    pub(super) fn place_on(&mut self, map: &DisplayMap) -> Result<(), ContainedTaskError> {
        if map.kind() != DisplayMapKind::Translate {
            return Ok(());
        }
        let anchor = self.layout.display_anchor;
        let axis = self.scan.axis;
        let track = self.scan.track.area.candidate();
        let area = AxisRect::of(
            axis,
            super::display_gate::scan_geometry_rect(map, track, anchor)?,
        );
        let margin = i64::from(self.scan.track.edge_margin_px);
        self.geometry.area = area;
        self.geometry.core = (area.axis + margin, area.axis_end() - margin);
        if let Some(band) = self.layout.readable_band {
            let band = CandidateRect {
                x: band.x,
                y: band.y,
                width: band.width,
                height: band.height,
            };
            self.geometry.band = AxisRect::of(
                axis,
                super::display_gate::scan_geometry_rect(map, band, anchor)?,
            );
        }
        // Workflow #522 S4e: the layout's shared read, which the scan's projections read where the
        // same anchor places it, wholly inside the scale frame too.
        if anchor.is_some()
            && let Some(shared) = &self.layout.shared_ocr
            && let PackRegion::Rect(rect) = &shared.region
        {
            let rect = CandidateRect {
                x: rect.x,
                y: rect.y,
                width: rect.width,
                height: rect.height,
            };
            super::display_gate::scan_geometry_rect(map, rect, anchor)?;
        }
        // Workflow #522 S4e: an anchored scan draws in no part; one without an anchor, as before.
        let part = match anchor {
            Some(_) => None,
            None => Some(super::display_gate::scan_draw_part(
                map,
                track,
                self.geometry.tolerance,
            )?),
        };
        let select = self.policy.is_some();
        let rewinds = select || self.scan.start.rewind;
        let layout_id = self.layout_id;
        let moves = &mut self.moves;
        // Each move, whether the session can make it, and the declared boxes it is drawn from and
        // to: the corrective is the advance reversed, the rewind the reposition reversed. Workflow
        // #522 S4e fix round 1: and the box a page flip of it taps.
        for (input, used, declared) in [
            (
                &mut moves.advance,
                true,
                ("advance.from", "advance.to", "advance.rect"),
            ),
            (
                &mut moves.corrective,
                true,
                ("advance.to", "advance.from", "advance.back_rect"),
            ),
            (
                &mut moves.rewind,
                rewinds,
                ("reposition.to", "reposition.from", "reposition.back_rect"),
            ),
            (
                &mut moves.reposition_forward,
                select,
                ("reposition.from", "reposition.to", "reposition.rect"),
            ),
        ] {
            if !used {
                continue;
            }
            *input = input.placed_on(map, (part, anchor), layout_id, declared)?;
        }
        // `package` revision 42: and a select step's drag within the page its scan seeks, both
        // ways, by the same rule.
        if select && let Some(within) = &mut moves.within {
            let (from, to, page) = (
                "advance.page_order.seek.within_page.from",
                "advance.page_order.seek.within_page.to",
                "advance.page_order.seek.within_page",
            );
            for (input, declared) in [
                (&mut within.forward, (from, to, page)),
                (&mut within.reverse, (to, from, page)),
            ] {
                *input = input.placed_on(map, (part, anchor), layout_id, declared)?;
            }
        }
        Ok(())
    }

    /// Workflow #428 S168-4: every position read at least once, in first-seen order: the
    /// features of its fixed reading, or unread when it holds none (never complete, or
    /// contradicted later). Workflow #503 LIST-A: in a list that passes over, a position every
    /// read of which was marked none of the wanted keys is passed over.
    pub(super) fn read_positions(&self) -> impl Iterator<Item = ListPosition<'_>> {
        self.positions
            .iter()
            .filter(|position| position.first_read_viewport.is_some())
            .map(|position| self.list_position(position))
    }

    /// Workflow #503 LIST-A: a list reading that declares `others: pass_over` passes over a
    /// position every read of which the identity mapping marked none of the wanted keys. Workflow
    /// #482 K1-S1: so does a select step that declares it, whose passed-over positions stay
    /// unknown instances (`select::ScanSession::decide_attempt`).
    pub(super) fn passing_over(&mut self) {
        self.pass_over = true;
    }

    /// Workflow #482 K1-S2: the select step that passes over declares `on_empty.passed_over_key`,
    /// so its empty decision ends there once every unknown position is one it passed over
    /// (`select::ends_passed_over`).
    pub(super) fn ending_passed_over(&mut self) {
        self.passed_over_end = true;
    }

    /// Workflow #503 LIST-A: how many positions a list reading that passes over passed over, as
    /// its run says it; `None` for every other session.
    pub(super) fn passed_over(&self) -> Option<u32> {
        self.pass_over.then(|| {
            u32_of(
                self.read_positions()
                    .filter(|position| matches!(position, ListPosition::PassedOver))
                    .count(),
            )
        })
    }

    /// What the position `position` gives a list reading: its fixed reading is a row, and a
    /// position without one is unread; Workflow #503 LIST-A: in a list that passes over, a
    /// position the mapping marked none of the wanted keys on every read is passed over, and one
    /// it marked so on one read and not on another is unread whatever it fixed.
    fn list_position<'p>(&self, position: &'p Position) -> ListPosition<'p> {
        if self.pass_over && position.none_of_the_keys {
            return if position.read_otherwise {
                ListPosition::Unread
            } else {
                ListPosition::PassedOver
            };
        }
        match &position.state {
            PositionState::Fixed { features, .. } => ListPosition::Row(features),
            _ => ListPosition::Unread,
        }
    }

    /// Workflow #503 LIST-A3 (`contracts/resource-readings.md`, "List readings", "Offline"):
    /// every position a list reading read at least once, in first-seen order, as its dry run
    /// answers it: where it stands, the reads of its name the source kept, and what it gives the
    /// list by the one judgement the rows are built by ([`Self::list_position`]): its known key,
    /// passed over, or unread with its cause ([`Self::unread_cause`]).
    pub(super) fn list_positions(&self) -> Vec<ListDryRunPosition> {
        self.positions
            .iter()
            .filter_map(|position| {
                let first_read_viewport = position.first_read_viewport?;
                let answer = match self.list_position(position) {
                    ListPosition::Row(features) => ListPositionAnswer::Known {
                        key: match features.get(&self.scan.identity_feature) {
                            Some(CandidateFeature::Identity { value, .. }) => value.clone(),
                            // Not reached: a position is fixed only by a complete reading, whose
                            // identity is Known (`Self::complete`).
                            _ => position.identity.clone().unwrap_or_default(),
                        },
                    },
                    ListPosition::PassedOver => ListPositionAnswer::PassedOver,
                    ListPosition::Unread => ListPositionAnswer::Unread {
                        cause: self.unread_cause(position),
                        identity: position.identity.clone(),
                        identity_unknown: position
                            .identity
                            .is_none()
                            .then_some(position.identity_unknown)
                            .flatten(),
                    },
                };
                Some(ListDryRunPosition {
                    position_index: position.index,
                    content_axis_px: position.rect.axis,
                    cross_px: position.rect.cross,
                    first_seen_viewport: position.first_seen_viewport,
                    first_read_viewport,
                    answer,
                    reads: position.reads.clone(),
                })
            })
            .collect()
    }

    /// Workflow #503 LIST-A3: why the unread position `position` of a list reading gives no row,
    /// the first that holds: a later Known reading of a column differed (`contradicted`); in a list
    /// that passes over, one of its reads was marked none of the wanted keys and another not
    /// (`partly_passed_over`, which LIST-A's offline entry called `contradicted` too); its identity
    /// was Known and no reading complete (`feature_unread`); else its identity was never Known.
    fn unread_cause(&self, position: &Position) -> ListUnreadCause {
        match &position.state {
            PositionState::Contradicted => ListUnreadCause::Contradicted,
            _ if self.pass_over && position.none_of_the_keys => ListUnreadCause::PartlyPassedOver,
            _ if position.identity.is_some() => ListUnreadCause::FeatureUnread,
            _ => ListUnreadCause::IdentityUnread,
        }
    }

    /// The layout feature whose identity identifies a position.
    pub(super) fn identity_feature(&self) -> &str {
        &self.scan.identity_feature
    }

    /// The policy of a select step's session; a list reading's session has none and never
    /// evaluates.
    fn policy(&self) -> Result<&'a SelectionPolicy, ContainedTaskError> {
        self.policy.ok_or_else(|| {
            ContainedTaskError::with_detail(
                ExecutionKernelCode::SelectionEvaluationFailed.code(),
                format!("layout={} list reading evaluates no policy", self.layout_id),
            )
        })
    }

    fn build(
        scan: &'a ScanDeclaration,
        layout: &'a CandidateLayout,
        (policy, read_fields): (Option<&'a SelectionPolicy>, Vec<String>),
        (tables, facts, now_unix_ms): (&'a SelectionTables, &'a SelectionFactSnapshot, u64),
        frame: (u32, u32),
        task_remaining: Duration,
    ) -> Result<Self, ContainedTaskError> {
        let invalid = |detail: &str| {
            ContainedTaskError::with_detail(
                SELECT_INVALID.code(),
                format!("layout={} {detail}", layout.id),
            )
        };
        let instance_rect = layout
            .instance_rect
            .ok_or_else(|| invalid("scan=declared instance_rect=absent"))?;
        let frame_rect = CandidateRect {
            x: 0,
            y: 0,
            width: i32::try_from(frame.0).map_err(|_| invalid("frame=oversized"))?,
            height: i32::try_from(frame.1).map_err(|_| invalid("frame=oversized"))?,
        };
        let band = layout
            .readable_band
            .map_or(frame_rect, |band| CandidateRect {
                x: band.x,
                y: band.y,
                width: band.width,
                height: band.height,
            });
        let axis = scan.axis;
        let area = AxisRect::of(axis, scan.track.area.candidate());
        let margin = i64::from(scan.track.edge_margin_px);
        let geometry = ScanGeometry {
            area,
            core: (area.axis + margin, area.axis_end() - margin),
            band: AxisRect::of(axis, band),
            extent: AxisRect::of(
                axis,
                CandidateRect {
                    x: instance_rect.x,
                    y: instance_rect.y,
                    width: instance_rect.width,
                    height: instance_rect.height,
                },
            )
            .axis_extent,
            frame_axis: AxisRect::of(axis, frame_rect).axis_extent,
            tolerance: i64::from(scan.track.position_tolerance_px),
        };
        if !layout
            .features
            .iter()
            .any(|feature| feature.name == scan.identity_feature && feature.identity.is_some())
        {
            return Err(invalid("scan identity_feature=undeclared"));
        }
        // Workflow #463 K-c: a scan that declares neither `end` nor `early_stop` could only fail.
        // A package's is refused by its declaration gate (`MissingField` at `scan/end`), which
        // admission runs; this refuses one that reaches a session another way (a `replay --scan`
        // file).
        if scan.end.is_none() && scan.early_stop.is_none() {
            return Err(invalid("scan end=absent early_stop=absent"));
        }
        let early_stop = match (scan.early_stop, policy) {
            (Some(DeclaredEarlyStop::UpperBound), Some(policy)) => Some(early_stop_inputs(
                scan,
                layout,
                policy,
                tables,
                facts,
                now_unix_ms,
            )?),
            // Not reached: the one session without a policy is a list reading's, and `for_list`
            // refuses a declared `early_stop` before it builds the session. The arm returns that
            // same refusal rather than panic.
            (Some(DeclaredEarlyStop::UpperBound), None) => {
                return Err(invalid("scan early_stop=declared"));
            }
            (None, _) => None,
        };
        let moves = Moves::of(scan).map_err(|refused| invalid(refused.detail()))?;
        Ok(Self {
            scan,
            moves,
            page: 0,
            layout_id: &layout.id,
            layout,
            frame,
            policy,
            row_limit: None,
            pass_over: false,
            passed_over_end: false,
            tables,
            facts,
            now_unix_ms,
            read_fields,
            consensus_features: layout
                .features
                .iter()
                .filter(|feature| feature.consensus.is_some())
                .map(|feature| feature.name.clone())
                .collect(),
            identity_features: layout
                .features
                .iter()
                .filter(|feature| feature.identity.is_some())
                .map(|feature| feature.name.clone())
                .collect(),
            geometry,
            budget: Duration::from_millis(scan.bounds.max_ms).min(task_remaining),
            positions: Vec::new(),
            viewports: Vec::new(),
            bands: Vec::new(),
            previous: Vec::new(),
            previous_offset: 0,
            rewind_viewports: 0,
            return_viewports: 0,
            drags: 0,
            start: None,
            forward_repeats: 0,
            early_stop,
            stopped_at: None,
            sought: None,
            within: false,
        })
    }

    /// Runs the session from `Pin` to `Decide`'s coverage checks (S0 §2.2).
    pub(super) fn run<S: ScanSource>(
        &mut self,
        source: &mut S,
    ) -> Result<ScanEnd, ContainedTaskRunError<S::Error>> {
        // Pin: the declared lists are read once, before any viewport; an unusable list is the
        // decision `unknown` with no coverage (path P2). Workflow #428 S168-4: a list reading
        // evaluates no policy.
        if self.policy.is_some() {
            let pinned = self.evaluate_candidates(&[])?;
            if matches!(pinned.outcome, SelectionOutcome::Unknown { .. }) {
                return Ok(ScanEnd::Aborted {
                    decision: Box::new(pinned),
                    coverage: ScanCoverageState::NotStarted,
                });
            }
        }
        // Workflow #500 SEEK: a scan that seeks its page goes straight to it and reads it alone.
        if let Some(target) = self.sought()? {
            return self.run_seek(source, target);
        }
        self.check_budget(source, ExecutionKernelLocation::SelectScanSettle)?;
        let dispatched = source.dispatched()?;
        let mut reading = self.settle(source, Some(dispatched), 0)?;
        let mut start = ScanStartEvidence::StartCheck;
        if !reading.start_check {
            if !self.scan.start.rewind {
                return Err(start_unconfirmed(0).into());
            }
            start = ScanStartEvidence::RewindCheck;
            let mut repeats = 0_u32;
            loop {
                self.check_budget(source, ExecutionKernelLocation::SelectScanStart)?;
                if self.rewind_viewports >= self.scan.bounds.max_reposition_viewports {
                    return Err(bounds_exceeded(
                        ExecutionKernelLocation::SelectScanStart,
                        ScanBound::RepositionViewports,
                        self.scan.bounds.max_reposition_viewports,
                    )
                    .into());
                }
                let before = self.tracked(&reading)?;
                self.drag(source, ScanDragMotion::Rewind)?;
                reading = self.settle(source, None, 0)?;
                self.rewind_viewports += 1;
                if reading.start_check {
                    break;
                }
                let after = self.tracked(&reading)?;
                if self.repeats(&before, &after) {
                    repeats += 1;
                    if repeats >= 2 {
                        return Err(start_unconfirmed(0).into());
                    }
                } else {
                    repeats = 0;
                }
            }
        }
        self.start = Some(start);
        let tracked = self.tracked(&reading)?;
        if let Some((checks, _)) = self.moves.page_order {
            self.page = self.place_page(source, checks, None, 0)?;
        }
        if let Some(end) = self.observe(tracked, &reading, ScanViewportMotion::Start, 0)? {
            return Ok(end);
        }
        // The coverage viewport (start or forward) on which the end check passed, and its
        // offset; a corrective that follows it does not move the end. Workflow #503 LIST-C: of a
        // scan whose end requires the list to be stationary, the forward viewport on which the
        // list stopped moving and the end check passed (`Self::end_reached`), never the start.
        let mut end_viewport = self
            .end_reached(reading.end_check)
            .then_some((0_u32, 0_i64));
        if end_viewport.is_some() {
            source.end_passed()?;
        }
        loop {
            // EndTest (S0 §2.2), in its order: the end check, the early stop, the repeats.
            let latest = u32_of(self.viewports.len().saturating_sub(1));
            if let Some((index, offset)) = end_viewport {
                self.check_trailing(index, offset)?;
                return self.decide_coverage().map_err(ContainedTaskRunError::Task);
            }
            if self.early_stop_holds()? {
                self.stopped_at = Some(latest);
                return self.decide_coverage().map_err(ContainedTaskRunError::Task);
            }
            if self.forward_repeats >= 2 {
                return Err(self.stopped_moving(latest).into());
            }
            let reading = self.advance(source, ScanDragMotion::Advance)?;
            let index = u32_of(self.viewports.len());
            let current = self.tracked(&reading)?;
            let previous_offset = self.previous_offset;
            let offset = match self.moves.page_order {
                // Workflow #308 SEL-L3b: pages that do not overlap are placed by the page they
                // show, the same page or the next one, at the declared page step.
                Some((checks, step)) => {
                    self.page = self.place_page(source, checks, Some(self.page), index)?;
                    self.page * step
                }
                None => {
                    let window = self.forward_window(previous_offset, reading.end_check);
                    self.align_previous(&current, &window, index)?
                }
            };
            if (offset - previous_offset).abs() <= self.geometry.tolerance {
                self.forward_repeats += 1;
            } else {
                self.forward_repeats = 0;
            }
            if let Some(end) =
                self.observe(current, &reading, ScanViewportMotion::Forward, offset)?
            {
                return Ok(end);
            }
            if self.end_reached(reading.end_check) {
                end_viewport = Some((index, offset));
                source.end_passed()?;
            }
            // Pages placed by page-order evidence tile the list by declaration: no gap to close.
            if self.moves.page_order.is_none()
                && coverage_gap(&self.bands, self.geometry.extent).is_some()
            {
                // One corrective reverse advance per gap, aligned against the viewport that
                // opened it; the gap is then checked again against the union.
                let reading = self.advance(source, ScanDragMotion::Corrective)?;
                let index = u32_of(self.viewports.len());
                let current = self.tracked(&reading)?;
                let window = self.corrective_window(self.previous_offset);
                let offset = self.align_previous(&current, &window, index)?;
                if let Some(end) =
                    self.observe(current, &reading, ScanViewportMotion::Corrective, offset)?
                {
                    return Ok(end);
                }
                if let Some(gap_px) = coverage_gap(&self.bands, self.geometry.extent) {
                    return Err(ContainedTaskError::valued(
                        ExecutionKernelCode::SelectionScanGapDetected.code(),
                        |outcome| {
                            outcome
                                .stage(ExecutionKernelLocation::SelectScanAlign)
                                .viewport_index(index)
                                .gap_px(gap_px)
                        },
                    )
                    .into());
                }
            }
        }
    }

    /// Workflow #500 SEEK (`contracts/selection-graph.md`, "A scan that seeks its page"): pins the
    /// page a scan that seeks its page by a variable seeks, read once from the session's pinned
    /// facts before any capture of the scan: the key the variable ranks first (the row of `rank`
    /// 1 of the record list `session.dispatch.parameter.<variable>`) and the one page of the
    /// declared `members` that shows it ([`page_holding`]). A run that holds no such value (no
    /// list, no key ranked first, or a key that no page or several show, which no value the
    /// package's declaration takes can be, admission having placed every option on one page) is
    /// refused: `contained_task_variable_value_missing` with `package_id` and the variable. A scan
    /// that does not seek pins nothing. Every session of a select step calls it, a run's and the
    /// offline entries'. `package` revision 42: a seek that declares `within_page` and `early_stop`
    /// bounds the positions it has not seen by the sought page's group of `members` alone, never by
    /// the whole dictionary (its unseen positions are that page's); an error of that bound is
    /// `selection_evaluation_failed`, before any capture. Every other scan bounds as before.
    pub(super) fn pin_seek(&mut self, package_id: &str) -> Result<(), ContainedTaskError> {
        let Some(seek) = self.moves.seek else {
            return Ok(());
        };
        let fact_key = format!("{VARIABLE_FACT_KEY_PREFIX}{}", seek.variable);
        let first = first_ranked(self.facts, &fact_key);
        let Some(page) = first.and_then(|key| page_holding(&seek.members, key)) else {
            let code = ExecutionKernelCode::ContainedTaskVariableValueMissing.code();
            return Err(ContainedTaskError::with_detail(
                code,
                format!("variable_name={}", seek.variable),
            )
            .with_values(
                Outcome::new(code)
                    .package_id(package_id)
                    .variable_name(seek.variable.as_str()),
            ));
        };
        self.sought = Some(i64::try_from(page).unwrap_or(i64::MAX));
        if self.moves.within.is_some()
            && let Some(stop) = &self.early_stop
        {
            let members = seek
                .members
                .get(page)
                .into_iter()
                .flatten()
                .cloned()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect::<Vec<_>>();
            let unseen = upper_bound_with_tables(
                self.policy()?,
                self.tables,
                self.facts,
                self.now_unix_ms,
                &members,
                &stop.field_domains,
            )
            .map_err(|error| {
                ContainedTaskError::with_detail(
                    ExecutionKernelCode::SelectionEvaluationFailed.code(),
                    error.to_string(),
                )
            })?;
            if let Some(stop) = &mut self.early_stop {
                stop.unseen = unseen.into();
            }
        }
        Ok(())
    }

    /// Workflow #500 SEEK: the page the scan seeks, when it seeks one ([`Self::pin_seek`]).
    fn sought(&self) -> Result<Option<i64>, ContainedTaskError> {
        match (self.moves.seek, self.sought) {
            (None, _) => Ok(None),
            (Some(_), Some(page)) => Ok(Some(page)),
            // Not reached: every session of a select step pins its seek before it runs. A scan
            // that seeks its page and was not pinned fails rather than scanning another way.
            (Some(seek), None) => Err(ContainedTaskError::with_detail(
                ExecutionKernelCode::SelectionEvaluationFailed.code(),
                format!(
                    "layout={} scan seek variable={} unpinned",
                    self.layout_id, seek.variable
                ),
            )),
        }
    }

    /// Workflow #500 SEEK (`contracts/selection-graph.md`, "A scan that seeks its page"): the
    /// scan of a select step that seeks the page `target`, from after `Pin` to `Decide`'s coverage
    /// checks. It settles the dispatched frame and judges on it the step's guard and the page
    /// checks alone, without reading its instances: it shows one page, any page. While that is not
    /// the sought page: one flip toward it (the advance's `rect` toward the end, its `back_rect`
    /// toward the start), a settle, the guard and the page checks again; the frame shows the next
    /// page that way, or the same page again (the flip was absorbed, and a second absorbed flip in
    /// a row fails `selection_scan_start_unconfirmed`), and anything else fails
    /// `selection_scan_alignment_rejected` ([`Self::seek_page`]). Each flip is a reposition
    /// viewport counted as a rewind's, against `max_reposition_viewports` (past it
    /// `selection_scan_bounds_exceeded`) and against the time, at the stage `select_scan_start`.
    /// On the sought page the frame is read as the scan's one coverage viewport, the start at
    /// content offset 0 (start evidence `start_check` without a flip, `rewind_check` after one),
    /// and the coverage checks of a scan stopped early at that viewport end the scan
    /// ([`ScanEnd::EarlyStopped`]); `Decide`, `Return`, `Confirm` and the tap follow as for any
    /// scan. `package` revision 42: a seek that declares `within_page` ends there only when that
    /// viewport decides it ([`Self::first_decides`]: the early stop holds and the viewport's own
    /// coverage checks pass; an evaluator abort ends it there too, as before); else it reads the
    /// sought page by its drag within it ([`Self::run_within`]).
    fn run_seek<S: ScanSource>(
        &mut self,
        source: &mut S,
        target: i64,
    ) -> Result<ScanEnd, ContainedTaskRunError<S::Error>> {
        let checks = self
            .moves
            .page_order
            .map(|(checks, _)| checks)
            .unwrap_or_default();
        self.check_budget(source, ExecutionKernelLocation::SelectScanSettle)?;
        let dispatched = source.dispatched()?;
        self.settle_capture(source, Some(dispatched), 0)?;
        source.guard()?;
        let mut page = self.seek_page(source, checks, None)?;
        let mut absorbed = 0_u32;
        while page != target {
            self.check_budget(source, ExecutionKernelLocation::SelectScanStart)?;
            let limit = self.scan.bounds.max_reposition_viewports;
            if self.rewind_viewports >= limit {
                return Err(bounds_exceeded(
                    ExecutionKernelLocation::SelectScanStart,
                    ScanBound::RepositionViewports,
                    limit,
                )
                .into());
            }
            let toward_start = page > target;
            self.drag(source, ScanDragMotion::Seek { toward_start })?;
            self.settle_capture(source, None, 0)?;
            self.rewind_viewports += 1;
            source.guard()?;
            let shown = self.seek_page(source, checks, Some((page, toward_start)))?;
            if shown == page {
                absorbed += 1;
                if absorbed >= 2 {
                    return Err(start_unconfirmed(0).into());
                }
            } else {
                absorbed = 0;
                page = shown;
            }
        }
        let reading = source.viewport()?;
        self.start = Some(if self.rewind_viewports == 0 {
            ScanStartEvidence::StartCheck
        } else {
            ScanStartEvidence::RewindCheck
        });
        self.page = target;
        let tracked = self.tracked(&reading)?;
        if let Some(end) = self.observe(tracked, &reading, ScanViewportMotion::Start, 0)? {
            return Ok(end);
        }
        // `package` revision 42: the first frame of the sought page decides only where the early
        // stop holds on it and its own coverage checks pass there; a scan without `early_stop`
        // reads the whole page first.
        if self.moves.within.is_some() {
            return match self.first_decides()? {
                Some(end) => Ok(end),
                None => self.run_within(source, &reading),
            };
        }
        self.stopped_at = Some(0);
        self.decide_coverage().map_err(ContainedTaskRunError::Task)
    }

    /// `package` revision 42 (`contracts/selection-graph.md`, "The drag within the sought page"):
    /// whether the first frame of the sought page, just observed as the start viewport of a seek
    /// that declares the drag within that page, decides the step there, and the end it decides
    /// with. It decides only where the early stop holds on it, its leading spacing passes (spacing
    /// check (iii), which its observation left to this test, [`Self::check_rows`]) and `Decide`'s
    /// coverage checks pass with the scan stopped there (no position before its band left unread,
    /// its rows full and close; [`Self::decide_coverage`]). Otherwise it does not decide (`None`,
    /// the stop not kept) and the page is read by the drag ([`Self::run_within`]), whose own
    /// viewports are held to every check again; nothing is relaxed. A failure of the early-stop
    /// test itself fails the step, as before.
    fn first_decides(&mut self) -> Result<Option<ScanEnd>, ContainedTaskError> {
        if !self.early_stop_holds()? || self.check_leading(0).is_err() {
            return Ok(None);
        }
        self.stopped_at = Some(0);
        let decided = self.decide_coverage().ok();
        if decided.is_none() {
            self.stopped_at = None;
        }
        Ok(decided)
    }

    /// `package` revision 42: the viewport being observed is the first frame of the sought page of
    /// a seek that declares the drag within that page: the scan declares the drag and has not read
    /// the page by it yet ([`Self::run_seek`] observes that one frame before [`Self::run_within`]
    /// sets `within`, and observes nothing else).
    fn first_of_within(&self) -> bool {
        self.moves.within.is_some() && !self.within
    }

    /// `package` revision 42 (`contracts/selection-graph.md`, "A scan that seeks its page", "The
    /// drag within the sought page"): the sought page read by the drag within it, after its first
    /// frame `first` did not decide. That frame leaves the coverage (the session forgets what it
    /// read there; its captures stay recorded). Up: the drag reversed, each a reposition viewport
    /// counted with the flips against `max_reposition_viewports` and the time at the stage
    /// `select_scan_start`, until two frames in a row repeat the one before them (the page's top;
    /// the start evidence `rewind_check`). From there the page is read as a scan reads its list: the
    /// top is the start viewport at offset 0, and each forward drag's frame is aligned against the
    /// one before it in the window of no move or one full step of the drag (never wider), read,
    /// checked for spacing, and a gap between the bands is closed by one reversed drag; the scan
    /// stops early where its early stop holds. Where two forward frames in a row repeated the one
    /// before them (the page's foot) its trailing spacing is checked as an end's, `Decide`'s
    /// coverage checks follow, and the coverage is complete only once every key of the sought
    /// page's group of `members` was read ([`Self::check_page_read`]). `start` and `end` checks are
    /// read with each viewport as always but judge nothing: they judge the list, not the page.
    /// Every frame after a drag within the page is judged by its guard and by its page checks:
    /// exactly one passes and it is the sought page's, else `selection_scan_alignment_rejected`
    /// ([`Self::within_screen`]).
    fn run_within<S: ScanSource>(
        &mut self,
        source: &mut S,
        first: &ScanReading,
    ) -> Result<ScanEnd, ContainedTaskRunError<S::Error>> {
        self.positions.clear();
        self.viewports.clear();
        self.bands.clear();
        self.previous.clear();
        self.previous_offset = 0;
        self.forward_repeats = 0;
        self.stopped_at = None;
        self.within = true;
        self.start = Some(ScanStartEvidence::RewindCheck);
        let mut reading = first.clone();
        let mut repeats = 0_u32;
        while repeats < 2 {
            self.check_budget(source, ExecutionKernelLocation::SelectScanStart)?;
            let limit = self.scan.bounds.max_reposition_viewports;
            if self.rewind_viewports >= limit {
                return Err(bounds_exceeded(
                    ExecutionKernelLocation::SelectScanStart,
                    ScanBound::RepositionViewports,
                    limit,
                )
                .into());
            }
            let before = self.tracked(&reading)?;
            self.drag(source, ScanDragMotion::WithinPage { toward_start: true })?;
            reading = self.within_screen(source, (ExecutionKernelLocation::SelectScanStart, 0))?;
            self.rewind_viewports += 1;
            let after = self.tracked(&reading)?;
            if self.repeats(&before, &after) {
                repeats += 1;
            } else {
                repeats = 0;
            }
        }
        let tracked = self.tracked(&reading)?;
        if let Some(end) = self.observe(tracked, &reading, ScanViewportMotion::Start, 0)? {
            return Ok(end);
        }
        // The forward viewport on which the page stopped moving, and its offset; a corrective
        // that follows it does not move the foot.
        let mut foot: Option<(u32, i64)> = None;
        loop {
            let latest = u32_of(self.viewports.len().saturating_sub(1));
            if let Some((index, offset)) = foot {
                self.check_trailing(index, offset)?;
                let end = self.decide_coverage()?;
                self.check_page_read(index)?;
                return Ok(end);
            }
            if self.early_stop_holds()? {
                self.stopped_at = Some(latest);
                return self.decide_coverage().map_err(ContainedTaskRunError::Task);
            }
            let index = u32_of(self.viewports.len());
            let reading = self.within_coverage(source, false)?;
            let current = self.tracked(&reading)?;
            let previous_offset = self.previous_offset;
            let window = self.within_window(previous_offset, false);
            let offset = self.align_previous(&current, &window, index)?;
            if (offset - previous_offset).abs() <= self.geometry.tolerance {
                self.forward_repeats += 1;
            } else {
                self.forward_repeats = 0;
            }
            if let Some(end) =
                self.observe(current, &reading, ScanViewportMotion::Forward, offset)?
            {
                return Ok(end);
            }
            if self.forward_repeats >= 2 {
                foot = Some((index, offset));
            }
            if coverage_gap(&self.bands, self.geometry.extent).is_some() {
                let index = u32_of(self.viewports.len());
                let reading = self.within_coverage(source, true)?;
                let current = self.tracked(&reading)?;
                let window = self.within_window(self.previous_offset, true);
                let offset = self.align_previous(&current, &window, index)?;
                if let Some(end) =
                    self.observe(current, &reading, ScanViewportMotion::Corrective, offset)?
                {
                    return Ok(end);
                }
                if let Some(gap_px) = coverage_gap(&self.bands, self.geometry.extent) {
                    return Err(ContainedTaskError::valued(
                        ExecutionKernelCode::SelectionScanGapDetected.code(),
                        |outcome| {
                            outcome
                                .stage(ExecutionKernelLocation::SelectScanAlign)
                                .viewport_index(index)
                                .gap_px(gap_px)
                        },
                    )
                    .into());
                }
            }
        }
    }

    /// `package` revision 42: a forward or (`toward_start`) corrective drag within the sought page,
    /// as `Advance` makes one: the coverage bound and the time (at `select_scan_end`), the drag,
    /// and its frame ([`Self::within_screen`], at `select_scan_align` and the new viewport's
    /// index).
    fn within_coverage<S: ScanSource>(
        &mut self,
        source: &mut S,
        toward_start: bool,
    ) -> Result<ScanReading, ContainedTaskRunError<S::Error>> {
        let index = u32_of(self.viewports.len());
        if index >= self.scan.bounds.max_viewports {
            return Err(bounds_exceeded(
                ExecutionKernelLocation::SelectScanEnd,
                ScanBound::CoverageViewports,
                self.scan.bounds.max_viewports,
            )
            .into());
        }
        self.check_budget(source, ExecutionKernelLocation::SelectScanEnd)?;
        self.drag(source, ScanDragMotion::WithinPage { toward_start })?;
        self.within_screen(source, (ExecutionKernelLocation::SelectScanAlign, index))
    }

    /// `package` revision 42: the frame after a drag within the sought page: settled (a capture
    /// that left the step's page or geometry fails as every capture does), its guard judged, its
    /// page checks judged ([`Self::recheck_page`], at `stage` and `viewport_index`), then read.
    fn within_screen<S: ScanSource>(
        &self,
        source: &mut S,
        (stage, viewport_index): (ExecutionKernelLocation, u32),
    ) -> Result<ScanReading, ContainedTaskRunError<S::Error>> {
        self.settle_capture(source, None, viewport_index)?;
        source.guard()?;
        self.recheck_page(source, (stage, viewport_index))?;
        source.viewport()
    }

    /// `package` revision 42: the latest frame shows the sought page by its page checks: exactly
    /// one passes, and it is the sought page's; otherwise `selection_scan_alignment_rejected` at
    /// `stage` and `viewport_index` (`no_consistent_shift` without one, `ambiguous_shift` with
    /// several, `unexpected_displacement` for another page), as [`Self::page_shown`] judges.
    fn recheck_page<S: ScanSource>(
        &self,
        source: &mut S,
        at: (ExecutionKernelLocation, u32),
    ) -> Result<(), ContainedTaskRunError<S::Error>> {
        let checks = self
            .moves
            .page_order
            .map(|(checks, _)| checks)
            .unwrap_or_default();
        let sought = self.page;
        self.page_shown(source, checks, |page| page == sought, at)
            .map(|_| ())
    }

    /// `package` revision 42: the offsets a frame after a drag within the sought page may lie at:
    /// no move, or one full step of the drag, forward or (`reverse`) back; never wider. Admission
    /// holds the drag's smallest step to at most twice the tolerance and one
    /// (`ScanDeclaration::admission_refusal`), so the two intervals join and a last move onto the
    /// page's foot shorter than a full step still aligns.
    fn within_window(&self, previous: i64, reverse: bool) -> Vec<(i64, i64)> {
        let tolerance = self.geometry.tolerance;
        let (minimum, maximum) = self.within_steps();
        let step = if reverse {
            (
                previous - maximum - tolerance,
                previous - minimum + tolerance,
            )
        } else {
            (
                previous + minimum - tolerance,
                previous + maximum + tolerance,
            )
        };
        vec![(previous - tolerance, previous + tolerance), step]
    }

    /// `package` revision 42: the window of a return by the drag within the sought page: toward
    /// the start or the end by at most its largest step, with no minimum, as a return's.
    fn within_return_window(&self, last: i64, toward_start: bool) -> Vec<(i64, i64)> {
        let tolerance = self.geometry.tolerance;
        let (_, step) = self.within_steps();
        if toward_start {
            vec![(last - step - tolerance, last + tolerance)]
        } else {
            vec![(last - tolerance, last + step + tolerance)]
        }
    }

    /// `package` revision 42: the smallest and largest content step of the drag within the sought
    /// page; a scan that declares none never asks.
    fn within_steps(&self) -> (i64, i64) {
        self.moves.within.map_or((0, 0), |within| within.steps)
    }

    /// `package` revision 42 (`contracts/selection-graph.md`, "The drag within the sought page"):
    /// at the sought page's foot, the forward viewport `viewport_index` on which it stopped moving,
    /// every key of that page's group of `members` was read at some position. Frames that do not
    /// move are weak evidence of the page's top and foot (a drag the list did not take looks the
    /// same); the page's declared keys all read are the positive evidence that it was read from
    /// its top to its foot. Otherwise `selection_scan_end_unconfirmed` at the stage
    /// `select_scan_end` with that viewport, as a list that stopped short of its end check: the
    /// step fails before any tap and nothing else is pressed. A seek decided by its early stop
    /// before the foot is not held to it.
    fn check_page_read(&self, viewport_index: u32) -> Result<(), ContainedTaskError> {
        let group = self
            .moves
            .seek
            .zip(self.sought)
            .and_then(|(seek, page)| seek.members.get(usize::try_from(page).ok()?));
        let read = group.is_some_and(|group| {
            group.iter().all(|member| {
                self.positions
                    .iter()
                    .any(|position| position.identity.as_deref() == Some(member.as_str()))
            })
        });
        if read {
            return Ok(());
        }
        Err(ContainedTaskError::valued(
            ExecutionKernelCode::SelectionScanEndUnconfirmed.code(),
            |outcome| {
                outcome
                    .stage(ExecutionKernelLocation::SelectScanEnd)
                    .viewport_index(viewport_index)
            },
        ))
    }

    /// Whether the coverage viewport just observed, whose end check passed when `end_check`, ends
    /// the list. Without `end.require_stationary` the end check alone does, as it always did.
    /// Workflow #503 LIST-C (`contracts/selection-graph.md`, "An end that must also be
    /// stationary"): with it, the list must also have stopped moving on that viewport, by the one
    /// judgement `EndTest`'s repeats make (`forward_repeats` at 2: it is the second consecutive
    /// forward viewport that repeats the one before it), so the start viewport never ends it.
    fn end_reached(&self, end_check: bool) -> bool {
        let stationary = self
            .scan
            .end
            .as_ref()
            .is_none_or(|end| !end.require_stationary || self.forward_repeats >= 2);
        end_check && stationary
    }

    /// `EndTest`'s repeats (S0 §2.2): two consecutive forward viewports repeated the one before
    /// them, so the list stopped moving before the scan could end, at the coverage viewport
    /// `viewport_index`. A scan that declares `end` never saw its end check pass
    /// (`selection_scan_end_unconfirmed`; Workflow #503 LIST-C: one whose end requires the list to
    /// be stationary did not see it pass on that viewport, the same cause); Workflow #463 K-c: one
    /// that declares none stopped before its early stop held
    /// (`selection_scan_early_stop_unreached`). One detection, the code by the declaration.
    fn stopped_moving(&self, viewport_index: u32) -> ContainedTaskError {
        let code = if self.scan.end.is_some() {
            ExecutionKernelCode::SelectionScanEndUnconfirmed
        } else {
            ExecutionKernelCode::SelectionScanEarlyStopUnreached
        };
        ContainedTaskError::valued(code.code(), |outcome| {
            outcome
                .stage(ExecutionKernelLocation::SelectScanEnd)
                .viewport_index(viewport_index)
        })
    }

    /// Fails the session with `duration` once its time is spent.
    fn check_budget<S: ScanSource>(
        &self,
        source: &mut S,
        stage: ExecutionKernelLocation,
    ) -> Result<(), ContainedTaskError> {
        if source.elapsed() >= self.budget {
            let timeout_ms = u64::try_from(self.budget.as_millis()).unwrap_or(u64::MAX);
            return Err(ContainedTaskError::valued(
                ExecutionKernelCode::SelectionScanBoundsExceeded.code(),
                |outcome| {
                    outcome
                        .stage(stage)
                        .scan_bound(ScanBound::Duration)
                        .timeout_ms(timeout_ms)
                },
            ));
        }
        Ok(())
    }

    /// Settles a frame (S0 §2.3): captures at `settle.interval_ms` until two consecutive captures
    /// give the same core anchor set, then reads the later one as the viewport. `first` is the
    /// dispatched frame's anchors at `Pin`; after an input every capture is fresh.
    fn settle<S: ScanSource>(
        &self,
        source: &mut S,
        first: Option<Vec<CandidateRect>>,
        viewport_index: u32,
    ) -> Result<ScanReading, ContainedTaskRunError<S::Error>> {
        self.settle_capture(source, first, viewport_index)?;
        source.viewport()
    }

    /// The captures of [`Self::settle`] until two consecutive ones give the same core anchor
    /// set; the latest frame is then the settled one, not yet read (SEL-L4b: `Confirm` judges the
    /// guard before it reads F2).
    fn settle_capture<S: ScanSource>(
        &self,
        source: &mut S,
        first: Option<Vec<CandidateRect>>,
        viewport_index: u32,
    ) -> Result<(), ContainedTaskRunError<S::Error>> {
        let interval = Duration::from_millis(self.scan.settle.interval_ms);
        let timeout = Duration::from_millis(self.scan.settle.timeout_ms);
        let started = source.elapsed();
        let mut previous = first;
        loop {
            self.check_budget(source, ExecutionKernelLocation::SelectScanSettle)?;
            let anchors = source.capture(interval)?;
            if previous
                .as_ref()
                .is_some_and(|previous| self.same_core_anchors(previous, &anchors))
            {
                return Ok(());
            }
            if source.elapsed().saturating_sub(started) >= timeout {
                let timeout_ms = self.scan.settle.timeout_ms;
                return Err(ContainedTaskError::valued(
                    ExecutionKernelCode::SelectionScanSettleIncomplete.code(),
                    |outcome| {
                        outcome
                            .stage(ExecutionKernelLocation::SelectScanSettle)
                            .viewport_index(viewport_index)
                            .timeout_ms(timeout_ms)
                    },
                )
                .into());
            }
            previous = Some(anchors);
        }
    }

    /// Whether two captures give the same core anchor set: the anchors whose instance lies
    /// inside the tracking area and the core pair one-to-one within the tolerance; anchors in the
    /// margins are ignored. SETTLE-PAIR: both captures hold as many core anchors, and each anchor
    /// of the earlier one has its own anchor of the later one within the tolerance on both axes,
    /// in whatever order the two list them (two cards of one row a pixel apart may swap places
    /// between captures); [`pair_one_to_one`] finds that pairing whole, never nearest first.
    fn same_core_anchors(&self, previous: &[CandidateRect], current: &[CandidateRect]) -> bool {
        let core = |rects: &[CandidateRect]| {
            rects
                .iter()
                .map(|rect| AxisRect::of(self.scan.axis, *rect))
                .filter(|rect| rect.within(self.geometry.area) && self.geometry.in_core(rect.axis))
                .map(|rect| (rect.axis, rect.cross))
                .collect::<Vec<_>>()
        };
        let (previous, current) = (core(previous), core(current));
        previous.len() == current.len()
            && pair_one_to_one(&previous, &current, self.geometry.tolerance)
    }

    /// The tracked instances of a viewport: those inside the tracking area, with their
    /// signatures and the identity each actionable one read.
    fn tracked(&self, reading: &ScanReading) -> Result<Vec<TrackedInstance>, ContainedTaskError> {
        reading
            .instances
            .iter()
            .filter_map(|instance| {
                let rect = AxisRect::of(self.scan.axis, instance.rect);
                rect.within(self.geometry.area).then_some((rect, instance))
            })
            .map(|(rect, instance)| {
                let signature = instance.signature.clone().ok_or_else(|| {
                    ContainedTaskError::with_detail(
                        SELECT_INVALID.code(),
                        format!("layout={} scan signature=outside_frame", self.layout_id),
                    )
                })?;
                let identity = match instance.features.get(&self.scan.identity_feature) {
                    Some(CandidateFeature::Identity { value, .. }) if instance.actionable => {
                        Some(value.clone())
                    }
                    _ => None,
                };
                Ok(TrackedInstance {
                    rect,
                    signature,
                    identity,
                    actionable: instance.actionable,
                    features: instance.features.clone(),
                    passed_over: instance.passed_over,
                    name_read: instance.name_read.clone(),
                })
            })
            .collect()
    }

    /// Whether a rewind viewport repeats the one before it: every core instance pairs one-to-one
    /// at a shift within the tolerance (S0 §2.4 step 6).
    fn repeats(&self, before: &[TrackedInstance], after: &[TrackedInstance]) -> bool {
        let reference = before
            .iter()
            .map(|instance| Reference {
                axis: instance.rect.axis,
                cross: instance.rect.cross,
                signature: &instance.signature,
                identity: instance.identity.as_deref(),
            })
            .collect::<Vec<_>>();
        let tolerance = self.geometry.tolerance;
        align(
            &self.geometry,
            &self.scan.track,
            (reference.as_slice(), self.geometry.core),
            after,
            &[(-tolerance, tolerance)],
        )
        .is_ok()
    }

    /// The offsets a forward viewport may lie at: no move, or a full step; where the end check
    /// passed, any step up to the largest, because the list stopped at its end. Workflow #503
    /// LIST-C: the same for a scan whose end requires the list to be stationary, each viewport by
    /// its own end check, so the repeats at the foot lie in the window and a move after a viewport
    /// whose check passed is held to the full step again.
    fn forward_window(&self, previous: i64, end_passed: bool) -> Vec<(i64, i64)> {
        let tolerance = self.geometry.tolerance;
        let (minimum, maximum) = self.moves.advance_steps;
        if end_passed {
            vec![(previous - tolerance, previous + maximum + tolerance)]
        } else {
            vec![
                (previous - tolerance, previous + tolerance),
                (
                    previous + minimum - tolerance,
                    previous + maximum + tolerance,
                ),
            ]
        }
    }

    /// The offsets a corrective viewport may lie at: no move, or one reversed step.
    fn corrective_window(&self, previous: i64) -> Vec<(i64, i64)> {
        let tolerance = self.geometry.tolerance;
        let (minimum, maximum) = self.moves.advance_steps;
        vec![
            (previous - tolerance, previous + tolerance),
            (
                previous - maximum - tolerance,
                previous - minimum + tolerance,
            ),
        ]
    }

    /// The window of a return move (S0 §2.4 step 5, `Return`): toward the start or the end by
    /// at most the largest step of the motion used, with no minimum.
    fn return_window(&self, last: i64, toward_start: bool, reposition: bool) -> Vec<(i64, i64)> {
        let tolerance = self.geometry.tolerance;
        let step = if reposition {
            self.moves.reposition_max
        } else {
            self.moves.advance_steps.1
        };
        if toward_start {
            vec![(last - step - tolerance, last + tolerance)]
        } else {
            vec![(last - tolerance, last + step + tolerance)]
        }
    }

    /// The content offset of a frame aligned directly against the content map within `window`
    /// (S0 §2.4 step 7): the reference of SEL-L4b's `Return` and `Confirm`. Every tracked
    /// position of the coverage takes part with its stored signature and its Known identity.
    fn align_to_content_map(
        &self,
        reading: &ScanReading,
        window: &[(i64, i64)],
        stage: ExecutionKernelLocation,
        viewport_index: u32,
    ) -> Result<i64, ContainedTaskError> {
        let current = self.tracked(reading)?;
        let reference = self
            .positions
            .iter()
            .map(|position| Reference {
                axis: position.rect.axis,
                cross: position.rect.cross,
                signature: &position.signature,
                identity: position.identity.as_deref(),
            })
            .collect::<Vec<_>>();
        let covered = (
            self.viewports
                .iter()
                .map(|viewport| viewport.offset + self.geometry.core.0)
                .min()
                .unwrap_or(self.geometry.core.0),
            self.viewports
                .iter()
                .map(|viewport| viewport.offset + self.geometry.core.1)
                .max()
                .unwrap_or(self.geometry.core.1),
        );
        align(
            &self.geometry,
            &self.scan.track,
            (reference.as_slice(), covered),
            &current,
            window,
        )
        .map_err(|rejected| self.alignment_rejected(rejected, stage, viewport_index))
    }

    /// The alignment of a new coverage viewport against the latest one.
    fn align_previous(
        &self,
        current: &[TrackedInstance],
        window: &[(i64, i64)],
        viewport_index: u32,
    ) -> Result<i64, ContainedTaskError> {
        let reference = self
            .previous
            .iter()
            .map(|instance| Reference {
                axis: instance.rect.axis + self.previous_offset,
                cross: instance.rect.cross,
                signature: &instance.signature,
                identity: instance.identity.as_deref(),
            })
            .collect::<Vec<_>>();
        let region = (
            self.geometry.core.0 + self.previous_offset,
            self.geometry.core.1 + self.previous_offset,
        );
        align(
            &self.geometry,
            &self.scan.track,
            (reference.as_slice(), region),
            current,
            window,
        )
        .map_err(|rejected| {
            self.alignment_rejected(
                rejected,
                ExecutionKernelLocation::SelectScanAlign,
                viewport_index,
            )
        })
    }

    fn alignment_rejected(
        &self,
        rejected: AlignmentRejected,
        stage: ExecutionKernelLocation,
        viewport_index: u32,
    ) -> ContainedTaskError {
        let minimum = self.scan.track.min_overlap_instances;
        ContainedTaskError::valued(
            ExecutionKernelCode::SelectionScanAlignmentRejected.code(),
            |outcome| {
                outcome
                    .stage(stage)
                    .viewport_index(viewport_index)
                    .scan_alignment_failure(rejected.failure)
                    .count(u32_of(rejected.best))
                    .limit_count(minimum)
            },
        )
    }

    /// One move of the attempt: the declared advance, its reverse for a corrective, or the
    /// reposition's reverse for a rewind.
    fn drag<S: ScanSource>(
        &mut self,
        source: &mut S,
        motion: ScanDragMotion,
    ) -> Result<(), ContainedTaskRunError<S::Error>> {
        let input = match motion {
            ScanDragMotion::Advance
            | ScanDragMotion::Return {
                reposition: false,
                toward_start: false,
            }
            | ScanDragMotion::Seek {
                toward_start: false,
            } => self.moves.advance,
            ScanDragMotion::Corrective
            | ScanDragMotion::Return {
                reposition: false,
                toward_start: true,
            }
            | ScanDragMotion::Seek { toward_start: true } => self.moves.corrective,
            ScanDragMotion::Rewind
            | ScanDragMotion::Return {
                reposition: true,
                toward_start: true,
            } => self.moves.rewind,
            ScanDragMotion::Return {
                reposition: true,
                toward_start: false,
            } => self.moves.reposition_forward,
            // `package` revision 42: the drag within the sought page, either way.
            ScanDragMotion::WithinPage { toward_start } => match self.moves.within {
                Some(within) if toward_start => within.reverse,
                Some(within) => within.forward,
                // Not reached: a scan drags within its sought page only when it declares the drag.
                None => {
                    return Err(ContainedTaskError::with_detail(
                        ExecutionKernelCode::SelectionEvaluationFailed.code(),
                        format!("layout={} scan seek within_page=undeclared", self.layout_id),
                    )
                    .into());
                }
            },
        };
        let index = self.drags;
        self.drags = self.drags.saturating_add(1);
        // REDRAG-FAR: a forward drag made right after a forward viewport that repeated the one
        // before it; a corrective, a rewind, a return, a seek's flip, a drag within a sought page
        // and a page flip's tap stay unmarked.
        let after_repeat = motion == ScanDragMotion::Advance
            && self.forward_repeats >= 1
            && !matches!(input, ScanInput::Tap { .. });
        source.drag(ScanDrag {
            motion,
            input,
            index,
            after_repeat,
        })
    }

    /// The page a coverage viewport shows, by page-order evidence (Workflow #308 SEL-L3b): the
    /// one declared page check that passes on it. Viewport 0 shows page 0; a later viewport
    /// shows the page before it (the move was absorbed) or the next one. Otherwise the scan
    /// fails `selection_scan_alignment_rejected`: `no_consistent_shift` when no page check
    /// passes, `ambiguous_shift` when several do, `unexpected_displacement` when the one page is
    /// another; `count` is the number of page checks that passed and `limit_count` 1.
    fn place_page<S: ScanSource>(
        &self,
        source: &mut S,
        checks: &[String],
        previous: Option<i64>,
        viewport_index: u32,
    ) -> Result<i64, ContainedTaskRunError<S::Error>> {
        self.page_shown(
            source,
            checks,
            |page| match previous {
                None => page == 0,
                Some(previous) => page == previous || page == previous + 1,
            },
            (ExecutionKernelLocation::SelectScanAlign, viewport_index),
        )
    }

    /// Workflow #500 SEEK: the page a frame of a seek shows, by page-order evidence, the one
    /// declared page check that passes on it: the first frame any page; after a flip from the page
    /// `from` toward the start (`true`) or the end, `from` again (the flip was absorbed) or the
    /// next page that way. Otherwise the seek fails as [`Self::place_page`] fails a coverage
    /// viewport, at the stage `select_scan_start` with `viewport_index` 0, as a rewind fails.
    fn seek_page<S: ScanSource>(
        &self,
        source: &mut S,
        checks: &[String],
        from: Option<(i64, bool)>,
    ) -> Result<i64, ContainedTaskRunError<S::Error>> {
        self.page_shown(
            source,
            checks,
            |page| match from {
                None => true,
                Some((from, toward_start)) => {
                    let next = if toward_start { from - 1 } else { from + 1 };
                    page == from || page == next
                }
            },
            (ExecutionKernelLocation::SelectScanStart, 0),
        )
    }

    /// The page the latest frame shows by page-order evidence, when exactly one declared page
    /// check passes on it and `admitted` takes its page; otherwise
    /// `selection_scan_alignment_rejected` at `stage` and `viewport_index`.
    fn page_shown<S: ScanSource>(
        &self,
        source: &mut S,
        checks: &[String],
        admitted: impl Fn(i64) -> bool,
        (stage, viewport_index): (ExecutionKernelLocation, u32),
    ) -> Result<i64, ContainedTaskRunError<S::Error>> {
        let passed = source.page_checks(checks)?;
        let failure = match passed.as_slice() {
            [page] => {
                let page = i64::from(*page);
                if admitted(page) {
                    return Ok(page);
                }
                ScanAlignmentFailure::UnexpectedDisplacement
            }
            [] => ScanAlignmentFailure::NoConsistentShift,
            [_, _, ..] => ScanAlignmentFailure::AmbiguousShift,
        };
        let count = u32_of(passed.len());
        Err(ContainedTaskError::valued(
            ExecutionKernelCode::SelectionScanAlignmentRejected.code(),
            |outcome| {
                outcome
                    .stage(stage)
                    .viewport_index(viewport_index)
                    .scan_alignment_failure(failure)
                    .count(count)
                    .limit_count(1_u32)
            },
        )
        .into())
    }

    /// `Advance` (or a corrective): checks the coverage bound and the time, drags, settles.
    fn advance<S: ScanSource>(
        &mut self,
        source: &mut S,
        motion: ScanDragMotion,
    ) -> Result<ScanReading, ContainedTaskRunError<S::Error>> {
        let index = u32_of(self.viewports.len());
        if index >= self.scan.bounds.max_viewports {
            return Err(bounds_exceeded(
                ExecutionKernelLocation::SelectScanEnd,
                ScanBound::CoverageViewports,
                self.scan.bounds.max_viewports,
            )
            .into());
        }
        self.check_budget(source, ExecutionKernelLocation::SelectScanEnd)?;
        self.drag(source, motion)?;
        self.settle(source, None, index)
    }

    /// `Observe` of one coverage viewport at `offset`: its positions and readings, the spacing
    /// checks over the union, and the evaluation of the positions it fixed. An evaluator abort
    /// ends the session with its decision.
    fn observe(
        &mut self,
        current: Vec<TrackedInstance>,
        reading: &ScanReading,
        motion: ScanViewportMotion,
        offset: i64,
    ) -> Result<Option<ScanEnd>, ContainedTaskError> {
        let index = u32_of(self.viewports.len());
        let mut fixed = Vec::new();
        let mut read = Vec::new();
        for instance in &current {
            let content = AxisRect {
                axis: instance.rect.axis + offset,
                ..instance.rect
            };
            let position = self.position_of(content, &instance.signature, index);
            if instance.actionable {
                self.read(position, instance, index, &mut fixed)?;
                read.push(position);
            }
        }
        self.viewports.push(CoverageViewport {
            motion,
            offset,
            tracked: u32_of(current.len()),
            readable: u32_of(read.len()),
            unknown: 0,
            frame_id: reading.frame_id,
            end_check: reading.end_check,
            suppressed: reading.suppressed_instances,
        });
        self.bands.push((
            offset + self.geometry.band.axis,
            offset + self.geometry.band.axis_end(),
        ));
        self.previous = current;
        self.previous_offset = offset;
        // Workflow #428 S168-4: a list reading stops at the viewport that read one position more
        // than its list may hold.
        if let Some(limit) = self.row_limit
            && self
                .positions
                .iter()
                .filter(|position| position.first_read_viewport.is_some())
                .count()
                > limit
        {
            return Ok(Some(ScanEnd::RowsExceeded));
        }
        self.check_rows(index)?;
        if self.policy.is_some()
            && let Some(decision) = self.evaluate_fixed(&fixed)?
        {
            return Ok(Some(ScanEnd::Aborted {
                decision: Box::new(decision),
                coverage: ScanCoverageState::Incomplete,
            }));
        }
        let list_reading = self.policy.is_none();
        let unknown = read
            .iter()
            .filter(|&&position| {
                let entry = &self.positions[position];
                // A list reading evaluates nothing: a read position is unknown until it is fixed
                // (Workflow #503 LIST-A: or, in a list that passes over, passed over).
                if list_reading {
                    return matches!(self.list_position(entry), ListPosition::Unread);
                }
                !matches!(
                    entry.state,
                    PositionState::Fixed {
                        verdict: Some(
                            Verdict::Member { .. } | Verdict::GatedOut | Verdict::StaticTableDrop
                        ),
                        ..
                    }
                )
            })
            .count();
        if let Some(viewport) = self.viewports.last_mut() {
            viewport.unknown = u32_of(unknown);
        }
        Ok(None)
    }

    /// The position of a tracked instance's content rectangle: the nearest one within the
    /// tolerance, or a new one in first-seen order.
    fn position_of(&mut self, content: AxisRect, signature: &ColorDigest, viewport: u32) -> usize {
        let tolerance = self.geometry.tolerance;
        let distance = |position: &Position| {
            (position.rect.axis - content.axis).abs() + (position.rect.cross - content.cross).abs()
        };
        let found = self
            .positions
            .iter()
            .enumerate()
            .filter(|(_, position)| {
                (position.rect.axis - content.axis).abs() <= tolerance
                    && (position.rect.cross - content.cross).abs() <= tolerance
            })
            .min_by_key(|(_, position)| distance(position))
            .map(|(index, _)| index);
        if let Some(index) = found {
            return index;
        }
        self.positions.push(Position {
            index: u32_of(self.positions.len()),
            rect: content,
            signature: signature.clone(),
            first_seen_viewport: viewport,
            first_read_viewport: None,
            identity: None,
            identity_unknown: None,
            state: PositionState::Unread,
            none_of_the_keys: false,
            read_otherwise: false,
            reads: Vec::new(),
        });
        self.positions.len() - 1
    }

    /// Whether a reading is complete: the identity is Known, and so is every feature the policy
    /// reads, every consensus feature and every identity feature of the layout.
    fn complete(&self, features: &CandidateFeatureMap) -> bool {
        let known = |name: &String| features.get(name).and_then(known_value).is_some();
        matches!(
            features.get(&self.scan.identity_feature),
            Some(CandidateFeature::Identity { .. })
        ) && self.read_fields.iter().all(known)
            && self.consensus_features.iter().all(known)
            && self
                .identity_features
                .iter()
                .all(|name| matches!(features.get(name), Some(CandidateFeature::Identity { .. })))
    }

    /// One actionable reading of a position (S0 §2.6): the first complete reading fixes it, a
    /// later different Known identity fails, a later different Known value of a policy-read
    /// feature makes it an unknown position, and later Unknown readings are ignored.
    fn read(
        &mut self,
        position: usize,
        instance: &TrackedInstance,
        viewport: u32,
        fixed: &mut Vec<usize>,
    ) -> Result<(), ContainedTaskError> {
        let complete = self.complete(&instance.features);
        let identity_feature = self.scan.identity_feature.as_str();
        let read_fields = &self.read_fields;
        let entry = &mut self.positions[position];
        entry.first_read_viewport.get_or_insert(viewport);
        // Workflow #503 LIST-A: the mark of this read, which a list that passes over judges the
        // position by (`list_position`); every other session reads it as before.
        if instance.passed_over {
            entry.none_of_the_keys = true;
        } else {
            entry.read_otherwise = true;
        }
        // Workflow #503 LIST-A3: the read of its name, where the source kept one (a list reading's
        // dry run); it judges nothing.
        if let Some(name) = &instance.name_read {
            entry.reads.push(ListPositionRead {
                viewport,
                mark: name.mark,
                samples: name.samples.clone(),
                pictures: name.pictures.clone(),
            });
        }
        match instance.features.get(identity_feature) {
            Some(CandidateFeature::Identity { value, .. }) => match &entry.identity {
                Some(kept) if kept != value => {
                    let (position_index, expected, observed) =
                        (entry.index, kept.clone(), value.clone());
                    return Err(ContainedTaskError::valued(
                        ExecutionKernelCode::SelectionScanIdentityMismatch.code(),
                        |outcome| {
                            outcome
                                .stage(ExecutionKernelLocation::SelectScanObserve)
                                .viewport_index(viewport)
                                .position_index(position_index)
                                .expected_identity(expected)
                                .observed_identity(observed)
                        },
                    ));
                }
                Some(_) => {}
                None => {
                    entry.identity = Some(value.clone());
                    entry.identity_unknown = None;
                }
            },
            Some(CandidateFeature::Unknown { reason, .. }) if entry.identity.is_none() => {
                entry.identity_unknown = Some(*reason);
            }
            None if entry.identity.is_none() => {
                entry.identity_unknown = Some(CandidateUnknownReason::Missing);
            }
            _ => {}
        }
        let state = std::mem::replace(&mut entry.state, PositionState::Unread);
        entry.state = match state {
            PositionState::Unread | PositionState::Incomplete if complete => {
                fixed.push(position);
                PositionState::Fixed {
                    viewport,
                    features: instance.features.clone(),
                    verdict: None,
                }
            }
            PositionState::Unread | PositionState::Incomplete => PositionState::Incomplete,
            PositionState::Fixed {
                viewport: fixed_in,
                features,
                verdict,
            } => {
                let contradicted = read_fields.iter().any(|name| {
                    match (
                        features.get(name).and_then(known_value),
                        instance.features.get(name).and_then(known_value),
                    ) {
                        (Some(before), Some(after)) => before != after,
                        _ => false,
                    }
                });
                if contradicted {
                    PositionState::Contradicted
                } else {
                    PositionState::Fixed {
                        viewport: fixed_in,
                        features,
                        verdict,
                    }
                }
            }
            PositionState::Contradicted => PositionState::Contradicted,
        };
        Ok(())
    }

    /// The evaluator's candidate ID of a position within one viewport's evaluation: the layout
    /// ID and its first-seen index. It only pairs verdicts with positions; SEL-L4b numbers the
    /// members `{layout}#NN` at `Decide` (S0 §2.6).
    fn candidate_id(&self, position: &Position) -> String {
        format!("{}#{:03}", self.layout_id, position.index)
    }

    /// One evaluation over `candidates` with the pinned snapshot and instant.
    fn evaluate_candidates(
        &self,
        candidates: &[Candidate],
    ) -> Result<SelectionDecision, ContainedTaskError> {
        evaluate_with_tables(
            self.policy()?,
            self.tables,
            candidates,
            self.facts,
            self.now_unix_ms,
        )
        .map_err(|error| {
            ContainedTaskError::with_detail(
                ExecutionKernelCode::SelectionEvaluationFailed.code(),
                error.to_string(),
            )
        })
    }

    /// The per-viewport evaluation (S0 §2.6) of the positions this viewport fixed: `ranked`
    /// makes a member, `gate_rejected` a gated-out position and `unknown_dropped` an unknown
    /// one. An evaluator abort is returned as the decision.
    fn evaluate_fixed(
        &mut self,
        fixed: &[usize],
    ) -> Result<Option<SelectionDecision>, ContainedTaskError> {
        if fixed.is_empty() {
            return Ok(None);
        }
        let mut identities = Vec::with_capacity(fixed.len());
        let mut candidates = Vec::with_capacity(fixed.len());
        for &index in fixed {
            let position = &self.positions[index];
            if let PositionState::Fixed { features, .. } = &position.state {
                let candidate_id = self.candidate_id(position);
                identities.push((candidate_id.clone(), index));
                candidates.push(Candidate {
                    candidate_id,
                    fields: candidate_fields(features),
                });
            }
        }
        let decision = self.evaluate_candidates(&candidates)?;
        if matches!(decision.outcome, SelectionOutcome::Unknown { .. }) {
            return Ok(Some(decision));
        }
        for verdict in &decision.candidates {
            let Some(&(_, index)) = identities
                .iter()
                .find(|(candidate_id, _)| *candidate_id == verdict.candidate_id)
            else {
                return Err(ContainedTaskError::with_detail(
                    ExecutionKernelCode::SelectionEvaluationFailed.code(),
                    format!("verdict for unknown candidate {}", verdict.candidate_id),
                ));
            };
            let outcome = match verdict.status {
                CandidateStatus::Ranked => Verdict::Member {
                    score_milli: verdict.score_milli,
                },
                CandidateStatus::GateRejected => Verdict::GatedOut,
                CandidateStatus::UnknownDropped if verdict.static_table_drop => {
                    Verdict::StaticTableDrop
                }
                CandidateStatus::UnknownDropped => Verdict::UnknownDropped,
            };
            if let PositionState::Fixed { verdict, .. } = &mut self.positions[index].state {
                *verdict = Some(outcome);
            }
        }
        Ok(None)
    }

    /// The positions grouped into rows: positions whose axis starts agree within the tolerance,
    /// in axis order, each row in cross order.
    fn rows(&self) -> Vec<Vec<usize>> {
        let mut order = (0..self.positions.len()).collect::<Vec<_>>();
        order.sort_by_key(|&index| {
            let rect = self.positions[index].rect;
            (rect.axis, rect.cross)
        });
        let mut rows: Vec<Vec<usize>> = Vec::new();
        for index in order {
            let axis = self.positions[index].rect.axis;
            match rows.last_mut() {
                Some(row)
                    if row.first().is_some_and(|&first| {
                        axis - self.positions[first].rect.axis <= self.geometry.tolerance
                    }) =>
                {
                    row.push(index);
                }
                _ => rows.push(vec![index]),
            }
        }
        for row in &mut rows {
            row.sort_by_key(|&index| self.positions[index].rect.cross);
        }
        rows
    }

    /// The axis start of a row: its first position's.
    fn row_axis(&self, row: &[usize]) -> i64 {
        row.first()
            .map_or(0, |&index| self.positions[index].rect.axis)
    }

    /// Spacing checks (i) at every viewport and (iii) at viewport 0 (S0 §2.5). `package` revision
    /// 42: (iii) is not judged here on the first frame of a sought page whose seek declares the
    /// drag within it ([`Self::first_of_within`]): there it decides only whether that frame
    /// decides ([`Self::first_decides`]); the page's top that the drag reaches is judged here as
    /// every viewport 0 is.
    fn check_rows(&self, viewport_index: u32) -> Result<(), ContainedTaskError> {
        if viewport_index == 0 && !self.first_of_within() {
            self.check_leading(viewport_index)?;
        }
        let rows = self.rows();
        let spacing = self.scan.track.spacing;
        for pair in rows.windows(2) {
            let gap = self.row_axis(&pair[1]) - self.row_axis(&pair[0]);
            if gap > i64::from(spacing.max_axis_gap_px) {
                return Err(instance_missing(
                    ExecutionKernelLocation::SelectScanObserve,
                    viewport_index,
                    ScanSpacingFailure::AxisGap,
                    Some(gap),
                    None,
                ));
            }
        }
        Ok(())
    }

    /// Spacing check (iii) at viewport 0, `viewport_index` (S0 §2.5): the first row starts close
    /// enough to the band's leading edge, so a missed first row fails.
    fn check_leading(&self, viewport_index: u32) -> Result<(), ContainedTaskError> {
        let rows = self.rows();
        let Some(first) = rows.first() else {
            return Ok(());
        };
        let lead = self.row_axis(first) - self.geometry.band.axis;
        if lead > i64::from(self.scan.track.spacing.max_axis_gap_px) {
            return Err(instance_missing(
                ExecutionKernelLocation::SelectScanObserve,
                viewport_index,
                ScanSpacingFailure::LeadingGap,
                Some(lead),
                None,
            ));
        }
        Ok(())
    }

    /// Spacing check (iv) at the viewport where the end check passed (at content `offset`): the
    /// last row starts close enough to the band's trailing edge, so a missed final row fails.
    fn check_trailing(&self, viewport_index: u32, offset: i64) -> Result<(), ContainedTaskError> {
        let rows = self.rows();
        let Some(last) = rows.last() else {
            return Ok(());
        };
        let start = self.row_axis(last) - offset;
        let gap = self.geometry.band.axis_end() - start;
        if gap > i64::from(self.scan.track.spacing.max_trailing_gap_px) {
            return Err(instance_missing(
                ExecutionKernelLocation::SelectScanEnd,
                viewport_index,
                ScanSpacingFailure::TrailingGap,
                Some(gap),
                None,
            ));
        }
        Ok(())
    }

    /// `Decide`'s coverage checks (S0 §2.2, §2.5, §3.1): every seen position was read, every row
    /// but the last holds `spacing.columns` positions (the last no more), and in every row the
    /// first position starts close to the band's leading cross edge and the next ones follow
    /// closely.
    ///
    /// Under early stop (S0 §3.1, §2.5), the positions and rows that reach the stopping
    /// viewport are not yet seen: an unread position counts only before that viewport's band,
    /// and only the rows before its tracking area must be full.
    fn decide_coverage(&self) -> Result<ScanEnd, ContainedTaskError> {
        let stop = self.stopped_at.and_then(|index| {
            self.viewports
                .get(usize::try_from(index).ok()?)
                .map(|viewport| viewport.offset)
        });
        let before_band =
            |axis: i64| stop.is_none_or(|offset| axis < offset + self.geometry.band.axis);
        let before_area = |axis: i64| {
            stop.is_none_or(|offset| {
                axis + self.geometry.extent <= offset + self.geometry.area.axis
            })
        };
        if let Some(position) = self.positions.iter().find(|position| {
            position.state == PositionState::Unread && before_band(position.rect.axis)
        }) {
            let (position_index, viewport_index) = (position.index, position.first_seen_viewport);
            return Err(ContainedTaskError::valued(
                ExecutionKernelCode::SelectionScanPositionUnread.code(),
                |outcome| {
                    outcome
                        .stage(ExecutionKernelLocation::SelectScanDecide)
                        .position_index(position_index)
                        .viewport_index(viewport_index)
                },
            ));
        }
        let viewport_index = u32_of(self.viewports.len().saturating_sub(1));
        let spacing = self.scan.track.spacing;
        let columns = usize::try_from(spacing.columns).unwrap_or(usize::MAX);
        let rows = self.rows();
        for (row_index, row) in rows.iter().enumerate() {
            let last = row_index + 1 == rows.len();
            if !before_area(self.row_axis(row)) {
                continue;
            }
            if row.len() > columns || (!last && row.len() < columns) {
                return Err(instance_missing(
                    ExecutionKernelLocation::SelectScanDecide,
                    viewport_index,
                    ScanSpacingFailure::RowShort,
                    None,
                    Some((u32_of(row.len()), spacing.columns)),
                ));
            }
        }
        for row in &rows {
            let crosses = row
                .iter()
                .map(|&index| self.positions[index].rect.cross)
                .collect::<Vec<_>>();
            let lead = crosses
                .first()
                .map(|first| first - self.geometry.band.cross);
            let lead_failure = lead.filter(|lead| *lead > i64::from(spacing.max_cross_lead_px));
            let gap_failure = crosses
                .windows(2)
                .map(|pair| pair[1] - pair[0])
                .find(|gap| *gap > i64::from(spacing.max_cross_gap_px));
            if let Some(gap) = lead_failure.or(gap_failure) {
                return Err(instance_missing(
                    ExecutionKernelLocation::SelectScanDecide,
                    viewport_index,
                    ScanSpacingFailure::CrossGap,
                    Some(gap),
                    None,
                ));
            }
        }
        Ok(if stop.is_some() {
            ScanEnd::EarlyStopped
        } else {
            ScanEnd::Covered
        })
    }

    /// The early-stop test at a coverage viewport (S0 §3.3), when the scan declares it. *S* is
    /// the best member score so far; with no member the scan never stops early. *U*ᵤ is the
    /// largest bound over the unknown positions so far, each bounded at its Known identity, or
    /// over the whole domain without one; *U*ₙ is the bound over the whole domain for the
    /// positions not yet seen. The test holds when *S* > *U*ᵤ, and *S* > *U*ₙ or *S* = *U*ₙ with
    /// `candidate_id lowest_first` as the policy's first tie-break key.
    fn early_stop_holds(&self) -> Result<bool, ContainedTaskError> {
        let Some(stop) = &self.early_stop else {
            return Ok(false);
        };
        let Some(best) = self
            .positions
            .iter()
            .filter_map(|position| match &position.state {
                PositionState::Fixed {
                    verdict: Some(Verdict::Member { score_milli }),
                    ..
                } => *score_milli,
                _ => None,
            })
            .max()
        else {
            return Ok(false);
        };
        let best = Bound::Max(best);
        let mut unknown = Bound::None;
        for position in &self.positions {
            let is_unknown = match &position.state {
                PositionState::Unread => false,
                PositionState::Incomplete | PositionState::Contradicted => true,
                PositionState::Fixed { verdict, .. } => !matches!(
                    verdict,
                    Some(Verdict::Member { .. } | Verdict::GatedOut | Verdict::StaticTableDrop)
                ),
            };
            if !is_unknown {
                continue;
            }
            let identities = position.identity.as_ref().map_or_else(
                || stop.identities.clone(),
                |identity| vec![identity.clone()],
            );
            let bound = upper_bound_with_tables(
                self.policy()?,
                self.tables,
                self.facts,
                self.now_unix_ms,
                &identities,
                &stop.field_domains,
            )
            .map_err(|error| {
                ContainedTaskError::with_detail(
                    ExecutionKernelCode::SelectionEvaluationFailed.code(),
                    error.to_string(),
                )
            })?;
            unknown = unknown.max(Bound::from(bound));
        }
        Ok(best > unknown
            && (best > stop.unseen || (best == stop.unseen && stop.first_key_lowest_id)))
    }

    /// The session's account for a dry run (and, with SEL-L4b, for the record).
    pub(super) fn summary(&self, end: Option<&ScanEnd>) -> ScanDryRun {
        let coverage = match end {
            None | Some(ScanEnd::RowsExceeded) => ScanCoverageState::Incomplete,
            Some(ScanEnd::Aborted { coverage, .. }) => *coverage,
            Some(ScanEnd::Covered) => ScanCoverageState::Complete,
            Some(ScanEnd::EarlyStopped) => ScanCoverageState::EarlyStopped,
        };
        let mut members = Vec::new();
        let mut unknown = Vec::new();
        let mut gated_out = Vec::new();
        for position in &self.positions {
            let content_rect = position.rect;
            match &position.state {
                PositionState::Fixed {
                    viewport,
                    verdict: Some(Verdict::Member { score_milli }),
                    ..
                } => members.push(ScanDryRunMember {
                    position_index: position.index,
                    content_axis_px: content_rect.axis,
                    cross_px: content_rect.cross,
                    fixed_viewport: *viewport,
                    identity: position.identity.clone().unwrap_or_default(),
                    score_milli: *score_milli,
                }),
                // Workflow #357 DB-2: as the record lists it, a candidate without a score.
                PositionState::Fixed {
                    viewport,
                    verdict: Some(Verdict::StaticTableDrop),
                    ..
                } => members.push(ScanDryRunMember {
                    position_index: position.index,
                    content_axis_px: content_rect.axis,
                    cross_px: content_rect.cross,
                    fixed_viewport: *viewport,
                    identity: position.identity.clone().unwrap_or_default(),
                    score_milli: None,
                }),
                PositionState::Fixed {
                    verdict: Some(Verdict::GatedOut),
                    ..
                } => gated_out.push(position.identity.clone().unwrap_or_default()),
                PositionState::Unread => {}
                // Workflow #428 S168-LK: a list reading evaluates nothing, so it has neither a
                // member nor an unknown position of a select. Workflow #503 LIST-A3: it answers
                // every position it read itself (`Self::list_positions`), the ones it could not
                // read with a cause of the dry run's own, which tells a column that changed from a
                // read passed over beside one that was not.
                _ if self.policy.is_none() => {}
                state => {
                    let cause = match state {
                        PositionState::Contradicted => ScanUnknownCause::Contradicted,
                        PositionState::Fixed {
                            verdict: Some(Verdict::UnknownDropped),
                            ..
                        } => ScanUnknownCause::UnknownDropped,
                        _ if position.identity.is_some() => ScanUnknownCause::FeatureUnread,
                        _ => ScanUnknownCause::IdentityUnread,
                    };
                    unknown.push(ScanDryRunUnknown {
                        position_index: position.index,
                        content_axis_px: content_rect.axis,
                        cross_px: content_rect.cross,
                        first_read_viewport: position.first_read_viewport.unwrap_or_default(),
                        cause,
                        identity: position.identity.clone(),
                        identity_unknown: position
                            .identity
                            .is_none()
                            .then_some(position.identity_unknown)
                            .flatten(),
                    });
                }
            }
        }
        gated_out.sort();
        ScanDryRun {
            coverage,
            start: self.start,
            extent_px: self
                .viewports
                .iter()
                .map(|viewport| viewport.offset + self.geometry.frame_axis)
                .max(),
            viewports: self
                .viewports
                .iter()
                .map(|viewport| ScanDryRunViewport {
                    motion: viewport.motion,
                    frame_id: viewport.frame_id,
                    content_offset_px: viewport.offset,
                    tracked_instances: viewport.tracked,
                    readable_instances: viewport.readable,
                    unknown_instances: viewport.unknown,
                    end_check: viewport.end_check,
                    suppressed_instances: viewport.suppressed,
                })
                .collect(),
            rewind_viewports: self.rewind_viewports,
            positions: u32_of(self.positions.len()),
            members,
            unknown,
            gated_out,
            decision: match end {
                Some(ScanEnd::Aborted { decision, .. }) => Some(decision.as_ref().clone()),
                _ => None,
            },
        }
    }
}

fn start_unconfirmed(viewport_index: u32) -> ContainedTaskError {
    ContainedTaskError::valued(
        ExecutionKernelCode::SelectionScanStartUnconfirmed.code(),
        |outcome| {
            outcome
                .stage(ExecutionKernelLocation::SelectScanStart)
                .viewport_index(viewport_index)
        },
    )
}

fn bounds_exceeded(
    stage: ExecutionKernelLocation,
    bound: ScanBound,
    limit_count: u32,
) -> ContainedTaskError {
    ContainedTaskError::valued(
        ExecutionKernelCode::SelectionScanBoundsExceeded.code(),
        |outcome| {
            outcome
                .stage(stage)
                .scan_bound(bound)
                .limit_count(limit_count)
        },
    )
}

fn instance_missing(
    stage: ExecutionKernelLocation,
    viewport_index: u32,
    failure: ScanSpacingFailure,
    gap_px: Option<i64>,
    counts: Option<(u32, u32)>,
) -> ContainedTaskError {
    ContainedTaskError::valued(
        ExecutionKernelCode::SelectionScanInstanceMissing.code(),
        |outcome| {
            let outcome = outcome
                .stage(stage)
                .viewport_index(viewport_index)
                .scan_spacing_failure(failure);
            let outcome = match gap_px {
                Some(gap_px) => outcome.gap_px(gap_px),
                None => outcome,
            };
            match counts {
                Some((count, limit_count)) => outcome.count(count).limit_count(limit_count),
                None => outcome,
            }
        },
    )
}

/// What a scan session read: the coverage it reached, its coverage viewports, the members it
/// fixed, the positions it could not read and the gated-out identities, in content coordinates
/// (Workflow #308 SEL-L3). `decision` is the evaluator's abort, when the session ended on one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScanDryRun {
    pub coverage: ScanCoverageState,
    pub start: Option<ScanStartEvidence>,
    pub extent_px: Option<i64>,
    pub viewports: Vec<ScanDryRunViewport>,
    pub rewind_viewports: u32,
    pub positions: u32,
    pub members: Vec<ScanDryRunMember>,
    pub unknown: Vec<ScanDryRunUnknown>,
    pub gated_out: Vec<String>,
    pub decision: Option<SelectionDecision>,
}

/// One coverage viewport of a scan. Since 0.12.206 `suppressed_instances`, for a layout that declares
/// `instance_suppress_iou_milli` only: how many anchor matches of the viewport's frame that took out
/// before its instances were numbered (`contracts/resource-readings.md`, "Offline"); no record
/// carries it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ScanDryRunViewport {
    pub motion: ScanViewportMotion,
    pub frame_id: Option<FrameId>,
    pub content_offset_px: i64,
    pub tracked_instances: u32,
    pub readable_instances: u32,
    pub unknown_instances: u32,
    pub end_check: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suppressed_instances: Option<u32>,
}

/// One member: a position whose first complete reading the evaluator ranked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScanDryRunMember {
    pub position_index: u32,
    pub content_axis_px: i64,
    pub cross_px: i64,
    pub fixed_viewport: u32,
    pub identity: String,
    pub score_milli: Option<i64>,
}

/// One position that was read but has no fixed Known reading.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScanDryRunUnknown {
    pub position_index: u32,
    pub content_axis_px: i64,
    pub cross_px: i64,
    pub first_read_viewport: u32,
    pub cause: ScanUnknownCause,
    pub identity: Option<String>,
    pub identity_unknown: Option<CandidateUnknownReason>,
}

/// Workflow #463 K-R3a: a scan select dry-run as far as its decision (`dry_run_scan_decide`): the
/// session's account as [`dry_run_scan`] gives it, the decision `Decide` took (the evaluator's
/// abort, when that ended the scan), the unknown-instance check of S0 §3.2 as the step's record
/// carries it, and the chosen member when the decision selected one member and nothing blocks it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScanDryRunDecided {
    pub scan: ScanDryRun,
    pub decision: SelectionDecision,
    pub unknown_check: TaskSelectionUnknownCheck,
    pub chosen: Option<ScanDryRunMember>,
}

#[cfg(test)]
impl ScanDeclaration {
    /// A declaration for the gate tests outside this module.
    pub(super) fn for_test(value: serde_json::Value) -> Self {
        serde_json::from_value(value).expect("scan declaration")
    }
}

#[cfg(test)]
impl ScanSession<'_> {
    /// Workflow #392 DA-2b-S: the tracking area and the readable band the session measures its
    /// viewports by, each as `[x, y, width, height]` in frame pixels, for the gate tests.
    pub(super) fn geometry_for_test(&self) -> ([i64; 4], [i64; 4]) {
        let back = |rect: AxisRect| match self.scan.axis {
            ScanAxis::Vertical => [rect.cross, rect.axis, rect.cross_extent, rect.axis_extent],
            ScanAxis::Horizontal => [rect.axis, rect.cross, rect.axis_extent, rect.cross_extent],
        };
        (back(self.geometry.area), back(self.geometry.band))
    }

    /// SETTLE-PAIR: whether two captures' instance rectangles give the same core anchor set, as
    /// the settle judges them, for the gate tests.
    pub(super) fn same_core_anchors_for_test(
        &self,
        previous: &[CandidateRect],
        current: &[CandidateRect],
    ) -> bool {
        self.same_core_anchors(previous, current)
    }

    /// SEL-L4b's alignment of a return frame against the content map, for the gate tests.
    pub(super) fn align_return_for_test(
        &self,
        reading: &ScanReading,
        last: i64,
        toward_start: bool,
        reposition: bool,
    ) -> Result<i64, ContainedTaskError> {
        let window = self.return_window(last, toward_start, reposition);
        self.align_to_content_map(
            reading,
            &window,
            ExecutionKernelLocation::SelectScanAlign,
            0,
        )
    }
}
