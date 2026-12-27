// SPDX-License-Identifier: AGPL-3.0-only

//! The console's live view, slice S1 (since 0.12.181; the coordinator's rulings of 12-20;
//! `contracts/live-view-surface.md`): one local named shared memory surface per view, which the
//! Runtime writes and the console maps read-only. Layout v1 (`actingcommand.live-view.v1`) is a
//! 4 KiB header and three slots, each a slot header and an RGBA8 picture. A seqlock on each slot
//! and one on the header's status let a reader copy a whole frame or say that it read none this
//! beat, never a torn one.
//!
//! The crate knows nothing else of the Runtime: no request, subscription or frame source (those are
//! later slices), no record and no file. A surface is backed by the paging file and stands for no
//! file, so its frames live in memory only. Its name, `Local\ActingCommand.LiveView.<32 hexadecimal
//! digits>`, is minted from the operating system's random source and holds no alias, serial or
//! other device identity. Its security descriptor grants the current user `SECTION_MAP_READ` and
//! `SECTION_QUERY` alone, inherited by nothing: whoever opens it by name may only read, and write
//! access exists only on the handle its creation returned.
//!
//! Windows only, as the other crates whose implementation is Windows only: on another platform the
//! crate is empty. `unsafe` is allowed in one module only, `surface` (the section, its views and
//! its security descriptor).

#![cfg(windows)]
#![deny(unsafe_code)]
#![deny(unsafe_op_in_unsafe_fn)]

mod error;
mod frame;
pub mod layout;
mod name;
#[allow(
    unsafe_code,
    reason = "the section, its views and its security descriptor are Win32 calls on raw memory"
)]
mod surface;
mod words;

pub use error::{
    Inconsistency, LayoutMember, ReadError, SizeError, SurfaceError, SystemCall, WriteError,
};
pub use frame::{FrameGeometry, FrameMeta, ImageScale, LiveFrame};
pub use layout::{ImageBound, SurfaceSize};
pub use name::SurfaceName;
pub use surface::{
    FrameRead, HeaderRead, HeaderSnapshot, LatestMeta, MetaRead, NotRead, SurfaceReader,
    SurfaceSpec, SurfaceWriter,
};
pub use words::{
    EndWord, FpsCapReason, FrameSource, PauseWord, PixelFormat, StateWord, UnknownWord, ViewState,
    ViewStatus, Vocabulary,
};

// Test-only: the console's live view, slice S1 (the coordinator's rulings of 12-20).
#[cfg(test)]
mod gate_live_view_s1;
// Test-only: the console's live view, the Lab's probe (since 0.12.183): the latest frame's members
// read without its picture, and not read while the writer is in its slot.
#[cfg(test)]
mod gate_live_view_probe;
// Test-only: the run a frame is of (since 0.12.198): a slot's `run_id` and `frame_id`.
#[cfg(test)]
mod gate_live_view_run;
