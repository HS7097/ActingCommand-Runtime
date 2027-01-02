// SPDX-License-Identifier: AGPL-3.0-only

//! The two pictures of a press made on a window's live video (since 0.12.206): the frame the person
//! pressed on, and the newest one a moment after the press. Both are frames of the video itself, so
//! no capture is taken, no session is asked and neither this press nor the next waits for them.
//!
//! **A press, in order.**
//! 1. [`HostShared::bind_press_picture`] gives the pressed frame its identity, which the input's
//!    intent names (`before_frame_id`), and a place among the pictures that wait. Without a place the
//!    press goes on without a picture and the answer says why. It waits for nothing: the finger has
//!    yet to come down.
//! 2. Once the intent is written, [`HostShared::store_press_picture`] hands the picture over, whether
//!    the press then succeeds or fails: the picture of one that failed is the one that is asked for.
//! 3. Once the input is committed, [`HostShared::expect_after_picture`] says when the next picture
//!    is due. The press after it, the end of the control or the Runtime's stop takes it at once
//!    instead ([`HostShared::end_press_pictures`], [`HostShared::stop_press_pictures`]).
//!
//! **What the ledger holds.** Five records a picture, all under the press's own request:
//! `capture.requested`, `artifact.created`, `artifact.verified`, `artifact.pin_recorded` (without it
//! the frame cleaner never takes the file) and `capture.completed`. Only the later picture's name the
//! press's action (but for the pin, which names none), by which a reader knows it from the earlier
//! one. A picture that was bound and not
//! stored has a `capture.failed` instead of the last. A later picture there is none of is one
//! `live_view_after_picture_absent`. A Runtime that is killed leaves an intent that names a frame of
//! which the ledger says nothing more: whether it was stored is then not known.
//!
//! A frame is stored once. Every press on it names the same identity; only when storing it failed
//! does the next press store it again, under the identity it has.
//!
//! **Its time is the press's**, taken as the frame is bound, and not the frame's own: a picture that
//! has not changed for an hour is an hour old, and the frame cleaner counts a picture's day, and the
//! failures of the thirty seconds after it, from the time it carries.
//!
//! **One thread** stores them all, in the order of their places. It starts with the first picture and
//! ends with the Runtime, whose stop starts no other: a picture handed over from then on is recorded
//! as failed at once. Nothing here holds the queue's lock over the ledger, the store or a
//! device; that lock is a leaf. The records are not handed to the pipeline monitor: the time to write
//! a file is no capture's latency. No failure of a picture stops the Runtime or an application; only
//! the ledger's own does, as everywhere.

use super::*;
#[cfg(test)]
use crate::codes::LiveViewPressPictureFate;
use crate::codes::{LiveViewCode, LiveViewPictureAbsence};
use actingcommand_contract::{ArtifactPinReason, os_error_outcome};
use actingcommand_device::{
    LiveStream, LiveStreamPicture, LiveStreamWait, PixelFormat, encode_png_fast,
};
use actingcommand_runtime_config::LiveViewControlSettings;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::PoisonError;

const CONTROL: ContractLocation = ContractLocation::LiveViewControl;
/// How many frames with an identity are kept for each device: a press can only be on a frame that
/// was shown a moment ago, so the older ones are never asked for again.
const KNOWN_FRAMES: usize = 16;

/// How the pictures of a window's presses are taken and stored: `live_view.control.picture_after_ms`,
/// `picture_queue_max` and `picture_stop_within_ms` as the window read them when it opened. There is
/// one queue, so the last two are those of the window pressed in last.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PressPictureSettings {
    /// How long after the press the later picture is taken; 0 takes none.
    pub(crate) after_ms: u64,
    /// The most pictures that wait to be stored, the one being stored among them.
    pub(crate) queue_max: usize,
    /// How long the Runtime's stop goes on storing what waits; the rest is recorded as failed.
    pub(crate) stop_within_ms: u64,
}

impl PressPictureSettings {
    pub(crate) const fn of(control: &LiveViewControlSettings) -> Self {
        Self {
            after_ms: control.picture_after_ms,
            queue_max: control.picture_queue_max as usize,
            stop_within_ms: control.picture_stop_within_ms,
        }
    }
}

/// Tests: what the shipped defaults file says.
#[cfg(test)]
impl Default for PressPictureSettings {
    fn default() -> Self {
        Self::of(&live_video::shipped_control_settings())
    }
}

/// A frame of a window's video: the picture itself, shared and never copied, with its number in the
/// stream and its time, and its two numbers in the window.
#[derive(Clone)]
pub(crate) struct PressFrame {
    pub(crate) stream: LiveStream,
    pub(crate) picture: Arc<LiveStreamPicture>,
    pub(crate) frame_seq: u64,
    pub(crate) geometry_seq: u64,
}

