// SPDX-License-Identifier: AGPL-3.0-only

//! The console's live view, slice S2 (since 0.12.182; the coordinator's rulings of 12-20, and of
//! 12-20 on S2; `contracts/live-view.md`, "Where the frames come from"): the frame tap. Every frame
//! any owner of a session takes (a run, a Lab operation, a keyless observer) is handed to its
//! session's tap point by the session's worker the moment its backend gave it, before the worker
//! answers.
//!
//! - **Every frame** is noted, with or without a view: its width, its height and the backend that
//!   gave it, three numbers in atomics, nothing copied (rulings on S2, items 4 and 5). The hub sizes
//!   an original view by the latest frame any session of the device took, and names the backend a
//!   session really uses.
//! - **No subscription.** Beyond that note the worker reads one atomic flag and goes on: nothing is
//!   copied, locked or allocated.
//! - **A subscription** is a mailbox the Runtime's live view hub hands the tap points of a
//!   device's applications. A mailbox takes one frame each time its gate is open and shuts the
//!   gate with it; the hub opens the gate again once the view's frame-rate cap allows the next
//!   frame. A frame that meets a shut gate is counted left out and not copied. A mailbox holds the
//!   latest frame only: one that replaces a frame not yet taken counts that frame left out.
//! - **The copy reuses a spare frame** (ruling on S2, item 1). Each mailbox keeps spare frames its
//!   view's writer made ([`FrameMailbox::keep_ready`], never on a session's worker); the worker
//!   copies into one of them, one copy shared by every mailbox whose gate is open, and the frame
//!   goes back to the spares of the mailbox it came from once no view holds it
//!   ([`TappedFrame::give_back`]). With no spare large enough the worker copies nothing: the frame
//!   is counted left out and the writer is woken to make one. The worker never allocates for a view;
//!   its worst is one copy of the frame's pixels into memory already made.
//! - **The first frame has a spare too** (since 0.12.190). Until a session of the device took a
//!   frame, its size is not known, so the writer keeps one spare made for the largest frame a
//!   configured edge allows instead ([`FrameMailbox::keep_first_ready`]); once a size is noted, the
//!   next [`FrameMailbox::keep_ready`] lets it go and makes the ones of that size.
//! - **A failure is loud** (ruling on S2, item 9). A copy for a mailbox that fails, a mailbox's own
//!   lock poisoned, or the lock of a point's mailboxes poisoned (every mailbox on it then) marks the
//!   mailbox failed, and its view ends `internal_failure`; the frame, the worker's answer and every
//!   record stay as they are. A panic inside the tap never leaves it.
//!
//! The tap reads no clock, writes no record, keeps no frame anywhere but in a mailbox and its
//! spares, and a tapped frame's `Debug` shows sizes and never a pixel.
//!
//! **The stream** (slice S3, since 0.12.182; the coordinator's rulings of 12-20 on S3, item 1). A
//! point also holds the live stream its application's capture backend keeps, when it keeps one
//! (`CaptureBackend::live_stream`): the hub reads it there ([`FrameTapPoint::stream`]) and never
//! touches a session. The session's worker hands it over beside the frame, at the same place and
//! only there ([`StreamHandOver`]): after each frame it looks at its backend's stream again and
//! compares it with the one it handed, keeping that to itself with no lock; only another stream (or
//! none where it handed one) takes the point's lock, once. When the worker ends, by whichever path,
//! it withdraws the stream it handed. With no stream, the worker's cost a frame is one call that
//! answers none and one comparison: no lock, no allocation.

use crate::CaptureLinks;
use actingcommand_contract::{
    CaptureBackendName, CaptureExtent, CaptureFrameTransform, CaptureGeometryObservation,
    CaptureInsets, CaptureRotation, CaptureRotationObservation,
};
use actingcommand_device::{Frame, LiveStream, PixelFormat};
use std::collections::BTreeMap;
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

// The first frame of a device no session took a frame of yet, on the tap alone.
#[cfg(test)]
mod gate_live_first_frame;

/// The spare frames a view's writer keeps ready in its mailbox: one the worker copies into while
/// the writer still holds the one before. An implementation detail, not a bound of the view.
const SPARE_FRAMES_READY: usize = 2;
/// The most spare frames a mailbox keeps: one more than ready, so that a frame another view gave
/// back last is kept rather than freed.
const SPARE_FRAMES_KEPT: usize = SPARE_FRAMES_READY + 1;
/// The bytes a spare frame holds for each pixel of the device: the most any pixel format takes.
const SPARE_BYTES_PER_PIXEL: usize = 4;

