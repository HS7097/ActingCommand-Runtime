// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #386 SR-1 (scheduling model v1.4.2 §2.1): the observe-only retries of one
//! observation. An observation is one capture with its multi-frame sampling and recognition.
//! When its sampling runs past its window (`recognition_sample_deadline_exceeded`,
//! `candidate_sample_deadline_exceeded`), the same observation is made again in a new window,
//! never repeating an input, as many times as the step's pacing says
//! ([`super::StepPacing::sample_timeout_retries`]). Once the retries are spent the run ends with
//! the timeout's code and its `attempts` (the retries made), `timeout_ms` (the observation's
//! window) and `stage` (which observation). A retry whose new window can no longer hold the
//! recognition ends at that observation's own budget check, before any capture
//! (`recognition_sample_budget_insufficient`, `candidate_sample_budget_insufficient`, §2.1 item
//! 5). A retry is no failure and never reaches the recovery ladder (§2.1 item 7).
//!
//! #385 P-k (performance model v1.4.2 §5.4 item 1): beside them, the extra rounds of one wait
//! without an input ([`ExtraRounds`]): a wait that reached its limit starts one more full round
//! of captures, never an input, as many times as the step's stage says.

use super::{
    ContainedTaskError, ContainedTaskRunError, ContainedTaskRuntime, ContainedTaskTrace, PaceClock,
    StepPacing, budget_now,
};
use crate::ObservedFrame;
use crate::codes::{ExecutionKernelCode, ExecutionKernelLocation};
use actingcommand_contract::outcome::Outcome;
use std::time::{Duration, Instant};

/// #385 P-k (performance model v1.4.2 §5.4 item 1): the extra rounds one wait without an input
/// may still start, from its step's [`StepPacing::extra_wait_rounds`]. A wait that reached its
/// limit (budget clock) without a declared failure or a terminal page having ended it starts
/// another full round while one is left and the task's budget is not spent: a new limit of the
/// same length, the same interval, captures only, never an input. Each round started is told to
/// the runtime ([`ContainedTaskRuntime::observe_extra_wait_round`]); once they are spent the wait
/// ends as it does without them. The waits of a clicking retry take none
/// ([`Self::NONE`]), so a round never leads to another input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ExtraRounds {
    left: u32,
}

impl ExtraRounds {
    /// No extra round.
    pub(super) const NONE: Self = Self { left: 0 };

    /// The extra rounds the step's `pacing` gives one of its waits.
    pub(super) const fn of(pacing: StepPacing) -> Self {
        Self {
            left: pacing.extra_wait_rounds,
        }
    }

    /// Whether the wait starts another round now: one is left and, for a wait within a task,
    /// its `task_deadline` (a budget instant on the run's budget clock) has not passed. The
    /// caller starts the round's new limit itself. Without a round left nothing is read.
    pub(super) fn another<R: ContainedTaskRuntime>(
        &mut self,
        runtime: &mut R,
        task_deadline: Option<(PaceClock, Instant)>,
    ) -> bool {
        if self.left == 0 {
            return false;
        }
        if let Some((pace, deadline)) = task_deadline
            && budget_now(runtime, pace) >= deadline
        {
            return false;
        }
        self.left -= 1;
        runtime.observe_extra_wait_round();
        true
    }
}

/// The sampling timeouts an observe-only retry answers.
const TIMEOUTS: [ExecutionKernelCode; 2] = [
    ExecutionKernelCode::RecognitionSampleDeadlineExceeded,
    ExecutionKernelCode::CandidateSampleDeadlineExceeded,
];

/// The observe-only retries of one observation and how many were made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SampleRetries {
    left: u32,
    made: u32,
    stage: ExecutionKernelLocation,
}

impl SampleRetries {
    /// The retries the step's `pacing` gives an observation at `stage`.
    pub(super) const fn new(pacing: StepPacing, stage: ExecutionKernelLocation) -> Self {
        Self {
            left: pacing.sample_timeout_retries,
            made: 0,
            stage,
        }
    }