/// Whose press a picture is of: the links of its records, and the device the press was on.
#[derive(Clone)]
pub(crate) struct PressLinks {
    device: InstanceId,
    events: EventLinksDraft,
    artifacts: ArtifactLinksDraft,
    reason: ArtifactPinReason,
}

impl PressLinks {
    /// The press `request` made on `device` under `token`; `action` is its input's, which only the
    /// later picture names.
    pub(super) fn of(
        request: &ValidatedRuntimeRequest<'_>,
        device: InstanceId,
        token: &LeaseToken,
        action: Option<ActionId>,
    ) -> Self {
        Self {
            device,
            events: request.event_links(Some(token.instance_id()), Some(token.lease_id()), action),
            artifacts: request.artifact_links(),
            reason: frame_retention::capture_pin_reason(request),
        }
    }
}

/// The frame of a press with the identity its intent names. Dropped instead of handed over, it gives
/// its place back and nothing is stored.
pub(crate) struct BoundPicture {
    device: InstanceId,
    frame: PressFrame,
    frame_id: IssuedFrameId,
    /// When it was bound, the time the stored picture carries: a failure of the press comes after it.
    at_unix_ms: u64,
    /// None when an earlier press on the frame had it stored, or has it waiting.
    place: Option<Place>,
}

impl BoundPicture {
    pub(crate) const fn frame_id(&self) -> FrameId {
        *self.frame_id.transport()
    }

    /// Whether an earlier press on the frame had its picture stored, or has it waiting.
    pub(crate) const fn shared(&self) -> bool {
        self.place.is_none()
    }

    /// The frame that was taken, which may be another than the one the window named.
    pub(crate) const fn frame(&self) -> &PressFrame {
        &self.frame
    }
}

/// One of the places for pictures that wait, given back when it is dropped. Never drop one while
/// the queue is locked.
struct Place(Arc<LivePictures>);

impl Drop for Place {
    fn drop(&mut self) {
        let mut queue = self.0.queue();
        queue.places = queue.places.saturating_sub(1);
    }
}

struct PictureJob {
    picture: Arc<LiveStreamPicture>,
    frame_id: IssuedFrameId,
    links: PressLinks,
    at_unix_ms: u64,
    /// The picture after the press.
    after: bool,
    /// Given back with the job, once the picture is stored or not.
    _place: Place,
}

enum Work {
    Store(PictureJob),
    Absent(PressLinks, LiveViewPictureAbsence),
}

/// Why a picture is not stored: the word for it and the failure behind it.
type Refusal = (LiveViewPictureAbsence, Outcome);

/// The refusal of a picture the Runtime's stop has no time for, or that came after it began.
fn stopping() -> Refusal {
    (
        LiveViewPictureAbsence::StoreFailed,
        Outcome::new(HostCode::RuntimeStopping).operation(CONTROL),
    )
}

/// A later picture that is not due yet.
struct AfterPress {
    links: PressLinks,
    stream: LiveStream,
    /// The stream's newest number at the press: only a newer picture shows what came of it.
    above: u64,
    due_monotonic_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FrameState {
    Waiting,
    Stored,
    Failed,
}

/// A frame that has an identity.
struct KnownFrame {
    stream: LiveStream,
    stream_seq: u64,
    frame_id: IssuedFrameId,
    state: FrameState,
    /// The latest press on it since it began to wait and that press's time, which stores it again
    /// should it fail.
    again: Option<(PressLinks, u64)>,
}

#[derive(Default)]
struct DevicePictures {
    known: VecDeque<KnownFrame>,
    after: Option<AfterPress>,
}

impl DevicePictures {
    fn known(&mut self, frame: &PressFrame) -> Option<&mut KnownFrame> {
        self.known.iter_mut().find(|known| {
            known.stream_seq == frame.picture.sequence() && known.stream.same_stream(&frame.stream)
        })
    }

    /// The frame `stream_seq` of `stream` waits to be stored as `frame_id`. The frames of an earlier
    /// stream are let go: their numbers say nothing in this one.
    fn wait_for(&mut self, stream: &LiveStream, stream_seq: u64, frame_id: IssuedFrameId) {
        self.known
            .retain(|known| known.stream.same_stream(stream) && known.stream_seq != stream_seq);
        if self.known.len() == KNOWN_FRAMES {
            self.known.pop_front();
        }
        self.known.push_back(KnownFrame {
            stream: stream.clone(),
            stream_seq,
            frame_id,
            state: FrameState::Waiting,
            again: None,
        });
    }
}

#[derive(Default)]
struct PictureQueue {
    work: VecDeque<Work>,
    /// The places taken, by pictures bound, waiting and being stored.
    places: usize,
    /// Of the window pressed in last; `None` before any press, when there is nothing to store.
    settings: Option<PressPictureSettings>,
    devices: BTreeMap<InstanceId, DevicePictures>,
    thread: Option<JoinHandle<RuntimeHostResult<()>>>,
    /// Set by the Runtime's stop: until when what waits is still stored. Nothing new is bound, no
    /// thread is started and nothing handed over waits any more.
    stop_by_monotonic_ms: Option<u64>,
}

impl PictureQueue {
    fn take_place(&mut self) -> bool {
        let free = self
            .settings
            .is_some_and(|settings| self.places < settings.queue_max);
        if free {
            self.places += 1;
        }
        free
    }

