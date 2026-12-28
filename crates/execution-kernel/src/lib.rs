// SPDX-License-Identifier: AGPL-3.0-only

//! Daemon-owned execution sessions plus pure task and probe decision planning.
//!
//! Clients never receive backend objects. The resident Runtime owns this kernel and invokes it
//! only after scheduler admission and fencing.

#![forbid(unsafe_code)]

mod bundle;
mod codes;
mod contained_task;
// Workflow #522 C1: the sweep of a display's factor, the Lab's layout probe's and the Runtime's
// first-run calibration's.
mod display_calibration;
// The console's live view, S6: the streams kept for the live views alone, apart from every session.
mod display_stream;
mod drive;
mod environment;
mod error;
mod failure_frames;
// The console's live view, S2: each frame a session takes, handed to the views of its device.
mod frame_tap;
mod kernel;
mod maintenance;
mod monitor;
mod offline;
mod online_observation;
mod planning;
mod provider;
mod readonly;
mod recovery;
mod run;
mod session;

pub use bundle::*;
pub use codes::{
    ConfirmationProblem, ExecutionKernelCode, ExecutionKernelLocation, ExternalHandshakeFailure,
    ExternalRunStage, GuardProblem, LoadingEventKind, ProgramProblem, StandbyProblem,
};
pub use contained_task::*;
pub use display_calibration::{
    CALIBRATION_DROP_MILLI, CALIBRATION_DROP_STEPS, CALIBRATION_HIGH_MILLI,
    CALIBRATION_LEVER_MILLI, CALIBRATION_REFINE_DIP_MILLI, CALIBRATION_REFINE_REACH_MILLI,
    CALIBRATION_STEPS_MILLI, CALIBRATION_TOLERANCE_PX, CalibrationFrame, CalibrationMark,
    CalibrationMatching, CalibrationMeasurement, CalibrationPlacement, CalibrationPlan,
    CalibrationPlanError, CalibrationPoint, CalibrationRefinement, CalibrationScoreError,
    CalibrationSweep, calibration_best, calibration_factor_limit, calibration_frame_range,
    calibration_layout, calibration_steps, calibration_window, sweep_calibration,
};
pub use display_stream::DisplayStreamFailure;
pub use drive::*;
pub use environment::*;
pub use error::*;
pub use failure_frames::*;
pub use frame_tap::{
    FrameMailbox, FrameTapPoint, LatestFrame, MailboxTake, TappedFrame, TappedGeometry,
};
pub use kernel::*;
pub use maintenance::*;
pub use monitor::*;
pub use offline::*;
pub use online_observation::*;
pub use planning::*;
pub use provider::*;
pub use readonly::*;
pub use recovery::*;
pub use run::*;
pub use session::*;

#[cfg(test)]
mod tests;
