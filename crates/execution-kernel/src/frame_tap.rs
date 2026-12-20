// SPDX-License-Identifier: AGPL-3.0-only

//! The console's live view, slice S2 (since 0.12.182; the coordinator's rulings of 12-20;
//! `contracts/live-view.md`, "Where the frames come from"): the frame tap. Every frame any owner
//! of a session takes (a run, a Lab operation, a keyless observer) is handed to its session's tap
//! point by the session's worker the moment its backend gave it, before the worker answers.
//!
//! - **No subscription.** The worker reads one atomic flag and goes on: nothing is copied,
//!   locked, counted or timed.
//! - **A subscription** is a mailbox the Runtime's live view hub hands the tap points of a
//!   device's applications. A mailbox takes one frame each time its gate is open and shuts the
//!   gate with it; the hub opens the gate again once the view's frame-rate cap allows the next
//!   frame. A frame that meets a shut gate is counted left out and not copied. A mailbox holds the
//!   latest frame only: one that replaces a frame not yet taken counts that frame left out.
//! - **A copy that fails** (its memory is not given) marks the mailbox failed and leaves the
//!   frame, the worker's answer and everything the work records as they are; the view that owns the
//!   mailbox ends. A panic inside the tap never leaves it either.
//!
//! The tap reads no clock, writes no record, keeps no frame anywhere but in a mailbox, and a
//! tapped frame's `Debug` shows sizes and never a pixel.

use actingcommand_contract::CaptureGeometryObservation;
use actingcommand_device::{Frame, PixelFormat};
use std::collections::BTreeMap;
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

/// Every application's tap point, by its alias; a point lives as long as the kernel. A leaf lock,
/// taken by a session's creation under the kernel's state lock and by the hub alone.
#[derive(Default)]
pub(crate) struct FrameTaps {
    points: Mutex<BTreeMap<String, Arc<FrameTapPoint>>>,
}

impl FrameTaps {
    /// The tap point of `instance_alias`, made the first time it is asked for.
    pub(crate) fn point(&self, instance_alias: &str) -> Arc<FrameTapPoint> {
        let mut points = self.points.lock().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(points.entry(instance_alias.to_owned()).or_default())
    }
}

/// One application's tap point: the mailboxes subscribed to the frames its session takes.
#[derive(Default)]
pub struct FrameTapPoint {
    /// Whether any mailbox is subscribed: the one thing the worker reads without a subscription.
    subscribed: AtomicBool,
    /// The subscribed mailboxes. A leaf lock but for each mailbox's own, taken under it.
    mailboxes: Mutex<Vec<Arc<FrameMailbox>>>,
}

impl FrameTapPoint {
    /// Subscribes `mailbox` (once, however often it is asked).
    pub fn subscribe(&self, mailbox: &Arc<FrameMailbox>) {
        let mut mailboxes = self
            .mailboxes
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if !mailboxes.iter().any(|held| Arc::ptr_eq(held, mailbox)) {
            mailboxes.push(Arc::clone(mailbox));
        }
        self.subscribed.store(true, Ordering::Release);
    }

    /// Unsubscribes `mailbox`. Once it returns, no frame of this point reaches the mailbox.
    pub fn unsubscribe(&self, mailbox: &Arc<FrameMailbox>) {
        let mut mailboxes = self
            .mailboxes
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        mailboxes.retain(|held| !Arc::ptr_eq(held, mailbox));
        self.subscribed
            .store(!mailboxes.is_empty(), Ordering::Release);
    }

    /// Whether any mailbox is subscribed now.
    pub fn is_subscribed(&self) -> bool {
        self.subscribed.load(Ordering::Acquire)
    }

    /// The worker's hand-over of `frame`, which the session of `instance_alias` took: without a
    /// subscription one atomic read and nothing else; with one, each subscribed mailbox whose gate
    /// is open gets a copy (one copy shared by all), and each other one counts the frame left out.
    /// Nothing here can fail the worker or change `frame`.
    pub(crate) fn offer(&self, instance_alias: &str, frame: &Frame) {
        if !self.subscribed.load(Ordering::Acquire) {
            return;
        }
        // A panic of the tap stays in the tap; a mailbox it poisoned ends its view.
        let _ = catch_unwind(AssertUnwindSafe(|| {
            self.offer_subscribed(instance_alias, frame);
        }));
    }

    fn offer_subscribed(&self, instance_alias: &str, frame: &Frame) {
        let Ok(mailboxes) = self.mailboxes.lock() else {
            return;
        };
        let mut copied: Option<Option<Arc<TappedFrame>>> = None;
        for mailbox in mailboxes.iter() {
            if !mailbox.take_gate() {
                mailbox.count_left_out(1);
                continue;
            }
            match copied.get_or_insert_with(|| TappedFrame::copy_of(instance_alias, frame)) {
                Some(tapped) => mailbox.put(Arc::clone(tapped)),
                None => mailbox.fail(),
            }
        }
    }
}

/// A copy of one frame a session took, for a live view: the alias of the application whose
/// session took it, its size, pixel format, pixels, capture time and capture geometry. Its
/// `Debug` shows sizes and never a pixel.
pub struct TappedFrame {
    pub session_alias: String,
    pub width: u32,
    pub height: u32,
    pub pixel_format: PixelFormat,
    pub pixels: Vec<u8>,
    pub captured_at: SystemTime,
    pub geometry: CaptureGeometryObservation,
}

