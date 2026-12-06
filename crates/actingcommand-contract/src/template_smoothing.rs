// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #392 RM-1 (the coordinator's rulings of 12-06; `contracts/display-adapter.md` section
//! 8, "A second comparison on a resampled frame"): the evidence of a template comparison that
//! reached its bar only on its second comparison, both sides smoothed, on a frame the display
//! adapter's frame gate resampled.
//!
//! A template is first compared as it always was. On a resampled frame, one that did not reach its
//! bar (its threshold less the instance's template allowance) is compared once more by the same
//! search, the region's gray plane and the template each smoothed by one fixed Gaussian, a template
//! compared at a fixed place in its region widened by a pixel on each side; the match counts when
//! it reaches the same bar, and its evaluation's score and box are that comparison's. Only such an
//! evaluation records this evidence (ledger revision 13): one that reached its bar the first time,
//! or reached it neither time, records none and keeps its bytes.

use serde::{Deserialize, Serialize};

/// Workflow #392 RM-1: how a template evaluation's match was found on its second comparison: the
/// kernel's σ and the factor the scene was read at, each in thousandths (σ 1000: one pixel of the
/// scene; 1000: as the frame gate resampled it, the one factor of this release), and how far the
/// box lies outside the template's own search region, in pixels of the scene: `dx` and `dy` are
/// 0 along an axis where the box lies inside the region, negative by the pixels it starts before
/// it, positive by the pixels it ends past it. Only the region of a template compared at a fixed
/// place is widened, so only such a box lies outside, by one pixel at most.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemplateSmoothingEvidence {
    pub sigma_milli: u32,
    pub scale_milli: u32,
    pub dx: i32,
    pub dy: i32,
}