    /// After a failed observation whose window was `window`: `Ok(())` when it ended by a
    /// sampling timeout and a retry is left, so the caller opens a new window and observes
    /// again without any input; the failure otherwise. A sampling timeout whose retries are
    /// spent carries `attempts`, `timeout_ms` and `stage`.
    ///
    /// Workflow #411 B1 (follow-up BT-B1-FIX): a timeout that cut its observation's recognition
    /// short first closes that recognition on `runtime` as abandoned
    /// ([`ContainedTaskTrace::RecognitionAbandoned`]), its outcome the timeout with the retries
    /// made so far, `window` and the stage, so a retry's recognition never starts while it is
    /// open.
    pub(super) fn retry<R: ContainedTaskRuntime>(
        &mut self,
        runtime: &mut R,
        failure: ContainedTaskRunError<R::Error>,
        window: Duration,
    ) -> Result<(), ContainedTaskRunError<R::Error>> {
        let ContainedTaskRunError::Task(error) = failure else {
            return Err(failure);
        };
        let Some(code) = timeout_code(&error) else {
            return Err(error.into());
        };
        let outcome = self.timeout_outcome(code, window);
        if error.abandons_recognition() {
            runtime
                .record(ContainedTaskTrace::RecognitionAbandoned {
                    outcome: outcome.clone(),
                })
                .map_err(ContainedTaskRunError::Boundary)?;
        }
        if self.left == 0 {
            return Err(error.with_values(outcome).into());
        }
        self.left -= 1;
        self.made += 1;
        Ok(())
    }

    /// The outcome of `error` as the observation stands, for a record written before the retry
    /// is decided (a selection's confirmation): a sampling timeout with the retries made so
    /// far, `window` and the stage; any other failure as it is.
    pub(super) fn outcome(&self, error: &ContainedTaskError, window: Duration) -> Outcome {
        match timeout_code(error) {
            Some(code) if !error.has_values() => self.timeout_outcome(code, window),
            _ => error.outcome(),
        }
    }

    fn timeout_outcome(&self, code: ExecutionKernelCode, window: Duration) -> Outcome {
        Outcome::new(code)
            .attempts(self.made)
            .timeout_ms(window)
            .stage(self.stage)
    }
}

/// Whether `failure` is a sampling timeout of an observation.
pub(super) fn is_timeout<E>(failure: &ContainedTaskRunError<E>) -> bool {
    matches!(failure, ContainedTaskRunError::Task(error) if timeout_code(error).is_some())
}

/// #402 HS-5d (register §1.279): whether `failure` is an observation whose frames did not keep
/// one geometry (`recognition_sample_geometry_changed`), as when a paired Nemu session's display
/// moves from the main display to the application's between them (HS-5a D3). The arrival and
/// confirmation waits end that observation and go on; it is no sampling timeout and takes no
/// retry.
pub(super) fn is_geometry_change<E>(failure: &ContainedTaskRunError<E>) -> bool {
    matches!(
        failure,
        ContainedTaskRunError::Task(error)
            if error.code().as_str()
                == ExecutionKernelCode::RecognitionSampleGeometryChanged.as_str()
    )
}

/// Workflow #479 IOS-ENTRY (0.12.119; `contracts/display-adapter.md` section 8): whether
/// `failure` is the frame gate's refusal of a frame of the other orientation than the package's
/// (`display_map_unresolved`, `display_problem` `orientation_mismatch`, stage
/// `display_map_build`), as a phone shows while the application a `launch` or a `restart` started
/// has not yet turned the screen to its own orientation (the upright home screen, the launch's
/// passage). The arrival wait after such an application effect counts it as a frame that did not
/// confirm the step, as [`is_geometry_change`]'s; every other wait keeps ending the run on it, and
/// no other `display_problem` is taken so.
pub(super) fn is_turned_frame<E>(failure: &ContainedTaskRunError<E>) -> bool {
    use actingcommand_display_adapter::{DisplayCode, DisplayLocation, DisplayProblem};
    let ContainedTaskRunError::Task(error) = failure else {
        return false;
    };
    if error.code().as_str() != DisplayCode::MapUnresolved.as_str() {
        return false;
    }
    let outcome = error.outcome();
    let says = |key: &str, word: &str| {
        outcome.value(key).and_then(serde_json::Value::as_str) == Some(word)
    };
    says(
        "display_problem",
        DisplayProblem::OrientationMismatch.as_str(),
    ) && says("stage", DisplayLocation::MapBuild.as_str())
}

/// A calibration failure that another frame might remedy. The two callers also
/// require the immediately preceding application effect to have started the app.
pub(super) fn is_uncalibrated_capture<R: ContainedTaskRuntime>(
    failure: &ContainedTaskRunError<R::Error>,
) -> bool {
    matches!(
        failure,
        ContainedTaskRunError::NonfatalOperation(error) if R::capture_uncalibrated(error)
    )
}