    fn next_due(&self) -> Option<u64> {
        self.devices
            .values()
            .filter_map(|pictures| pictures.after.as_ref())
            .map(|after| after.due_monotonic_ms)
            .min()
    }
}

/// The pictures of presses that wait, and the thread that stores them (memory only).
#[derive(Default)]
pub(super) struct LivePictures {
    queue: Mutex<PictureQueue>,
    changed: Condvar,
    /// Tests: the thread takes nothing up while it is set, but for the Runtime's stop.
    #[cfg(test)]
    held: AtomicBool,
    /// Tests: the system starts no thread while it is set.
    #[cfg(test)]
    unstartable: AtomicBool,
}

impl LivePictures {
    fn queue(&self) -> MutexGuard<'_, PictureQueue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl HostShared {
    /// A press on `frame` of `device`'s video begins: the later picture of the press before it is
    /// taken now if it was not due yet, then `frame` gets the identity the press's intent names.
    /// The word instead says why there is no picture of it; the press goes on all the same. Nothing
    /// is waited for, not even the capacity gate's answer ([`Self::capacity_known_closed`]).
    pub(super) fn bind_press_picture(
        &self,
        device: InstanceId,
        frame: &PressFrame,
        settings: PressPictureSettings,
    ) -> RuntimeHostResult<Result<BoundPicture, LiveViewPictureAbsence>> {
        let now = self.runtime_clock_sample()?;
        let closed = self.capacity_known_closed()?;
        let minted = self
            .events
            .issuer()
            .mint_frame_id()
            .map_err(|_| runtime_identifier_error())?;
        let mut queue = self.live_pictures.queue();
        queue.settings = Some(settings);
        if self.take_after_picture(&mut queue, device, now.unix_ms)? {
            self.live_pictures.changed.notify_all();
        }
        let known = queue
            .devices
            .get_mut(&device)
            .and_then(|pictures| pictures.known(frame))
            .map(|known| (known.frame_id, known.state));
        let frame_id = known.map_or(minted, |(frame_id, _)| frame_id);
        let place = if known.is_some_and(|(_, state)| state != FrameState::Failed) {
            None
        } else if closed {
            return Ok(Err(LiveViewPictureAbsence::Capacity));
        } else if queue.stop_by_monotonic_ms.is_some() || !queue.take_place() {
            return Ok(Err(LiveViewPictureAbsence::Busy));
        } else {
            Some(Place(Arc::clone(&self.live_pictures)))
        };
        Ok(Ok(BoundPicture {
            device,
            frame: frame.clone(),
            frame_id,
            at_unix_ms: now.unix_ms,
            place,
        }))
    }

    /// Whether the last capacity sample closed the gate, as far as that can be told at once. A sample
    /// or an admission under way holds the monitor's lock over the disks and the ledger, and no press
    /// waits for it: the gate then counts as open here, and the thread that stores the picture asks it
    /// before it writes anything.
    fn capacity_known_closed(&self) -> RuntimeHostResult<bool> {
        match self.performance.try_lock() {
            Ok(performance) => performance.capacity_gate_closed(),
            Err(TryLockError::WouldBlock) => Ok(false),
            Err(TryLockError::Poisoned(_)) => Err(lock_poison_error(HostLocation::AdmitCapacity)),
        }
    }

    /// The intent that names `bound` is written: its picture is stored for the press `links`, unless
    /// an earlier press on the frame had it stored. Whoever wrote the intent calls it whatever becomes
    /// of the press: a frame the ledger names and never heard of again reads as if the Runtime had
    /// been killed. Without an intent `bound` is dropped instead.
    pub(super) fn store_press_picture(
        &self,
        bound: BoundPicture,
        links: PressLinks,
    ) -> RuntimeHostResult<()> {
        let BoundPicture {
            device,
            frame,
            frame_id,
            at_unix_ms,
            place,
        } = bound;
        let mut queue = self.live_pictures.queue();
        let place = match place {
            Some(place) => place,
            None => {
                let failed = match queue
                    .devices
                    .get_mut(&device)
                    .and_then(|pictures| pictures.known(&frame))
                {
                    // Stored later or never, this press is the one that tries again.
                    Some(known) if known.state == FrameState::Waiting => {
                        known.again = Some((links, at_unix_ms));
                        return Ok(());
                    }
                    Some(known) => known.state == FrameState::Failed,
                    None => false,
                };
                // It failed since it was bound. Without a place it stays as its failure left it.
                if !failed || !queue.take_place() {
                    return Ok(());
                }
                Place(Arc::clone(&self.live_pictures))
            }
        };
        let stream_seq = frame.picture.sequence();
        let job = PictureJob {
            picture: frame.picture,
            frame_id,
            links,
            at_unix_ms,
            after: false,
            _place: place,
        };
        // The Runtime's stop stores what waited when it began, and nobody would store this one.
        if queue.stop_by_monotonic_ms.is_some() {
            drop(queue);
            return self.settle_press_picture(Work::Store(job), Some(stopping()));
        }
        queue
            .devices
            .entry(device)
            .or_default()
            .wait_for(&frame.stream, stream_seq, frame_id);
        queue.work.push_back(Work::Store(job));
        self.wake_picture_thread(queue)
    }