/// The bytes a spare frame for a frame of `width` by `height` holds.
fn bytes_of_spare(width: u32, height: u32) -> Option<usize> {
    usize::try_from(width)
        .ok()?
        .checked_mul(usize::try_from(height).ok()?)?
        .checked_mul(SPARE_BYTES_PER_PIXEL)
}

/// Every application's tap point, by its alias; a point lives as long as the kernel. A leaf lock,
/// taken by a session's creation under the kernel's state lock and by the hub alone.
#[derive(Default)]
pub(crate) struct FrameTaps {
    points: Mutex<BTreeMap<String, Arc<FrameTapPoint>>>,
    /// The frames every point has noted, counted: each noted frame takes the next number, so the
    /// latest of several points' frames is the one with the highest.
    noted: Arc<AtomicU64>,
}

impl FrameTaps {
    /// The tap point of `instance_alias`, made the first time it is asked for.
    pub(crate) fn point(&self, instance_alias: &str) -> Arc<FrameTapPoint> {
        let mut points = self.points.lock().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(points.entry(instance_alias.to_owned()).or_insert_with(|| {
            Arc::new(FrameTapPoint::new(instance_alias, Arc::clone(&self.noted)))
        }))
    }
}

/// The latest frame a point noted: its size, the backend that gave it, and its number among every
/// point's frames (the higher, the later).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LatestFrame {
    pub width: u32,
    pub height: u32,
    pub backend: CaptureBackendName,
    pub number: u64,
}

impl LatestFrame {
    /// The bytes a spare frame for a frame of this size holds.
    pub fn spare_bytes(&self) -> Option<usize> {
        bytes_of_spare(self.width, self.height)
    }
}

/// One application's tap point: the latest frame its session took, noted, and the mailboxes
/// subscribed to the frames it takes.
pub struct FrameTapPoint {
    /// The application's alias, which every frame copied here names (shared, never copied).
    alias: Arc<str>,
    /// The kernel's count of noted frames (`FrameTaps::noted`).
    noted: Arc<AtomicU64>,
    /// The latest frame's `width << 32 | height`.
    latest_size: AtomicU64,
    /// The backend that gave the latest frame (`backend_word`).
    latest_backend: AtomicU8,
    /// The latest frame's number among every point's, 0 before the first.
    latest_number: AtomicU64,
    /// Whether any mailbox is subscribed: the one thing the worker reads without a subscription.
    subscribed: AtomicBool,
    /// The subscribed mailboxes. A leaf lock but for each mailbox's own, taken under it.
    mailboxes: Mutex<Vec<Arc<FrameMailbox>>>,
    /// The live stream the application's session handed last (S3), until it withdraws it. A leaf
    /// lock.
    stream: Mutex<Option<LiveStream>>,
}

impl FrameTapPoint {
    fn new(instance_alias: &str, noted: Arc<AtomicU64>) -> Self {
        Self {
            alias: Arc::from(instance_alias),
            noted,
            latest_size: AtomicU64::new(0),
            latest_backend: AtomicU8::new(0),
            latest_number: AtomicU64::new(0),
            subscribed: AtomicBool::new(false),
            mailboxes: Mutex::new(Vec::new()),
            stream: Mutex::new(None),
        }
    }

    /// The alias of the application whose sessions hand this point their frames.
    pub fn alias(&self) -> &str {
        &self.alias
    }

