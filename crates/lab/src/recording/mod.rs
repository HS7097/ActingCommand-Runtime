// SPDX-License-Identifier: AGPL-3.0-only

//! Lab recording core (Workflow #336): the recording state kept in the Lab state directory
//! next to the `record` command file, the six mark families with their mark-time
//! self-test, steps by serial index with transitions and remediation, the `--record`
//! frame and click hooks, the per-instance recording lock (R20), and the `linear_steps`
//! package `record stop` generates with its self-checks (L4). The ActingLab CLI only parses
//! arguments and prints these results; nothing here touches the ledger.

// LINEAR-AGAIN: a block of a stopped recording's path gone through again when a round of it did
// not take.
pub(crate) mod again;
// Workflow #449 REC-ARCH: a recording ended as material only, reopened later.
pub(crate) mod archive;
// #463 S2-13: the stored frames just before and just after one step's press, read on request.
pub(crate) mod around;
// #463 S2-5: boxes drawn on a step's primary frame, a region to recognize by or a region to press.
pub(crate) mod boxes;
// #463 S2-10: the regression cases `record stop` writes beside its package, each run first.
pub(crate) mod cases;
// #482 S1: the checks a select gives each card besides its name, and `--name-contains`.
pub(crate) mod checks;
pub(crate) mod container;
pub(crate) mod crosscheck;
// #463 R2: a screen that ends the business another way after the last press, taken by a stopped
// recording from a frame.
pub(crate) mod ending;
// #463 S2-8': the swipes recorded before a press folded into one scrolling search, and unfolded.
pub(crate) mod fold;
pub(crate) mod follow;
pub(crate) mod frames;
pub(crate) mod generate;
// #463 S1-7: what a recording holds (the instance's scheduling pause), as its session header keeps
// it, and what `record status` shows of it.
pub(crate) mod hold;
// LINEAR-IDENTITY: a mark of the step after a select step that reads the select's choice back.
pub(crate) mod identity;
// #463 R4: an optional step a stopped recording inserts after one of its steps, from a frame.
pub(crate) mod inserted;
// #463 KR-1: a step that presses the back key in place of a click, declared after the fact.
pub(crate) mod key;
pub(crate) mod lock;
// #506 T3: a bounded loop a stopped recording declares over steps of its path.
pub(crate) mod looped;
pub(crate) mod marks;
pub(crate) mod model;
// #463 RM-1: a template mark whose score lies nearer its threshold than a bound, on the side a
// self-check of `record stop` needs it on.
pub(crate) mod near;
// #463 S2-2: a copy of a stored frame with a press and the declared boxes drawn on it; #463 S1-R:
// and a ruler under them.
pub(crate) mod preview;
// #463 S2-1: everything a recording still lacks before `record stop` can make its package.
pub(crate) mod ready;
// #463 S2-2: each step of a recording as the screen before, the press and the screen after.
pub(crate) mod review;
// #463 S2-9a: a choice in a list read across its screens to its end, the swipes folded into it.
pub(crate) mod scan;
// #463 R1: a step that chooses in a list of fixed slots by the name read in each slot.
pub(crate) mod select;
pub(crate) mod steps;
pub(crate) mod store;

pub use archive::{
    ArchiveCopyFrames, record_archive, record_archive_copy, record_archive_warnings, record_reopen,
};
pub use around::{
    RecordFramesFrame, RecordFramesOutcome, RecordFramesPress, RecordFramesPressFrame,
    RecordFramesRequest, RecordFramesWarning, record_frames,
};
// #482 S1: `record mark --name-contains <text>` expands into the select's wanted names.
pub use checks::expand_name_contains;
// #463 SC-1 fix round 1: the warning `record_select_page_passes_after_press`.
pub use crosscheck::SelectPagePassesAfterPress;
pub use hold::{
    LAB_RECORDING_HOLD_PREFIX, LAB_RECORDING_WARNING_HOLD_UNREAD,
    LAB_RECORDING_WARNING_INSTANCE_NOT_HELD, LAB_RECORDING_WARNING_NO_RUNTIME_LISTENING,
    LAB_RECORDING_WARNING_REPLACED_HEADER_UNREAD, RecordingHold, RecordingHoldFound,
    RecordingHoldState, RecordingHoldView, record_hold_status,
};
pub use lock::RecordingLock;
pub use model::*;
// #463 RM-1: the warning `record_template_near_threshold` and where its judgement is.
pub use near::{NearThresholdAt, TemplateNearThreshold};
// #463 S1-R: the ruler a copy of a stored frame may carry, and what the answer says of it. #517
// SHEET: the built-in digits, which actinglab writes a sheet's times in.
pub use preview::{DIGITS, PreviewRuler, RulerView};
pub use ready::{
    PressPointOnly, ReadyCheckRun, ReadyDetails, ReadyItem, ReadyMark, ReadyOptionConflict,
    ReadySources, ReadyWarningItem, RecordReadyOutcome,
};
pub use review::{
    RecordReviewAfter, RecordReviewBetween, RecordReviewFrame, RecordReviewOutcome,
    RecordReviewPress, RecordReviewRequest, RecordReviewStep,
};
// #463 S2-8': a swipe folded into a press step's scrolling search, in that step's sheet.
pub use review::RecordReviewFolded;
// #463 S2-9a: a scrolling select's sheet in its step's `record review`; #463 S2-9b: what a run of
// it does when the wanted item is in no row.
pub use scan::{RecordReviewScan, ScanAbsentEnd, ScanWhenAbsent};