    /// The input of the press `links` (with its action) is committed: the newest picture of `stream`
    /// is stored for it once the settings' time has passed, when it is newer than `above`, the
    /// stream's newest number as the finger came down.
    pub(super) fn expect_after_picture(
        &self,
        links: PressLinks,
        stream: &LiveStream,
        above: u64,
        settings: PressPictureSettings,
    ) -> RuntimeHostResult<()> {
        if settings.after_ms == 0 {
            return Ok(());
        }
        let now = self.runtime_clock_sample()?;
        let device = links.device;
        let mut queue = self.live_pictures.queue();
        if queue.stop_by_monotonic_ms.is_some() {
            drop(queue);
            let (absence, cause) = stopping();
            return self.record_after_absence(&links, absence, Some(cause));
        }
        queue.settings = Some(settings);
        self.take_after_picture(&mut queue, device, now.unix_ms)?;
        queue.devices.entry(device).or_default().after = Some(AfterPress {
            links,
            stream: stream.clone(),
            above,
            due_monotonic_ms: now.monotonic_ms.saturating_add(settings.after_ms),
        });
        self.wake_picture_thread(queue)
    }

    /// The control of `device` ended: a later picture not due yet is taken now, and the frames of its
    /// video are let go. What waits to be stored is stored.
    pub(super) fn end_press_pictures(&self, device: InstanceId) -> RuntimeHostResult<()> {
        let now = self.runtime_clock_sample()?;
        let mut queue = self.live_pictures.queue();
        let taken = self.take_after_picture(&mut queue, device, now.unix_ms)?;
        queue.devices.remove(&device);
        if taken {
            self.wake_picture_thread(queue)?;
        }
        Ok(())
    }

    /// The Runtime stops, and no connection is left to press: later pictures not due yet are taken
    /// now, what waits is stored for as long as the settings say and recorded as failed from then on,
    /// and the thread is joined.
    pub(super) fn stop_press_pictures(&self) -> RuntimeHostResult<()> {
        let now = self.monotonic_ms();
        let thread = {
            let mut queue = self.live_pictures.queue();
            let within = queue.settings.map_or(0, |settings| settings.stop_within_ms);
            // The thread has to end whatever the clock says, which it reads and answers for itself.
            queue.stop_by_monotonic_ms = Some(now.map_or(0, |now| now.saturating_add(within)));
            queue.thread.take()
        };
        self.live_pictures.changed.notify_all();
        join_runtime_thread(thread, CONTROL)?;
        // What a thread that could not be started left.
        self.store_press_pictures()
    }

    /// Takes the later picture `device`'s last press still waits for, due or not: into the queue, or
    /// the word why there is none. Whether there was a press to take one for.
    fn take_after_picture(
        &self,
        queue: &mut PictureQueue,
        device: InstanceId,
        at_unix_ms: u64,
    ) -> RuntimeHostResult<bool> {
        let Some(after) = queue
            .devices
            .get_mut(&device)
            .and_then(|pictures| pictures.after.take())
        else {
            return Ok(false);
        };
        let absence = match after.stream.wait_newer(after.above, Duration::ZERO) {
            LiveStreamWait::Unchanged => LiveViewPictureAbsence::Unchanged,
            LiveStreamWait::Ended => LiveViewPictureAbsence::StreamEnded,
            LiveStreamWait::Picture(picture) => {
                let frame_id = self
                    .events
                    .issuer()
                    .mint_frame_id()
                    .map_err(|_| runtime_identifier_error())?;
                if queue.take_place() {
                    queue.devices.entry(device).or_default().wait_for(
                        &after.stream,
                        picture.sequence(),
                        frame_id,
                    );
                    queue.work.push_back(Work::Store(PictureJob {
                        picture: Arc::new(picture),
                        frame_id,
                        links: after.links,
                        at_unix_ms,
                        after: true,
                        _place: Place(Arc::clone(&self.live_pictures)),
                    }));
                    return Ok(true);
                }
                LiveViewPictureAbsence::Busy
            }
        };
        queue.work.push_back(Work::Absent(after.links, absence));
        Ok(true)
    }

