// SPDX-License-Identifier: AGPL-3.0-only

//! The console's live view, slice S6 (since 0.12.185; the coordinator's rulings of 12-20 on S6;
//! `contracts/live-view.md`, "The managed stream"): a stream of a device opened for the live views
//! alone, beside whatever backend captures for the work. What opens one hands two things: the
//! read-only handle the views read ([`LiveStream`]), and its owner ([`DisplayStream`]), which says
//! why the stream stopped by itself and closes it.
//!
//! - **For the views alone.** The owner gives no frame and takes no input: nothing that captures,
//!   recognises or records can be handed one.
//! - **A close that is not clean stays with its owner** (item 6). [`DisplayStream::close`] answers
//!   how many of the stream's resources it could not confirm closed, and a later call tries those
//!   again; it is no error of the application, whose capture and input it does not touch.
//! - **No text of the device leaves here.** A failure is a code and the step it failed at.

use super::LiveStream;
use crate::StreamCaptureCode;
use actingcommand_contract::outcome::Location;

/// What a stream opened for the views asks of its server; everything else is as the stream a
/// capture opens (item 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayStreamSettings {
    /// Bits a second.
    pub video_bit_rate: u32,
    /// The most frames a second the server encodes.
    pub max_fps: u32,
}

/// Why a stream did not open or stopped by itself: the code, and the step it failed at when one
/// is known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayStreamFault {
    pub code: StreamCaptureCode,
    pub step: Option<Location>,
}

/// The owner of a stream opened for the views, or of what a close of it could not confirm.
pub trait DisplayStream: Send {
    /// Why the stream stopped by itself; `None` while it lives and once it was closed.
    fn fault(&mut self) -> Option<DisplayStreamFault>;

    /// Closes the stream, whose handle answers from then on that it ended, and tries again what an
    /// earlier close could not confirm. Returns how many of its resources are not confirmed
    /// closed: at 0 nothing of it is left and the owner may be dropped.
    #[must_use]
    fn close(&mut self) -> u16;
}

/// A stream just opened for the views.
pub struct OpenedDisplayStream {
    /// What the views read.
    pub stream: LiveStream,
    pub owner: Box<dyn DisplayStream>,
}

/// An open that failed, closed again: `remaining` is how many of its resources are not confirmed
/// closed (0 when all are), `left` the owner that tries them again, if any can: a command of the
/// open that was not seen to end is counted with none.
pub struct DisplayStreamOpenFailure {
    pub fault: DisplayStreamFault,
    pub remaining: u16,
    pub left: Option<Box<dyn DisplayStream>>,
}