    /// The live stream this application's session handed (S3) and has not withdrawn; it may have
    /// ended since (`LiveStream::video_size`).
    pub fn stream(&self) -> Option<LiveStream> {
        self.stream
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// A session's worker hands `stream`, which replaces the one held.
    fn hand_stream(&self, stream: LiveStream) {
        *self.stream.lock().unwrap_or_else(PoisonError::into_inner) = Some(stream);
    }

    /// A session's worker withdraws `stream`: the point lets it go if it still holds it (a later
    /// session's stream stays).
    fn withdraw_stream(&self, stream: &LiveStream) {
        let mut held = self.stream.lock().unwrap_or_else(PoisonError::into_inner);
        if held.as_ref().is_some_and(|held| held.same_stream(stream)) {
            *held = None;
        }
    }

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

    /// The latest frame this point's sessions took since the kernel started, `None` before the
    /// first.
    pub fn latest(&self) -> Option<LatestFrame> {
        let number = self.latest_number.load(Ordering::Acquire);
        if number == 0 {
            return None;
        }
        let size = self.latest_size.load(Ordering::Acquire);
        Some(LatestFrame {
            width: u32::try_from(size >> 32).ok()?,
            height: u32::try_from(size & u64::from(u32::MAX)).ok()?,
            backend: backend_of(self.latest_backend.load(Ordering::Acquire))?,
            number,
        })
    }

    /// Notes `frame`'s size and backend as the latest: three atomic stores and the next number,
    /// nothing copied or locked.
    fn note(&self, frame: &Frame) {
        self.latest_size.store(
            (u64::from(frame.width) << 32) | u64::from(frame.height),
            Ordering::Release,
        );
        self.latest_backend
            .store(backend_word(frame.backend_name), Ordering::Release);
        let number = self.noted.fetch_add(1, Ordering::AcqRel).saturating_add(1);
        self.latest_number.store(number, Ordering::Release);
    }

    /// The worker's hand-over of `frame`, which this point's session took: the frame noted, and
    /// without a subscription one atomic read more and nothing else; with one, each subscribed
    /// mailbox whose gate is open gets the frame copied into a spare one (one copy shared by all),
    /// and each other one counts the frame left out. Nothing here can fail the worker or change
    /// `frame`.
    /// `links` (since 0.12.198): what the ledger names the frame by, two identifiers the copy
    /// carries; the tap itself records and reads nothing.
    pub(crate) fn offer(&self, frame: &Frame, links: CaptureLinks) {
        self.note(frame);
        if !self.subscribed.load(Ordering::Acquire) {
            return;
        }
        // A panic of the tap stays in the tap; every mailbox subscribed then fails, so its view
        // ends `internal_failure` rather than waiting for frames that never come.
        if catch_unwind(AssertUnwindSafe(|| self.offer_subscribed(frame, links))).is_err() {
            let mailboxes = self
                .mailboxes
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            fail_each(&mailboxes);
            drop(mailboxes);
            self.mailboxes.clear_poison();
        }
    }

    fn offer_subscribed(&self, frame: &Frame, links: CaptureLinks) {
        let mailboxes = match self.mailboxes.lock() {
            Ok(mailboxes) => mailboxes,
            Err(poisoned) => {
                // The list's lock was poisoned by a panic before: every mailbox on it fails, so
                // each of their views ends `internal_failure`, and the lock is cleared for the
                // views opened after (the ruling on S2, item 9).
                fail_each(&poisoned.into_inner());
                self.mailboxes.clear_poison();
                return;
            }
        };
        let mut copied = None;
        let mut starved = false;
        for mailbox in mailboxes.iter() {
            if !mailbox.gate_open() {
                mailbox.count_left_out(1);
                continue;
            }
            if copied.is_none() && !starved {
                copied = self.copy_into_spare(&mailboxes, frame, links);
                starved = copied.is_none();
            }
            match &copied {
                Some(tapped) if mailbox.take_gate() => mailbox.put(Arc::clone(tapped)),
                Some(_) => mailbox.count_left_out(1),
                None => mailbox.starve(),
            }
        }
        drop(mailboxes);
        // The worker's own hold: the frame goes back to its spares when no mailbox took it.
        if let Some(tapped) = copied {
            TappedFrame::give_back(tapped);
        }
    }

    /// `frame` copied into a spare frame of the first mailbox among `mailboxes` whose gate is open
    /// and which holds one large enough; `None` when none does (nothing is allocated here).
    fn copy_into_spare(
        &self,
        mailboxes: &[Arc<FrameMailbox>],
        frame: &Frame,
        links: CaptureLinks,
    ) -> Option<Arc<TappedFrame>> {
        let needed = frame.pixels.len();
        let mut spare = mailboxes
            .iter()
            .filter(|mailbox| mailbox.gate_open())
            .find_map(|mailbox| mailbox.take_spare(needed))?;
        Arc::get_mut(&mut spare)?.refill(&self.alias, frame, links);
        Some(spare)
    }
}

/// The console's live view, S3 (the coordinator's rulings of 12-20 on S3, item 1): the live stream
/// a session's worker handed its application's tap point, which the worker alone keeps, with no
/// lock. After each frame its backend gave, the worker looks at the backend's stream
/// ([`Self::look`]); only a stream other than the one it handed takes the point's lock. When the
/// worker ends, by whichever path, the drop withdraws the stream it handed.
pub(crate) struct StreamHandOver<'a> {
    point: &'a FrameTapPoint,
    handed: Option<LiveStream>,
}