    /// Hands the thread what `queue` holds, starting it with the first picture. A thread the system
    /// does not start fails the pictures that wait; the next press tries again. Once the Runtime's
    /// stop began none is started, for nobody would join it: the stop itself does not end before the
    /// queue is empty and no later picture is to come.
    fn wake_picture_thread(
        &self,
        mut queue: MutexGuard<'_, PictureQueue>,
    ) -> RuntimeHostResult<()> {
        self.live_pictures.changed.notify_all();
        if queue.stop_by_monotonic_ms.is_some() {
            return Ok(());
        }
        if queue
            .thread
            .as_ref()
            .is_some_and(|thread| !thread.is_finished())
        {
            return Ok(());
        }
        // One that ended by itself met a failure the Runtime does not survive.
        join_runtime_thread(queue.thread.take(), CONTROL)?;
        let Some(shared) = self.own_handle.get().and_then(std::sync::Weak::upgrade) else {
            return Ok(());
        };
        let error = match start_picture_thread(shared) {
            Ok(thread) => {
                queue.thread = Some(thread);
                return Ok(());
            }
            Err(error) => error,
        };
        let outcome = Outcome::new(LiveViewCode::PictureThreadSpawnFailed).operation(CONTROL);
        let outcome = match error.raw_os_error() {
            Some(os_error) => outcome.caused_by(os_error_outcome(os_error)),
            None => outcome,
        };
        let work = std::mem::take(&mut queue.work);
        drop(queue);
        for work in work {
            self.settle_press_picture(
                work,
                Some((LiveViewPictureAbsence::StoreFailed, outcome.clone())),
            )?;
        }
        Ok(())
    }

    /// The thread: what waits is stored, and each later picture taken when it is due, until the
    /// Runtime stops and nothing waits.
    fn store_press_pictures(&self) -> RuntimeHostResult<()> {
        let pictures = &self.live_pictures;
        let mut queue = pictures.queue();
        loop {
            #[cfg(test)]
            while pictures.held.load(Ordering::Acquire) && queue.stop_by_monotonic_ms.is_none() {
                queue = pictures
                    .changed
                    .wait(queue)
                    .unwrap_or_else(PoisonError::into_inner);
            }
            let now = self.runtime_clock_sample()?;
            let stop_by = queue.stop_by_monotonic_ms;
            let due = queue
                .devices
                .iter()
                .filter(|(_, device)| {
                    device.after.as_ref().is_some_and(|after| {
                        stop_by.is_some() || after.due_monotonic_ms <= now.monotonic_ms
                    })
                })
                .map(|(device, _)| *device)
                .collect::<Vec<_>>();
            for device in due {
                self.take_after_picture(&mut queue, device, now.unix_ms)?;
            }
            if let Some(work) = queue.work.pop_front() {
                drop(queue);
                let late = stop_by
                    .is_some_and(|stop_by| now.monotonic_ms >= stop_by)
                    .then(stopping);
                self.settle_press_picture(work, late)?;
                queue = pictures.queue();
                continue;
            }
            if stop_by.is_some() {
                return Ok(());
            }
            queue = match queue.next_due() {
                Some(due) => {
                    let wait = Duration::from_millis(due.saturating_sub(now.monotonic_ms));
                    pictures
                        .changed
                        .wait_timeout(queue, wait)
                        .unwrap_or_else(PoisonError::into_inner)
                        .0
                }
                None => pictures
                    .changed
                    .wait(queue)
                    .unwrap_or_else(PoisonError::into_inner),
            };
        }
    }

    /// Stores one picture, or records why it is not: `refused`, the closed capacity gate, or what the
    /// store met. Only a failure of the ledger or of the Runtime itself is this function's.
    fn settle_press_picture(&self, work: Work, refused: Option<Refusal>) -> RuntimeHostResult<()> {
        let job = match work {
            Work::Store(job) => job,
            Work::Absent(links, absence) => {
                return self.record_after_absence(&links, absence, None);
            }
        };
        let refused = if refused.is_some() {
            refused
        } else {
            match self.admit_capacity() {
                Ok(_) => None,
                Err(error) if error.is_fatal() => return Err(error),
                Err(error) => Some((LiveViewPictureAbsence::Capacity, error.record_outcome())),
            }
        };
        let links = job.links.events.clone().with_frame_id(job.frame_id);
        // A later picture that is refused was asked for by nobody: its absence alone is told.
        let asked = refused.is_none() || !job.after;
        if asked {
            self.append_picture_event(
                EventSeverity::Info,
                links.clone(),
                CapturePayloadDraft::requested(EventAction::CaptureObserve, AuditInput::new()),
            )?;
        }
        let refused = refused.or_else(|| self.put_press_picture(&job, &links));
        // A failure's outcome is its own code. `capture_failed` would say that the device gave no
        // frame, and enough of those start a recovery of the application.
        match &refused {
            None => {
                let (width, height) = job.picture.size();
                self.append_picture_event(
                    EventSeverity::Info,
                    links,
                    CapturePayloadDraft::completed(
                        EventAction::CaptureObserve,
                        EffectDisposition::Performed,
                        width,
                        height,
                        AuditInput::new(),
                    ),
                )?;
            }
            Some((_, cause)) if asked => {
                self.append_picture_event(
                    EventSeverity::Error,
                    links,
                    CapturePayloadDraft::failed_with_causes(
                        EventAction::CaptureObserve,
                        DiagnosticCode::RuntimeDiagnostic,
                        EffectDisposition::Performed,
                        cause.clone(),
                        None,
                        None,
                        AuditInput::new(),
                    ),
                )?;
            }
            Some(_) => {}
        }
        let stored = refused.is_none();
        if job.after
            && let Some((absence, cause)) = refused
        {
            self.record_after_absence(&job.links, absence, Some(cause))?;
        }
        self.picture_settled(job, stored);
        Ok(())
    }