impl TappedFrame {
    /// A copy of `frame`; `None` when the memory for its pixels is not given.
    fn copy_of(instance_alias: &str, frame: &Frame) -> Option<Arc<Self>> {
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(frame.pixels.len()).ok()?;
        pixels.extend_from_slice(&frame.pixels);
        Some(Arc::new(Self {
            session_alias: instance_alias.to_owned(),
            width: frame.width,
            height: frame.height,
            pixel_format: frame.pixel_format,
            pixels,
            captured_at: frame.captured_at,
            geometry: frame.geometry.clone(),
        }))
    }
}

impl fmt::Debug for TappedFrame {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TappedFrame")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("pixel_format", &self.pixel_format)
            .field("pixel_bytes", &self.pixels.len())
            .finish_non_exhaustive()
    }
}

/// What a mailbox held when the hub took from it.
#[derive(Debug, Default)]
pub struct MailboxTake {
    /// The latest frame, if one came since the last take.
    pub frame: Option<Arc<TappedFrame>>,
    /// Frames left out since the last take: met a shut gate, or replaced before they were taken.
    pub left_out: u64,
    /// A copy failed, or the mailbox's lock was poisoned: the view ends.
    pub failed: bool,
}

/// The slot of a mailbox.
#[derive(Default)]
struct MailboxSlot {
    frame: Option<Arc<TappedFrame>>,
    failed: bool,
    closed: bool,
}

/// One live view's mailbox: the gate the hub opens for the next frame, the latest frame, and the
/// frames left out.
#[derive(Default)]
pub struct FrameMailbox {
    gate: AtomicBool,
    left_out: AtomicU64,
    slot: Mutex<MailboxSlot>,
    changed: Condvar,
}

impl FrameMailbox {
    /// A mailbox with its gate shut.
    pub fn new() -> Self {
        Self::default()
    }

    /// Lets the next frame in.
    pub fn open_gate(&self) {
        self.gate.store(true, Ordering::Release);
    }

    /// Lets no frame in until the gate is opened again.
    pub fn shut_gate(&self) {
        self.gate.store(false, Ordering::Release);
    }

    /// Whether the gate is open now.
    pub fn gate_open(&self) -> bool {
        self.gate.load(Ordering::Acquire)
    }

    /// Takes the gate for one frame: `true` when it was open (it is shut now).
    fn take_gate(&self) -> bool {
        self.gate.swap(false, Ordering::AcqRel)
    }

    fn count_left_out(&self, frames: u64) {
        let _ = self
            .left_out
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |left| {
                Some(left.saturating_add(frames))
            });
    }

    fn lock_slot(&self) -> Option<MutexGuard<'_, MailboxSlot>> {
        self.slot.lock().ok()
    }

    /// Puts `frame` in, replacing a frame not taken yet (counted left out); a closed mailbox
    /// counts it left out instead.
    fn put(&self, frame: Arc<TappedFrame>) {
        let Some(mut slot) = self.lock_slot() else {
            return;
        };
        if slot.closed {
            drop(slot);
            self.count_left_out(1);
            return;
        }
        if slot.frame.replace(frame).is_some() {
            self.count_left_out(1);
        }
        drop(slot);
        self.changed.notify_all();
    }

    /// Marks the mailbox failed: a copy for it could not be made.
    fn fail(&self) {
        if let Some(mut slot) = self.lock_slot() {
            slot.failed = true;
        }
        self.changed.notify_all();
    }

    /// Takes the latest frame and the frames left out since the last take.
    pub fn take(&self) -> MailboxTake {
        let left_out = self.left_out.swap(0, Ordering::AcqRel);
        match self.lock_slot() {
            Some(mut slot) => MailboxTake {
                frame: slot.frame.take(),
                left_out,
                failed: slot.failed,
            },
            None => MailboxTake {
                frame: None,
                left_out,
                failed: true,
            },
        }
    }

    /// Waits at most `timeout` for a frame, a failure or the close; returns at once when one is
    /// there already.
    pub fn wait(&self, timeout: Duration) {
        let Some(slot) = self.lock_slot() else {
            return;
        };
        if slot.frame.is_some() || slot.failed || slot.closed {
            return;
        }
        let _ = self.changed.wait_timeout_while(slot, timeout, |slot| {
            slot.frame.is_none() && !slot.failed && !slot.closed
        });
    }

    /// Closes the mailbox: the gate shut, every later frame counted left out, the waiting writer
    /// woken. What it held is taken with the frames left out.
    pub fn close(&self) -> MailboxTake {
        self.shut_gate();
        if let Some(mut slot) = self.lock_slot() {
            slot.closed = true;
        }
        self.changed.notify_all();
        self.take()
    }

    /// Whether the mailbox is closed.
    pub fn is_closed(&self) -> bool {
        self.lock_slot().is_none_or(|slot| slot.closed)
    }
}

impl fmt::Debug for FrameMailbox {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FrameMailbox")
            .field("gate_open", &self.gate_open())
            .field("left_out", &self.left_out.load(Ordering::Acquire))
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for FrameTapPoint {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FrameTapPoint")
            .field("subscribed", &self.is_subscribed())
            .finish_non_exhaustive()
    }
}