impl<'a> StreamHandOver<'a> {
    pub(crate) const fn new(point: &'a FrameTapPoint) -> Self {
        Self {
            point,
            handed: None,
        }
    }

    /// `current`: the stream of the backend that gave the frame now, `None` for a backend that
    /// keeps none. The same as the one handed (none and none included) changes nothing; another
    /// one is handed, and none where one was handed withdraws it.
    pub(crate) fn look(&mut self, current: Option<LiveStream>) {
        let same = match (&self.handed, &current) {
            (Some(handed), Some(current)) => handed.same_stream(current),
            (None, None) => true,
            (Some(_), None) | (None, Some(_)) => false,
        };
        if same {
            return;
        }
        match (&current, &self.handed) {
            (Some(stream), _) => self.point.hand_stream(stream.clone()),
            (None, Some(handed)) => self.point.withdraw_stream(handed),
            (None, None) => {}
        }
        self.handed = current;
    }
}

impl Drop for StreamHandOver<'_> {
    fn drop(&mut self) {
        if let Some(handed) = self.handed.take() {
            self.point.withdraw_stream(&handed);
        }
    }
}

/// Marks each of `mailboxes` failed.
fn fail_each(mailboxes: &[Arc<FrameMailbox>]) {
    for mailbox in mailboxes {
        mailbox.fail();
    }
}

/// `backend` as a number of `FrameTapPoint::latest_backend`; 0 is none.
const fn backend_word(backend: CaptureBackendName) -> u8 {
    match backend {
        CaptureBackendName::FixtureSimulation => 1,
        CaptureBackendName::AdbScreencap => 2,
        CaptureBackendName::AdbScreencapEncode => 3,
        CaptureBackendName::AdbScreencapRawGzip => 4,
        CaptureBackendName::DroidcastRaw => 5,
        CaptureBackendName::NemuIpc => 6,
        CaptureBackendName::Scrcpy => 7,
        CaptureBackendName::AcibScreenCapture => 8,
        CaptureBackendName::Acipb => 9,
    }
}

/// The backend `backend_word` numbered `word`.
const fn backend_of(word: u8) -> Option<CaptureBackendName> {
    Some(match word {
        1 => CaptureBackendName::FixtureSimulation,
        2 => CaptureBackendName::AdbScreencap,
        3 => CaptureBackendName::AdbScreencapEncode,
        4 => CaptureBackendName::AdbScreencapRawGzip,
        5 => CaptureBackendName::DroidcastRaw,
        6 => CaptureBackendName::NemuIpc,
        7 => CaptureBackendName::Scrcpy,
        8 => CaptureBackendName::AcibScreenCapture,
        9 => CaptureBackendName::Acipb,
        _ => return None,
    })
}

/// The placing parts of a tapped frame's capture geometry, when its producer observed it: never
/// its source, which names a device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TappedGeometry {
    pub logical_display: CaptureExtent,
    pub rotation: Option<CaptureRotation>,
    pub transform: Option<CaptureFrameTransform>,
    pub safe_insets: Option<CaptureInsets>,
}

impl TappedGeometry {
    pub fn of(geometry: &CaptureGeometryObservation) -> Option<Self> {
        let CaptureGeometryObservation::Observed(geometry) = geometry else {
            return None;
        };
        Some(Self {
            logical_display: geometry.logical_display_extent,
            rotation: match geometry.rotation {
                CaptureRotationObservation::Observed { rotation, .. } => Some(rotation),
                CaptureRotationObservation::NotProvidedBySource => None,
            },
            transform: geometry.frame_transform,
            safe_insets: geometry.safe_insets,
        })
    }
}

/// A copy of one frame a session took, for a live view, in a spare frame of a mailbox: the alias
/// of the application whose session took it, what the ledger names it by, its size, pixel format,
/// pixels, capture time and the placing parts of its geometry. Its `Debug` shows sizes and never a
/// pixel.
pub struct TappedFrame {
    pub session_alias: Arc<str>,
    /// The frame's identity and its run's, as its capture gave them (since 0.12.198).
    pub links: CaptureLinks,
    pub width: u32,
    pub height: u32,
    pub pixel_format: PixelFormat,
    pub pixels: Vec<u8>,
    pub captured_at: SystemTime,
    pub geometry: Option<TappedGeometry>,
    /// The mailbox whose spare frame this is.
    home: Weak<FrameMailbox>,
    /// Made before the device's size was known (`FrameMailbox::keep_first_ready`): larger than its
    /// frames need, so let go once a size is.
    before_size_known: bool,
}