    /// The frame of `job` is stored or not. Not stored, the latest press on it since stores it again.
    /// `job` goes after the queue's lock, as its place asks: a parameter outlives every local.
    fn picture_settled(&self, mut job: PictureJob, stored: bool) {
        let mut queue = self.live_pictures.queue();
        let Some(known) = queue
            .devices
            .get_mut(&job.links.device)
            .and_then(|pictures| {
                pictures
                    .known
                    .iter_mut()
                    .find(|known| known.frame_id == job.frame_id)
            })
        else {
            return;
        };
        let again = known.again.take().filter(|_| !stored);
        known.state = match (stored, &again) {
            (true, _) => FrameState::Stored,
            (false, Some(_)) => FrameState::Waiting,
            (false, None) => FrameState::Failed,
        };
        if let Some((links, at_unix_ms)) = again {
            job.links = links;
            job.at_unix_ms = at_unix_ms;
            job.after = false;
            queue.work.push_back(Work::Store(job));
        }
    }

    /// Writes the picture of `job` as a PNG of its full size through the one exit every captured
    /// frame takes, which records the artifact and its pin; answers what kept it from being written.
    /// A panic over its pixels is this picture's.
    fn put_press_picture(&self, job: &PictureJob, links: &EventLinksDraft) -> Option<Refusal> {
        let put = catch_unwind(AssertUnwindSafe(|| {
            let png = picture_png(&job.picture)?;
            let mut sink = online_observation::ObservationArtifactSink {
                ledger: &self.ledger,
                events: &self.events,
                verified: None,
                frame_retention: Some((self.owner_epoch, job.links.reason)),
            };
            let retention = if job.links.reason == ArtifactPinReason::Lab {
                RetentionClass::DebugFull
            } else {
                RetentionClass::Adaptive
            };
            sink.publish_frame(
                &self.artifacts,
                ArtifactWriteRequest::new(
                    ArtifactKind::CaptureFrame,
                    &png,
                    ArtifactWriteContext::new(
                        job.links.artifacts.clone().with_frame_id(job.frame_id),
                        links.clone(),
                        job.at_unix_ms,
                    ),
                    ArtifactIssuePolicy::new(
                        ArtifactProducer::CaptureStore,
                        retention,
                        ArtifactRedactionState::NotRequired,
                    ),
                ),
                None,
            )
            .map(|_| ())
        }));
        match put {
            Ok(Ok(())) => None,
            Ok(Err(error)) => {
                // Only the capacity gate's own refusal is not fatal to the store.
                let absence = if error.capacity().is_some() && !error.is_fatal() {
                    LiveViewPictureAbsence::Capacity
                } else {
                    LiveViewPictureAbsence::StoreFailed
                };
                // What is fatal to the store ends this picture and not the Runtime.
                Some((
                    absence,
                    RuntimeHostError::artifact_read(error).record_outcome(),
                ))
            }
            Err(_) => Some((
                LiveViewPictureAbsence::StoreFailed,
                Outcome::new(HostCode::RuntimeThreadPanicked).operation(CONTROL),
            )),
        }
    }

    fn record_after_absence(
        &self,
        links: &PressLinks,
        absence: LiveViewPictureAbsence,
        cause: Option<Outcome>,
    ) -> RuntimeHostResult<()> {
        let outcome = Outcome::new(LiveViewCode::AfterPictureAbsent)
            .operation(CONTROL)
            .live_view_picture_absence(absence);
        let outcome = match cause {
            Some(cause) => outcome.caused_by(cause),
            None => outcome,
        };
        self.append_lifecycle_observed(
            RuntimeLifecyclePhase::DeviceStateObserved { outcome },
            links.events.clone(),
        )
        .map(|_| ())
    }

