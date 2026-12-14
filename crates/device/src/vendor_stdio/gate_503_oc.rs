// SPDX-License-Identifier: AGPL-3.0-only

//! #503 OPEN-CAUSE (0.12.110): a paired open that failed before the session wrote its own report
//! named no step (`capture_open_cause` `other`). Three of its steps take the process-wide vendor
//! gate: the worker's library load, its connection and its resolution probe. This test holds the
//! real gate as another vendor library call does: a call that waits past its bound is refused with
//! the wait that expired, and the paired open's probe step names that refusal `vendor_stdio_busy`,
//! with how long the step took. The step's time is given as the open measures it; nothing sleeps
//! or reads a clock. FOREIGN-WRITE: the wait is a call's begin (`resume`) on a session between two
//! calls; a session's start takes no gate any more.

use super::{VENDOR_STDIO_GATE_WAIT, VendorStdioSession, stdio_gate};
use crate::{CaptureOpenCause, DeviceWaitExpired, PairedOpenStep};
use std::time::Duration;

/// The bound of the call that waits at the held gate.
const SHORT_BOUND: Duration = Duration::from_millis(25);
/// How long the paired open's probe step took, as the open measured it.
const STEP_TIME: Duration = Duration::from_millis(3_100);
const PACKAGE: &str = "neutral.application";
const INSTANCE_INDEX: i64 = 3;

#[test]
fn oc_a_wait_at_the_held_redirect_past_its_bound_names_vendor_stdio_busy() {
    let mut session = VendorStdioSession::start(None).expect("a session between two calls");
    let holder = stdio_gate()
        .enter(VENDOR_STDIO_GATE_WAIT)
        .expect("another vendor library call holds the gate");
    let refused = session
        .resume_within(SHORT_BOUND)
        .expect_err("a call past its bound fails instead of beginning");
    drop(holder);
    assert!(!session.in_call(), "a call past its bound began");
    session.finish().expect("close the session");

    assert_eq!(
        refused.wait_expired(),
        Some(DeviceWaitExpired::VendorStdioGate),
        "{refused:?}"
    );
    let named = refused.with_paired_open_step(
        PairedOpenStep::Probe,
        STEP_TIME,
        Some(PACKAGE.to_owned()),
        Some(INSTANCE_INDEX),
    );
    let failure = named
        .capture_open_failure()
        .expect("the probe step names the failure");
    assert_eq!(failure.cause, CaptureOpenCause::VendorStdioBusy);
    assert_eq!(failure.elapsed, Some(STEP_TIME));
    assert_eq!(failure.application_id.as_deref(), Some(PACKAGE));
    assert_eq!(failure.instance_index, Some(INSTANCE_INDEX));
}