impl TappedFrame {
    /// A spare frame of `mailbox` whose pixels hold `bytes`, made before or after the device's size
    /// was known (`before_size_known`); `None` when the memory is not given.
    fn spare(mailbox: &Arc<FrameMailbox>, bytes: usize, before_size_known: bool) -> Option<Self> {
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(bytes).ok()?;
        Some(Self {
            session_alias: Arc::from(""),
            links: CaptureLinks::default(),
            width: 0,
            height: 0,
            pixel_format: PixelFormat::Rgba8,
            pixels,
            captured_at: UNIX_EPOCH,
            geometry: None,
            home: Arc::downgrade(mailbox),
            before_size_known,
        })
    }

    /// This spare frame made a copy of `frame`, which the session of `alias` took and `links` name.
    /// Its pixels' memory holds `frame`'s already (`FrameMailbox::take_spare`), so nothing is
    /// allocated.
    fn refill(&mut self, alias: &Arc<str>, frame: &Frame, links: CaptureLinks) {
        self.pixels.clear();
        self.pixels.extend_from_slice(&frame.pixels);
        self.session_alias = Arc::clone(alias);
        self.links = links;
        self.width = frame.width;
        self.height = frame.height;
        self.pixel_format = frame.pixel_format;
        self.captured_at = frame.captured_at;
        self.geometry = TappedGeometry::of(&frame.geometry);
    }

    /// Lets `frame` go: once no one else holds it, it goes back to the spares of the mailbox it
    /// came from, while that mailbox is open and keeps fewer than it may; otherwise it is freed.
    pub fn give_back(frame: Arc<Self>) {
        if Arc::strong_count(&frame) != 1 {
            return;
        }
        let Some(home) = frame.home.upgrade() else {
            return;
        };
        home.keep_spare(frame);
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
    /// Frames left out since the last take: met a shut gate, found no spare, or were replaced
    /// before they were taken.
    pub left_out: u64,
    /// A copy failed, or a lock of the mailbox or of a point it is subscribed to was poisoned:
    /// the view ends.
    pub failed: bool,
}

/// The slot of a mailbox.
#[derive(Default)]
struct MailboxSlot {
    frame: Option<Arc<TappedFrame>>,
    failed: bool,
    closed: bool,
    /// A frame found no spare large enough: the writer makes one.
    starved: bool,
}

/// One live view's mailbox: the gate the hub opens for the next frame, the latest frame, the
/// frames left out and the spare frames a copy goes into.
pub struct FrameMailbox {
    gate: AtomicBool,
    left_out: AtomicU64,
    slot: Mutex<MailboxSlot>,
    changed: Condvar,
    /// Spare frames no one else holds, made by the view's writer; at most `SPARE_FRAMES_KEPT`,
    /// its memory for that many reserved when the mailbox is made.
    spares: Mutex<Vec<Arc<TappedFrame>>>,
}

impl Default for FrameMailbox {
    fn default() -> Self {
        Self::new()
    }
}

impl FrameMailbox {
    /// A mailbox with its gate shut and no spare frame.
    pub fn new() -> Self {
        Self {
            gate: AtomicBool::new(false),
            left_out: AtomicU64::new(0),
            slot: Mutex::new(MailboxSlot::default()),
            changed: Condvar::new(),
            spares: Mutex::new(Vec::with_capacity(SPARE_FRAMES_KEPT)),
        }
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
            .try_update(Ordering::AcqRel, Ordering::Acquire, |left| {
                Some(left.saturating_add(frames))
            });
    }

    fn lock_slot(&self) -> Option<MutexGuard<'_, MailboxSlot>> {
        self.slot.lock().ok()
    }

    /// Makes spare frames until two (`SPARE_FRAMES_READY`) of at least `bytes` pixel bytes are ready:
    /// the view's writer's (or its open's) work, never a session worker's. Spares too small for
    /// `bytes`, and one made before the size was known ([`Self::keep_first_ready`]), are let go
    /// first. `false` when the memory for one is not given or the spares' lock was poisoned (the
    /// mailbox is then failed too): the view ends.
    pub fn keep_ready(self: &Arc<Self>, bytes: usize) -> bool {
        let mut spares = match self.spares.lock() {
            Ok(spares) => spares,
            Err(_) => {
                self.fail();
                return false;
            }
        };
        spares.retain(|spare| !spare.before_size_known && spare.pixels.capacity() >= bytes);
        while spares.len() < SPARE_FRAMES_READY {
            let Some(spare) = TappedFrame::spare(self, bytes, false) else {
                return false;
            };
            spares.push(Arc::new(spare));
        }
        true
    }