    /// One capture record of a picture, written as every record is but not handed to the pipeline
    /// monitor ([`Self::append_event_raw`] hands it over).
    fn append_picture_event(
        &self,
        severity: EventSeverity,
        links: EventLinksDraft,
        payload: CapturePayloadDraft,
    ) -> RuntimeHostResult<()> {
        let gate = lock(&self.fact_write_gate, HostLocation::AppendRuntimeEvent)?;
        self.append_event_under_fact_gate(
            severity,
            EventSource::Device,
            OriginModule::Capture,
            EventActor::Runtime,
            links,
            payload,
        )?;
        self.synchronize_after_append(gate, None)
    }
}

/// Starts the thread that stores the pictures of `shared`.
fn start_picture_thread(
    shared: Arc<HostShared>,
) -> std::io::Result<JoinHandle<RuntimeHostResult<()>>> {
    // Windows' own refusal: not enough memory.
    #[cfg(test)]
    if shared.live_pictures.unstartable.load(Ordering::Acquire) {
        return Err(std::io::Error::from_raw_os_error(8));
    }
    thread::Builder::new()
        .name("actingd-live-pictures".to_owned())
        .spawn(move || {
            let ended = shared.store_press_pictures();
            if let Err(error) = &ended
                && error.is_fatal()
            {
                shared.fatal.mark(error.clone())?;
            }
            ended
        })
}

/// `picture` at its full size as a PNG of RGB8 pixels, as the other backends' frames are stored.
fn picture_png(picture: &LiveStreamPicture) -> ArtifactStoreResult<Vec<u8>> {
    let (width, height) = picture.size();
    let count = width as usize * height as usize;
    let mut pixels = vec![0; count * 4];
    if !picture.write_rgba8(width, height, &mut pixels) {
        return Err(ArtifactStoreError::device(
            "the video's picture has no pixels of its own size",
        ));
    }
    // The video is opaque: each pixel's fourth byte goes, in place.
    for pixel in 1..count {
        pixels.copy_within(pixel * 4..pixel * 4 + 3, pixel * 3);
    }
    pixels.truncate(count * 3);
    encode_png_fast(width, height, &pixels, PixelFormat::Rgb8)
        .map_err(|error| ArtifactStoreError::device(error.to_string()))
}

/// Tests: what the control of a window does at a press, in its order, and what the gate looks at.
#[cfg(test)]
impl RuntimeHost {
    /// A tap by `request` under `token` on `frame`: bound, sent with the bound frame in its intent,
    /// stored, and the later picture expected, above the stream's newest number before the tap.
    /// Answers what was bound: the frame's identity, or why there is none; the tap's failure when the
    /// device fails it.
    ///
    /// **The real caller hands the picture over whether the press succeeds or fails**, and does it
    /// between the intent and the finger; only a press whose intent was not written drops what it
    /// bound. No such place is open to a test's input, so here it is handed over behind the input, of
    /// which every tap these tests send wrote its intent, before the input's answer is looked at.
    pub(crate) fn press_on_video_for_test(
        &self,
        sent_as: (&RuntimeRequest, &LeaseToken, ConnectionId),
        frame: &PressFrame,
        settings: PressPictureSettings,
    ) -> RuntimeHostResult<Result<FrameId, LiveViewPictureAbsence>> {
        self.press_with_picture_for_test(sent_as, frame, settings, true)
    }

