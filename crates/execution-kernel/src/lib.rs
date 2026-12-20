// SPDX-License-Identifier: AGPL-3.0-only

//! Daemon-owned execution sessions plus pure task and probe decision planning.
//!
//! Clients never receive backend objects. The resident Runtime owns this kernel and invokes it
//! only after scheduler admission and fencing.

#![forbid(unsafe_code)]

mod bundle;
mod codes;
mod contained_task;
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
    ExternalRunStage, GuardProblem, LoadingEventKind, ProgramProblem,
};
pub use contained_task::*;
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