/// Workflow #479 IOS-BLACK (since 0.12.135; `contracts/device-binding.md`, "The black picture"):
/// whether `failure` is a capture that saw no picture this time
/// ([`ContainedTaskRuntime::capture_saw_no_picture`]), which its runtime classified as nonfatal:
/// the backend refused the picture it took as no frame (an all-black picture), nothing of it is
/// unconfirmed and its session is kept. Fix round 1 (the coordinator's ruling 6 of 12-05): judged
/// here only, for an observation's first capture ([`FirstCapture`]).
fn is_no_picture<R: ContainedTaskRuntime>(failure: &ContainedTaskRunError<R::Error>) -> bool {
    matches!(
        failure,
        ContainedTaskRunError::NonfatalOperation(error) if R::capture_saw_no_picture(error)
    )
}

/// Workflow #479 IOS-BLACK fix round 1 (the coordinator's ruling 6 of 12-05;
/// `contracts/device-binding.md`, "The black picture"): the captures of one observation (one gated
/// capture with its samples, its frame and a reading's agreement frames after it, or one entry
/// frame), of which only the first may be marked as a capture that saw no picture: that first
/// capture is the frame a wait for a page awaits its page on. Each observation starts its own,
/// unmarked. [`Self::capture`] makes the observation's capture through it and marks the
/// observation only when that capture is its first and failed so ([`is_no_picture`]); such a
/// failure ends the observation at once, so the mark always belongs to the failure the
/// observation returns ([`Self::failed`]). A capture after the first that saw no picture is never
/// marked: it ends the run as every other failure does, its error and its class as the runtime
/// gave them.
///
/// EMPTY-CONFIRM (`contracts/selection-graph.md`, "Confirming a one-frame end"): an observation
/// may hold a frame captured before it ([`Self::holding`]), which its first capture takes instead
/// of capturing; that capture saw a picture, so the observation is never marked.
#[derive(Debug, Default)]
pub(super) struct FirstCapture {
    made: bool,
    saw_no_picture: bool,
    held: Option<(ObservedFrame, Instant)>,
}

impl FirstCapture {
    /// EMPTY-CONFIRM: an observation whose first capture is `frame`, whose capture started at
    /// `started` and is not recorded yet: the observation records it as its own.
    pub(super) fn holding(frame: ObservedFrame, started: Instant) -> Self {
        Self {
            held: Some((frame, started)),
            ..Self::default()
        }
    }

    /// EMPTY-CONFIRM: when the capture of the held frame started, while its first capture has
    /// not taken it yet; `None` otherwise.
    pub(super) fn held_since(&self) -> Option<Instant> {
        self.held.as_ref().map(|(_, started)| *started)
    }

    /// One capture of the observation, its failure classified as every capture's is; the held
    /// frame, when the observation holds one and this is its first capture.
    pub(super) fn capture<R: ContainedTaskRuntime>(
        &mut self,
        runtime: &mut R,
    ) -> Result<ObservedFrame, ContainedTaskRunError<R::Error>> {
        let first = !std::mem::replace(&mut self.made, true);
        if let Some((frame, _)) = self.held.take() {
            return Ok(frame);
        }
        runtime.capture().map_err(|error| {
            let failure = ContainedTaskRunError::operation::<R>(error);
            self.saw_no_picture = first && is_no_picture::<R>(&failure);
            failure
        })
    }

    /// `failure`, the observation's, with the observation's mark.
    pub(super) fn failed<E>(&self, failure: ContainedTaskRunError<E>) -> ObservationFailure<E> {
        ObservationFailure {
            failure,
            no_picture: self.saw_no_picture,
        }
    }
}

/// Workflow #479 IOS-BLACK fix round 1 (the coordinator's ruling 6 of 12-05): the failure of one
/// observation and whether it is its first capture that saw no picture ([`FirstCapture`]). A wait
/// for a page counts a marked one as a frame on which no awaited page passed and goes on in its
/// own window after its own pause, a window it spends ending the wait with the wait's own code;
/// nothing of it is compared, offered to the shared interrupt pages or kept. Every other caller
/// takes the failure as it is (`From`), and so does a wait for every unmarked one.
pub(super) struct ObservationFailure<E> {
    pub(super) failure: ContainedTaskRunError<E>,
    pub(super) no_picture: bool,
}

impl<E> From<ObservationFailure<E>> for ContainedTaskRunError<E> {
    fn from(observation: ObservationFailure<E>) -> Self {
        observation.failure
    }
}

/// The sampling timeout `error` is, if it is one.
fn timeout_code(error: &ContainedTaskError) -> Option<ExecutionKernelCode> {
    TIMEOUTS
        .into_iter()
        .find(|code| error.code().as_str() == code.as_str())
}