    /// [`Self::press_on_video_for_test`], and with `on_video` unset an input that is no press on a
    /// window's video, whose own picture is recorded behind its intent all the same.
    pub(crate) fn press_with_picture_for_test(
        &self,
        (request, token, connection): (&RuntimeRequest, &LeaseToken, ConnectionId),
        frame: &PressFrame,
        settings: PressPictureSettings,
        on_video: bool,
    ) -> RuntimeHostResult<Result<FrameId, LiveViewPictureAbsence>> {
        let shared = self.shared_ref(CONTROL)?;
        let request = request.validate().expect("a valid request");
        let device = shared.device_key(token.instance_id());
        let bound = shared.bind_press_picture(device, frame, settings)?;
        let named = bound
            .as_ref()
            .map(BoundPicture::frame_id)
            .map_err(|word| *word);
        let above = match frame.stream.wait_newer(0, Duration::ZERO) {
            LiveStreamWait::Picture(newest) => newest.sequence(),
            LiveStreamWait::Unchanged | LiveStreamWait::Ended => 0,
        };
        let sent = shared.input(
            &request,
            token,
            &InputAction::Tap { x: 1, y: 1 },
            connection,
            ExecutionBackendProvenance::PhysicalDevice,
            input::RuntimeInputContext {
                before_frame_id: named.ok(),
                ..input::RuntimeInputContext::default()
            },
        );
        // A reader knows a press by the record of what it was made on, wherever that lies: here behind
        // the picture, of a window's press before it.
        let (width, height) = frame.picture.size();
        let fate = match &bound {
            Ok(bound) if bound.shared() => LiveViewPressPictureFate::Shared,
            Ok(_) => LiveViewPressPictureFate::Bound,
            Err(LiveViewPictureAbsence::Capacity) => LiveViewPressPictureFate::Capacity,
            Err(_) => LiveViewPressPictureFate::Busy,
        };
        let mapped = Outcome::new(LiveViewCode::PressMapped)
            .operation(CONTROL)
            .frame_seq(frame.frame_seq)
            .geometry_seq(frame.geometry_seq)
            .source_seq(frame.picture.sequence())
            .image_width(width)
            .image_height(height)
            .video_width(width)
            .video_height(height)
            .screen_width(width)
            .screen_height(height)
            .crop_left(0_u32)
            .crop_top(0_u32)
            .press_points([live_video::point_record(((1, 1), (1, 1)))])
            .frame_age_ms(0_u64)
            .live_view_press_picture(fate);
        let links = PressLinks::of(&request, device, token, None);
        if let Ok(bound) = bound {
            shared.store_press_picture(bound, links.clone())?;
        }
        if on_video {
            shared.append_lifecycle_observed(
                RuntimeLifecyclePhase::DeviceStateObserved { outcome: mapped },
                links.events,
            )?;
        }
        let (sent, _) = sent.map_err(|failure| *failure.error)?;
        let RuntimeResult::InputCommitted { action_id } = sent.result else {
            panic!("a committed tap");
        };
        shared.expect_after_picture(
            PressLinks::of(&request, device, token, Some(action_id)),
            &frame.stream,
            above,
            settings,
        )?;
        Ok(named)
    }

    pub(crate) fn bind_press_picture_for_test(
        &self,
        instance: InstanceId,
        frame: &PressFrame,
        settings: PressPictureSettings,
    ) -> RuntimeHostResult<Result<BoundPicture, LiveViewPictureAbsence>> {
        let shared = self.shared_ref(CONTROL)?;
        shared.bind_press_picture(shared.device_key(instance), frame, settings)
    }

    /// What was bound alone is handed over for the press `request` under `token`, and the later
    /// picture expected. No input is sent, so neither picture names an action.
    pub(crate) fn hand_over_press_picture_for_test(
        &self,
        (request, token): (&RuntimeRequest, &LeaseToken),
        bound: BoundPicture,
        settings: PressPictureSettings,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(CONTROL)?;
        let request = request.validate().expect("a valid request");
        let device = shared.device_key(token.instance_id());
        let links = PressLinks::of(&request, device, token, None);
        let PressFrame {
            stream, picture, ..
        } = bound.frame().clone();
        shared.store_press_picture(bound, links.clone())?;
        shared.expect_after_picture(links, &stream, picture.sequence(), settings)
    }

    pub(crate) fn end_press_pictures_for_test(
        &self,
        instance: InstanceId,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(CONTROL)?;
        shared.end_press_pictures(shared.device_key(instance))
    }

    /// The Runtime's stop of the pictures, as its shutdown runs it; the host goes on.
    pub(crate) fn stop_press_pictures_for_test(&self) -> RuntimeHostResult<()> {
        self.shared_ref(CONTROL)?.stop_press_pictures()
    }

    /// How much waits that nobody took up yet, whether the Runtime's stop began, and whether there is
    /// a thread that the stop did not take to join.
    pub(crate) fn press_pictures_state_for_test(&self) -> RuntimeHostResult<(usize, bool, bool)> {
        let queue = self.shared_ref(CONTROL)?.live_pictures.queue();
        Ok((
            queue.work.len(),
            queue.stop_by_monotonic_ms.is_some(),
            queue.thread.is_some(),
        ))
    }

    /// Whether nothing waits to be stored and no later picture is still to come.
    pub(crate) fn press_pictures_settled_for_test(&self) -> RuntimeHostResult<bool> {
        let queue = self.shared_ref(CONTROL)?.live_pictures.queue();
        Ok(queue.places == 0 && queue.work.is_empty() && queue.next_due().is_none())
    }

    /// The thread takes nothing up while `held`; letting it go wakes it.
    pub(crate) fn hold_press_pictures_for_test(&self, held: bool) -> RuntimeHostResult<()> {
        let pictures = &self.shared_ref(CONTROL)?.live_pictures;
        let queue = pictures.queue();
        pictures.held.store(held, Ordering::Release);
        drop(queue);
        pictures.changed.notify_all();
        Ok(())
    }

    /// While `refused`, the system does not start the thread.
    pub(crate) fn refuse_press_pictures_thread_for_test(
        &self,
        refused: bool,
    ) -> RuntimeHostResult<()> {
        self.shared_ref(CONTROL)?
            .live_pictures
            .unstartable
            .store(refused, Ordering::Release);
        Ok(())
    }
}
