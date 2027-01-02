// SPDX-License-Identifier: AGPL-3.0-only

//! Durable artifact storage and evidence export for the ActingCommand Runtime.
//!
//! This crate owns artifact bytes, hashes, retention metadata, frame buffering, and archive
//! generation. It emits typed event drafts through an injected sink and never owns the global
//! ledger writer, scheduler, Runtime lifecycle, or device backend.

#![forbid(unsafe_code)]

mod codes;
mod error;
#[cfg(feature = "evidence-archive")]
mod evidence_archive;
#[cfg(feature = "capture")]
mod exporter;
#[cfg(feature = "capture")]
mod frame_store;
mod kept;
#[cfg(feature = "capture")]
mod naming;
#[cfg(feature = "capture")]
mod pipeline;
mod store;
mod usage;
// Workflow #383 AO-2: the shared watermark arithmetic, outside the `capture` feature.
mod watermark;

pub use codes::{StoreCode, StoreLocation};
pub use error::*;
#[cfg(feature = "evidence-archive")]
pub use evidence_archive::*;
#[cfg(feature = "capture")]
pub use exporter::*;
#[cfg(feature = "capture")]
pub use frame_store::*;
pub use kept::{
    KEPT_DIRECTORY, KeptFileListing, KeptLeafListing, KeptMoves, LiveObjectListing, MaterialSize,
    list_kept_folders, list_live_frames, list_live_objects,
};
#[cfg(feature = "capture")]
pub use naming::*;
#[cfg(feature = "capture")]
pub use pipeline::*;
pub use store::*;
pub use usage::*;
pub use watermark::{
    WatermarkConfigError, WatermarkLines, WatermarkRatios, WatermarkTier, watermark_amount,
    watermark_tier,
};
