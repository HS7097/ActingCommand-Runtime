// SPDX-License-Identifier: AGPL-3.0-only

//! #517 LOOK (`contracts/lab-two-entries.md` §9.3, "A look"): the screen after a plain press of
//! `tap`, `swipe` or `long-tap --look`, or one frame of `frame --look`, taken until it is still,
//! with no recording: the recording's after loop without its lock and its session.
//!
//! - **The loop** is the recording's own (`recording_api::capture_until_still`, with the timing
//!   `recording_api::AfterTiming` reads from the request): the first capture `after_ms` after the
//!   start, then one every `interval_ms` until the screen has not changed for `still_ms` by the
//!   Runtime's one frame-change measure, or the bound `still_max_ms` (at most `1 + still_max_ms /
//!   interval_ms` captures); `still_ms` 0 takes the first capture untested. The request is checked
//!   first, as the recording checks its own (`record_after_capture_check`): its ranges are the
//!   recording's.
//! - **The captures** come through [`RecordFramePorts`], the caller's clock and one frame through
//!   the Runtime as the recording takes it; actinglab's gives the Runtime's, which also releases
//!   each frame's Lab pin, a test gives fakes. Only the last capture's PNG is kept.
//! - **A capture after the first that fails** ends the loop: the last capture taken is the frame,
//!   the answer says the loop did not finish, and the capture's error is kept for the caller.

use crate::recording_api::{
    AfterLoop, AfterTiming, capture_until_still, record_after_capture_check, whole_ms,
};
use crate::{AfterCapture, AfterCaptureRecord, RecordFramePorts};
use actingcommand_contract::{LabError, LabResult};
use actingcommand_recognition::Scene;
use actingcommand_recognition::color_digest::{ColorDigest, frame_change_digest};
use std::time::Duration;

/// #517 LOOK: what a look took: the last capture's PNG, how the screen was taken (the
/// recording's record of an after loop: `after_ms`, `interval_ms`, `still_ms`, `still_max_ms`,
/// `still`, `waited_ms`, `captures`, and `unfinished` when a capture after the first stopped it;
/// its `kept` is the captures before the last), and the error of the capture that stopped it.
#[derive(Debug)]
pub struct LookTaken {
    pub png: Vec<u8>,
    pub record: AfterCaptureRecord,
    pub stopped_by: Option<LabError>,
}

/// #517 LOOK: the screen taken as `after` says, through `ports`: the request checked first
/// (`validation_failed` with `details{argument, reason: "range", ...}`, nothing waited for or
/// captured), the wait `after_ms`, the first capture, then, unless `still_ms` is 0, the
/// recording's loop until the screen is still or the bound is reached. `waited_ms` counts from the
/// start of the look to the start of the last capture. A first capture that fails answers its own
/// error; a later one that fails ends the loop as [`LookTaken::stopped_by`].
pub fn look_after(ports: &mut impl RecordFramePorts, after: &AfterCapture) -> LabResult<LookTaken> {
    record_after_capture_check(after)?;
    let (interval_ms, still_ms, timing) = AfterTiming::of(after);
    let started = ports.elapsed();
    ports.wait(Duration::from_millis(after.after_ms));
    let first_start = ports.elapsed();
    let (first, first_digest) = look_capture(ports, still_ms > 0)?;
    let mut taken = AfterLoop {
        first_start,
        last: (first_start, first),
        captures: 1,
        digests: first_digest
            .map(|digest| (first_start, digest))
            .into_iter()
            .collect(),
    };
    let (still, stopped_by) = if still_ms == 0 {
        (None, None)
    } else {
        match capture_until_still(ports, &timing, &mut taken, |ports| {
            look_capture(ports, true)
        }) {
            Ok(still) => (Some(still), None),
            Err(error) => (None, Some(error)),
        }
    };
    let AfterLoop {
        last: (last_start, png),
        captures,
        ..
    } = taken;
    Ok(LookTaken {
        png,
        record: AfterCaptureRecord {
            after_ms: after.after_ms,
            interval_ms: Some(interval_ms),
            still_ms: Some(still_ms),
            still_max_ms: after.still_max_ms,
            still,
            waited_ms: whole_ms(last_start.saturating_sub(started)),
            captures,
            kept: captures - 1,
            unfinished: stopped_by.is_some(),
        },
        stopped_by,
    })
}

/// #517 LOOK: one capture through `ports`: its PNG and, when the loop tests stillness
/// (`digests`), its frame-change digest, taken as the kernel's still waits take it
/// (`frame_change_digest` of the whole frame). A frame that cannot be read is a device error.
fn look_capture(
    ports: &mut impl RecordFramePorts,
    digests: bool,
) -> LabResult<(Vec<u8>, Option<ColorDigest>)> {
    let png = ports.capture()?.frame.png;
    if !digests {
        return Ok((png, None));
    }
    let digest = Scene::from_png(&png)
        .map_err(|error| error.to_string())
        .and_then(|scene| frame_change_digest(&scene, None).map_err(|error| error.to_string()))
        .map_err(|error| {
            LabError::device(format!(
                "failed to read the frame for the frame-change measure: {error}"
            ))
        })?;
    Ok((png, Some(digest)))
}

/// #517 LOOK: the warnings a look's answer holds for how its screen was taken: `after_not_still`
/// when the stillness test reached its bound without a still screen, as the recording's answer
/// holds it (`record_after_warnings`).
pub fn look_warnings(taken: &LookTaken) -> Vec<String> {
    crate::record_after_warnings(&taken.record)
}