    /// While no session of the view's device took a frame yet, so that the size of its frames is
    /// not known: makes one spare frame ready, if none is, for any frame of up to `longest_edge`
    /// by `longest_edge` pixels, so the device's first frame is copied and not left out. One is
    /// enough: the gate is shut with that frame, and the writer calls [`Self::keep_ready`] before
    /// it opens it again. The memory is reserved, not written; a copy uses what the frame needs.
    /// Whose work it is and `false` are as for [`Self::keep_ready`].
    pub fn keep_first_ready(self: &Arc<Self>, longest_edge: u32) -> bool {
        let mut spares = match self.spares.lock() {
            Ok(spares) => spares,
            Err(_) => {
                self.fail();
                return false;
            }
        };
        if !spares.is_empty() {
            return true;
        }
        let Some(spare) = bytes_of_spare(longest_edge, longest_edge)
            .and_then(|bytes| TappedFrame::spare(self, bytes, true))
        else {
            return false;
        };
        spares.push(Arc::new(spare));
        true
    }

    /// A spare frame whose pixels hold at least `bytes`, taken out; `None` when there is none.
    /// No memory is allocated or freed here: the worker's side.
    fn take_spare(&self, bytes: usize) -> Option<Arc<TappedFrame>> {
        let mut spares = match self.spares.lock() {
            Ok(spares) => spares,
            Err(_) => {
                self.fail();
                return None;
            }
        };
        if spares
            .last()
            .is_some_and(|spare| spare.pixels.capacity() >= bytes)
        {
            spares.pop()
        } else {
            None
        }
    }

    /// Keeps `frame`, which no one else holds, among the spares while the mailbox is open and keeps
    /// fewer than `SPARE_FRAMES_KEPT` (no memory is allocated: it was reserved); otherwise it
    /// is freed.
    fn keep_spare(&self, frame: Arc<TappedFrame>) {
        if self.is_closed() {
            return;
        }
        if let Ok(mut spares) = self.spares.lock()
            && spares.len() < SPARE_FRAMES_KEPT
        {
            spares.push(frame);
        }
    }

    /// Puts `frame` in, replacing a frame not taken yet (counted left out and given back); a closed
    /// mailbox counts it left out instead.
    fn put(&self, frame: Arc<TappedFrame>) {
        let left = {
            // A poisoned slot drops the frame here; the next take reports the mailbox failed.
            let Some(mut slot) = self.lock_slot() else {
                return;
            };
            if slot.closed {
                Some(frame)
            } else {
                slot.frame.replace(frame)
            }
        };
        if let Some(left) = left {
            self.count_left_out(1);
            TappedFrame::give_back(left);
        }
        self.changed.notify_all();
    }

    /// A frame found no spare large enough: counted left out, and the writer woken to make one.
    fn starve(&self) {
        self.count_left_out(1);
        if let Some(mut slot) = self.lock_slot() {
            slot.starved = true;
        }
        self.changed.notify_all();
    }

    /// Marks the mailbox failed: a copy for it could not be made, or a lock it depends on was
    /// poisoned.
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
            Some(mut slot) => {
                slot.starved = false;
                MailboxTake {
                    frame: slot.frame.take(),
                    left_out,
                    failed: slot.failed,
                }
            }
            None => MailboxTake {
                frame: None,
                left_out,
                failed: true,
            },
        }
    }

    /// Waits at most `timeout` for a frame, a failure, a frame that found no spare or the close;
    /// returns at once when one is there already.
    pub fn wait(&self, timeout: Duration) {
        let Some(slot) = self.lock_slot() else {
            return;
        };
        let _ = self.changed.wait_timeout_while(slot, timeout, |slot| {
            slot.frame.is_none() && !slot.failed && !slot.closed && !slot.starved
        });
    }

    /// Closes the mailbox: the gate shut, every later frame counted left out, the spares freed,
    /// the waiting writer woken. What it held is taken with the frames left out.
    pub fn close(&self) -> MailboxTake {
        self.shut_gate();
        if let Some(mut slot) = self.lock_slot() {
            slot.closed = true;
        }
        let spares =
            std::mem::take(&mut *self.spares.lock().unwrap_or_else(PoisonError::into_inner));
        drop(spares);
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
            .field("latest", &self.latest())
            .finish_non_exhaustive()
    }
}
