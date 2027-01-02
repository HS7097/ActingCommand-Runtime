// SPDX-License-Identifier: AGPL-3.0-only

//! A window that has the device and acts on its live video itself (since 0.12.206; `runtime-client`
//! 57; `contracts/live-view.md`, "Control on the live video"). There is no picture to ask for first:
//! the person presses on a frame the window showed, and its number comes with the gesture.
//!
//! **Before the first press** ([`HostShared::read_window_screen`]) the device is confirmed to be the
//! one the window was opened on, its touch is opened, no capture, and the touch says what screen its
//! presses land on. That has to be the main one, the only one the video shows. What was read and the
//! session that read it stay with the control; once that session is gone, whoever closed it, all of
//! it is done again before the next press. While it is there the device is the one that was confirmed,
//! and a screen that turned is read again through it and nothing else is asked.
//!
//! **A press** ([`HostShared::aim_window_press`], [`HostShared::send_window_press`]) is refused for
//! all that can be known beforehand without an intent and without a picture taken. Nothing on its
//! connection can renew the window before it is answered, so the press keeps the window for itself
//! ([`HostShared::keep_control_window`]); a gesture that no lease of a window lasts for is one of those
//! refused beforehand. Its intent names the picture of the frame. Behind it comes one record of what was
//! pressed on and where that is on the device, then the picture is handed over, whatever becomes of the
//! press. The last look ([`VideoPress::land`]) is the input backend's own, on the device's thread: the
//! lease and the connection as for every window, then whether the frame is too old or of another
//! geometry by now, and in the backend the screen once more. Where the way there took longer than the
//! margin the window was kept with, or than an emulator's command had to spare, the gesture does not fit
//! into what is left: each look on that way refuses it with one code ([`time_ran_out`]).
//!
//! **A refusal leaves the window the device**, and the next press goes by what this one found: a
//! screen read anew replaces the known one whole, its size and its rotation, and one that could only
//! be told to be another is read again. A press on a frame that shows a screen of another size than the
//! known one, as the device says it is now, is made: the person saw it turned. Half a turn no frame
//! shows, so the press that finds it is refused, but for one that came on top of a turn to the side
//! which the window shows: the sizes alone are compared then, and the press goes by the screen as it is.

use super::live_control::{Control, completed, control_refusal};
use super::live_input::{LiveBasis, LiveInput};
use super::live_picture::{BoundPicture, PressLinks, PressPictureSettings};
use super::live_press::{Fresh, LateCause, Placed, PointRefusal, PressFrames, VideoRefusal};
use super::live_view::unix_ms_at;
use super::resource_fence::UnconfirmedResources;
use super::*;
use crate::codes::{
    LiveViewCode, LiveViewGeometryPart, LiveViewLateCause, LiveViewPictureAbsence,
    LiveViewPressPictureFate, LiveViewVideoProblem,
};
use crate::error::spelled;
use actingcommand_contract::outcome::Record;
use actingcommand_contract::{
    LiveViewControlAnswer, LiveViewGesture, LiveViewPressPicture, LiveViewPressUnpictured,
    MAX_LIVE_VIEW_TTL_MS,
};
use actingcommand_device::{
    InputBridgeGesture, InputCheckStop, InputScreen, InputScreenPart, InputScreenState, LiveStream,
    TouchBackendName, acipb_hold_limit,
};
use actingcommand_execution_kernel::{CaptureGeometrySessionRef, ExecutionKernelCode};
use actingcommand_runtime_config::LiveViewControlSettings;
use std::sync::PoisonError;

const CONTROL: ContractLocation = ContractLocation::LiveViewControl;

/// Tests: `live_view.control.*` as the shipped defaults file says.
#[cfg(test)]
pub(super) fn shipped_control_settings() -> LiveViewControlSettings {
    actingcommand_runtime_config::EffectiveConfig::default()
        .live_view()
        .expect("the shipped live_view section")
        .control
}

/// The device's main screen as the window's presses go by it, and the session that read it, the only
/// one they go through.
#[derive(Clone)]
pub(super) struct WindowScreen {
    reader: Arc<CaptureGeometrySessionRef>,
    screen: InputScreen,
    touch: TouchBackendName,
}

/// A point of a gesture, on the frame and on the device.
type PressPoint = ((u32, u32), (i32, i32));

/// A gesture on a frame of the window's video that nothing known so far refuses.
pub(super) struct AimedPress {
    on: WindowScreen,
    frames: Arc<PressFrames>,
    fresh: Fresh,
    placed: Placed,
    action: InputAction,
    points: Vec<PressPoint>,
    gesture_ms: u64,
}

impl AimedPress {
    /// How long the finger stays on the device. An emulator's tap is as long as its own setting says,
    /// and its worker asks about that.
    fn contact(&self) -> Option<Duration> {
        match self.action {
            InputAction::Tap { x, y } if self.on.touch == TouchBackendName::Acipb => {
                Some(InputBridgeGesture::Tap { at: (x, y) }.planned().0)
            }
            InputAction::Tap { .. } => None,
            _ => Some(Duration::from_millis(self.gesture_ms)),
        }
    }
}

/// How much longer than its gesture a press keeps its window: for all that comes before the finger,
/// and for the answer, before which the console cannot renew the window itself.
fn press_margin(settings: &LiveViewControlSettings) -> Duration {
    Duration::from_millis(settings.press_margin_ms)
}

/// A press on its way to the device.
pub(super) struct VideoPress {
    on: WindowScreen,
    frames: Arc<PressFrames>,
    frame_seq: u64,
    gesture_ms: u64,
    /// What an emulator's input command keeps of its time for the lift that ends the gesture.
    lift_reserve: Duration,
    /// Until the intent is written, which names it.
    bound: Mutex<Option<BoundPicture>>,
    links: PressLinks,
    mapped: Outcome,
    found: Mutex<Found>,
}

/// What a press found on its way.
#[derive(Default)]
struct Found {
    /// The stream and the number of its newest picture as the finger was about to come down.
    newest: Option<(LiveStream, u64)>,
    /// Why the last look held the finger back.
    stopped: Option<Stop>,
    screen: ScreenNow,
}

#[derive(Clone, Copy)]
enum Stop {
    Video(VideoRefusal),
    /// The gesture takes as long as the window, its hold or an emulator's command has left for it, or
    /// longer.
    OutOfTime {
        required: Duration,
        remaining: Duration,
    },
}

/// What a press says of the screen the next one goes by.
#[derive(Clone, Copy, Default)]
enum ScreenNow {
    #[default]
    AsKnown,
    Is(InputScreen),
    /// Another one, and not read.
    Unread,
}

fn refused(with: LiveViewCode) -> RuntimeHostError {
    RuntimeHostError::request(with, CONTROL, RuntimeErrorCode::InvalidRequest)
}

pub(super) fn denied(error: RuntimeHostError) -> RequestFailure {
    RequestFailure::request(error, RuntimeReceiptState::Denied, None)
}

fn busy() -> RequestFailure {
    control_refusal(LiveViewCode::ControlBusy)
}

fn unusable(problem: LiveViewVideoProblem) -> RuntimeHostError {
    refused(LiveViewCode::ControlVideoUnusable)
        .with_outcome_values(|outcome| outcome.live_view_video_problem(problem))
}

fn geometry_changed(part: LiveViewGeometryPart) -> RuntimeHostError {
    refused(LiveViewCode::ControlGeometryChanged)
        .with_outcome_values(|outcome| outcome.live_view_geometry_part(part))
}

fn too_long(required: Duration, limit: Duration) -> RuntimeHostError {
    refused(LiveViewCode::ControlGestureTooLong)
        .with_outcome_values(|outcome| outcome.required_ms(required).limit_ms(limit))
}

/// A gesture of `required`, which has to stay under `limit` for a window to last for it, however it is
/// kept. The window keeps the device.
fn outlasts_window(required: Duration, limit: Duration) -> RuntimeHostError {
    refused(LiveViewCode::ControlGestureOutlastsWindow)
        .with_outcome_values(|outcome| outcome.required_ms(required).limit_ms(limit))
}

/// A gesture of `required`, which its window was kept for, met `remaining` of the window, of the hold or
/// of an emulator's command on its way to the finger. It is none too long: made again, it has all of that
/// time again. The window keeps the device.
pub(super) fn time_ran_out(required: Duration, remaining: Duration) -> RuntimeHostError {
    refused(LiveViewCode::ControlTimeRanOut)
        .with_outcome_values(|outcome| outcome.required_ms(required).remaining_ms(remaining))
}

fn video_refused(refusal: VideoRefusal) -> RuntimeHostError {
    let late = match refusal {
        VideoRefusal::StreamEnded => return unusable(LiveViewVideoProblem::NotLive),
        VideoRefusal::GeometryChanged => return geometry_changed(LiveViewGeometryPart::Size),
        VideoRefusal::TooLate(late) => late,
    };
    let cause = match late.cause {
        LateCause::Behind => LiveViewLateCause::Behind,
        LateCause::Superseded => LiveViewLateCause::Superseded,
        LateCause::Gesture => LiveViewLateCause::Gesture,
    };
    refused(LiveViewCode::ControlVideoLate).with_outcome_values(|outcome| {
        let outcome = outcome.live_view_late_cause(cause).limit_ms(late.limit_ms);
        match late.late_ms {
            Some(late_ms) => outcome.elapsed_ms(late_ms),
            None => outcome,
        }
    })
}

/// The screen a press is for from now on, as it was read: a phone's with its rotation, an emulator's
/// without.
const fn screen_read(now: InputScreenState) -> InputScreen {
    InputScreen {
        width: now.width,
        height: now.height,
        rotation: now.rotation,
    }
}

const fn size_of(screen: InputScreen) -> (u32, u32) {
    (screen.width, screen.height)
}

/// What a person is told of a screen that is `now` and was another one: that the window shows it by
/// now, or cannot tell it from the other, so that they can press again at once; or that it will.
fn changed_part(frames: &PressFrames, now: InputScreen) -> LiveViewGeometryPart {
    let shows = frames
        .newest()
        .and_then(|frame| frame.placed_on())
        .map(|placed| placed.display);
    if shows == Some(size_of(now)) {
        LiveViewGeometryPart::Rotation
    } else {
        LiveViewGeometryPart::Size
    }
}

impl VideoPress {
    fn found(&self) -> MutexGuard<'_, Found> {
        self.found.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn reader(&self) -> &CaptureGeometrySessionRef {
        &self.on.reader
    }

    pub(super) const fn screen(&self) -> InputScreen {
        self.on.screen
    }

    pub(super) const fn touch(&self) -> TouchBackendName {
        self.on.touch
    }

    /// The intent is written: what was pressed on is recorded under `links`, the input's own, and its
    /// picture is handed over, whatever becomes of that record or of the press. In this order, for the
    /// thread that stores the picture writes to the ledger at once, and the finger would wait behind it
    /// for the record.
    pub(super) fn intent_written(
        &self,
        host: &HostShared,
        links: EventLinksDraft,
    ) -> RuntimeHostResult<()> {
        #[cfg(test)]
        run_press_hook(&host.written_press_hook_for_test)?;
        let recorded = host
            .append_lifecycle_observed(
                RuntimeLifecyclePhase::DeviceStateObserved {
                    outcome: self.mapped.clone(),
                },
                links,
            )
            .map(|_| ());
        let bound = self
            .bound
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let handed = bound.map_or(Ok(()), |bound| {
            host.store_press_picture(bound, self.links.clone())
        });
        match (recorded, handed) {
            (Ok(()), handed) => handed,
            (Err(error), Ok(())) => Err(error),
            (Err(error), Err(picture)) => Err(error.with_related_failure("picture", &picture)),
        }
    }

    /// The last look before the finger comes down, on the device's thread: whether the frame may
    /// still be pressed on, and whether the command of an emulator, which has `left` of its time,
    /// lasts for the whole gesture and its lift (`planned`, once its backend has the plan). Where it does
    /// not, the way here took the time: a hold or a drag that the whole command is too short for was not
    /// aimed. Only a tap's own length, an emulator's setting, nobody compared with it before. An emulator
    /// says its screen before it waits for its vendor's gate and not again, so a picture of another
    /// geometry that came meanwhile is all there is to tell that it turned.
    pub(super) fn land(
        &self,
        host: &HostShared,
        planned: Option<Duration>,
        left: Option<Duration>,
    ) -> RuntimeHostResult<bool> {
        // The window's frames are timed on the clock itself, not from the Runtime's start.
        let now_ms = host.clock.sample()?.monotonic_ms;
        let judged = self
            .frames
            .judge_on_stream(self.frame_seq, self.gesture_ms, now_ms);
        let remaining = left.map(|left| left.saturating_sub(self.lift_reserve));
        let mut found = self.found();
        found.stopped = match judged {
            Err(refusal) => Some(Stop::Video(refusal)),
            Ok((fresh, stream)) => {
                found.newest = Some((stream, fresh.stream_seq));
                planned
                    .zip(remaining)
                    .filter(|(required, remaining)| required >= remaining)
                    .map(|(required, remaining)| Stop::OutOfTime {
                        required,
                        remaining,
                    })
            }
        };
        Ok(found.stopped.is_none())
    }

    /// The last look found no more than `remaining` of the window or the hold for a gesture of
    /// `required`, and the finger stays up.
    pub(super) fn out_of_time(&self, required: Duration, remaining: Duration) {
        self.found().stopped = Some(Stop::OutOfTime {
            required,
            remaining,
        });
    }

    /// A press that confirmedly did not touch the device, in the window's own words. The screen says
    /// why before the session does: a session may close under a press the screen already refused.
    pub(super) fn refusal(&self, error: &ExecutionKernelError) -> RuntimeHostError {
        let context = error.failure_context();
        if let Some(change) = context.input_screen_change() {
            if change.part == InputScreenPart::Display {
                return refused(LiveViewCode::ControlOtherDisplay);
            }
            let now = screen_read(change.now);
            self.found().screen = ScreenNow::Is(now);
            return geometry_changed(changed_part(&self.frames, now));
        }
        let stopped = self.found().stopped;
        match (context.input_check_stop(), stopped) {
            (Some(InputCheckStop::Lease), _) => return refused(LiveViewCode::ControlLost),
            (Some(InputCheckStop::Cancelled), _) => return refused(LiveViewCode::ControlInvalid),
            (Some(InputCheckStop::Deadline), Some(Stop::Video(refusal))) => {
                return video_refused(refusal);
            }
            (
                Some(InputCheckStop::Deadline),
                Some(Stop::OutOfTime {
                    required,
                    remaining,
                }),
            ) => return time_ran_out(required, remaining),
            (Some(InputCheckStop::Deadline), None) | (None, _) => {}
        }
        let refusal = if spelled(
            error.code().as_str(),
            &[
                ExecutionKernelCode::ExecutionSessionClosed.code(),
                ExecutionKernelCode::ExecutionSessionClosePending.code(),
            ],
        ) {
            // Another work's failure closed it. The next press asks for the device and its screen
            // again.
            refused(LiveViewCode::ControlBusy)
        } else if context.acipb_failure().is_some() {
            // The phone saw it turn between the last read and the finger, and said no more.
            self.found().screen = ScreenNow::Unread;
            geometry_changed(LiveViewGeometryPart::Rotation)
        } else {
            refused(LiveViewCode::ControlUnsupported)
        };
        refusal.with_caused_by(
            RuntimeHostError::execution(HostLocation::ExecuteInputBackend, error).outcome(),
        )
    }
}

/// `gesture` on the device, each of its points placed by `place`, with its points on both.
fn placed_gesture(
    gesture: LiveViewGesture,
    place: impl Fn(u32, u32) -> Result<(i32, i32), RequestFailure>,
) -> Result<(InputAction, Vec<PressPoint>), RequestFailure> {
    Ok(match gesture {
        LiveViewGesture::Tap { x, y } => {
            let at = place(x, y)?;
            (InputAction::Tap { x: at.0, y: at.1 }, vec![((x, y), at)])
        }
        LiveViewGesture::LongTap { x, y, duration_ms } => {
            let at = place(x, y)?;
            let action = InputAction::LongTap {
                x: at.0,
                y: at.1,
                duration_ms,
            };
            (action, vec![((x, y), at)])
        }
        LiveViewGesture::Swipe {
            from_x,
            from_y,
            to_x,
            to_y,
            duration_ms,
        } => {
            let from = place(from_x, from_y)?;
            let to = place(to_x, to_y)?;
            let action = InputAction::Swipe {
                x1: from.0,
                y1: from.1,
                x2: to.0,
                y2: to.1,
                duration_ms,
            };
            (action, vec![((from_x, from_y), from), ((to_x, to_y), to)])
        }
        LiveViewGesture::Back {} => return Err(control_refusal(LiveViewCode::ControlUnsupported)),
    })
}

impl HostShared {
    /// Confirms that the device is the one the window was opened on, opens its touch and reads the
    /// screen its presses land on, which the control keeps. `None`: another window's check of the
    /// device is under way, or somebody is at it for a moment; nothing was asked of it, and the
    /// caller comes back. Under the device's admission guard for all that reaches the device.
    pub(super) fn read_window_screen(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        control: &Control,
        token: &LeaseToken,
    ) -> Result<Option<WindowScreen>, RequestFailure> {
        use super::display_stream::TargetCheck;

        // Outside every lock, as before the first picture of a control on pictures: what is under
        // the emulator's number can have become another while the window waited, or since its
        // session closed.
        let same = self.check_control_target(control.instance_id(), control.alias())?;
        self.check_live_control(control, token)?;
        match same {
            TargetCheck::Same => {}
            TargetCheck::UnderWay => return Ok(None),
            TargetCheck::NotSame => {
                control.revoke();
                return Err(control_refusal(LiveViewCode::ControlUnavailable));
            }
        }
        self.ask_window_screen(request, control, token, None)
    }

    /// Reads the screen of the device anew, which `known` says was another one, and keeps it with the
    /// control. Nobody is asked whether the device is still the one the window was opened on: that is
    /// so while the session that read `known` is there, and a Manager that does not answer just then
    /// would take the device from the window. `None` also when that session closed by now; the caller
    /// comes back and finds it gone.
    fn reread_window_screen(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        control: &Control,
        token: &LeaseToken,
        known: &WindowScreen,
    ) -> Result<Option<WindowScreen>, RequestFailure> {
        self.ask_window_screen(request, control, token, Some(&known.reader))
    }

    /// The screen the device's touch says its presses land on now, which the control keeps. `through`:
    /// by this session of it alone, whose device is the confirmed one.
    fn ask_window_screen(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        control: &Control,
        token: &LeaseToken,
        through: Option<&CaptureGeometrySessionRef>,
    ) -> Result<Option<WindowScreen>, RequestFailure> {
        let instance = token.instance_id();
        let guard = self.instance_guard(instance)?;
        let Some(admission) = self.try_lock_admission(&guard, instance)? else {
            return Ok(None);
        };
        if let Some(through) = through
            && !self.window_session_usable(through)?
        {
            return Ok(None);
        }
        self.check_live_control(control, token)?;
        let registered = self.validated_instance(request, token, control.connection_id())?;
        if registered.instance_id() != control.instance_id()
            || registered.instance_alias != control.alias()
        {
            return Err(control_refusal(LiveViewCode::ControlInvalid));
        }
        let touch = self.video_touch(&registered)?;
        self.prepare_live_control_capture(request, control, token, &admission)?;
        self.check_live_control(control, token)?;
        let links = request.event_links(Some(instance), Some(token.lease_id()), None);
        let registration = self.mark_resources_in_use()?;
        let (read, reader) = match self
            .execution()?
            .read_input_screen(control.alias(), registration)
        {
            Ok(read) => read,
            Err(error) => return Err(self.window_screen_unread(error, instance, links, &admission)),
        };
        self.append_session_opens(
            Ok(&read.backend_open_observations),
            links,
            EventSource::Device,
            OriginModule::DeviceProxy,
            true,
        )?;
        if through.is_some_and(|through| !through.same_session(&reader)) {
            // Closed since, and this one opened in its place on a device nobody confirmed.
            return Ok(None);
        }
        control.confirm_target();
        if !read.screen.main_display {
            return Err(control_refusal(LiveViewCode::ControlOtherDisplay));
        }
        let screen = WindowScreen {
            reader: Arc::new(reader),
            screen: screen_read(read.screen),
            touch,
        };
        control.set_screen(Some(screen.clone()))?;
        Ok(Some(screen))
    }

    /// The touch did not open or did not answer its screen: its session is closed, as after every
    /// failed use of a device, and the request fails with the touch's own code.
    fn window_screen_unread(
        &self,
        error: ExecutionKernelError,
        instance: InstanceId,
        links: EventLinksDraft,
        admission: &MutexGuard<'_, ()>,
    ) -> RequestFailure {
        let settled = (|| {
            self.append_session_opens(
                Err(&error),
                links.clone(),
                EventSource::Device,
                OriginModule::DeviceProxy,
                true,
            )?;
            let error =
                self.finish_capture_failure_while_guarded(error, links.clone(), admission)?;
            let failed = RuntimeHostError::instance_operation(
                HostLocation::ExecuteInputBackend,
                &error,
                Some(instance),
            );
            let settled = self.settle_unconfirmed_resources(&failed, Some(instance), links)?;
            RuntimeHostResult::Ok((failed, settled))
        })();
        match settled {
            Err(error) => RequestFailure::poison_without_terminal(error),
            Ok((failed, UnconfirmedResources::Confirmed)) => {
                RequestFailure::request(failed, RuntimeReceiptState::Failed, None)
            }
            Ok((_, UnconfirmedResources::Fenced(fence))) => {
                RequestFailure::fence_without_terminal(fence)
            }
            Ok((failed, UnconfirmedResources::Retained)) => {
                RequestFailure::poison_without_terminal(failed)
            }
        }
    }

    /// Whether the session `reader` names can still be pressed through, read from memory.
    fn window_session_usable(&self, reader: &CaptureGeometrySessionRef) -> RuntimeHostResult<bool> {
        self.execution()?
            .screen_session_usable(reader)
            .map_err(|error| RuntimeHostError::execution(CONTROL, &error))
    }

    /// The screen the control knows, while the session that read it can still be pressed through;
    /// else the device is confirmed and its screen read again. One that turned in between is not
    /// pressed on by surprise: this press is refused, the next one goes by it. But one of another size
    /// that the window shows by now is no surprise to who sees it.
    fn window_screen(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        control: &Control,
        token: &LeaseToken,
        frames: &PressFrames,
    ) -> Result<WindowScreen, RequestFailure> {
        let known = control.screen()?;
        if let Some(known) = &known
            && self.window_session_usable(&known.reader)?
        {
            return Ok(known.clone());
        }
        let now = self
            .read_window_screen(request, control, token)?
            .ok_or_else(busy)?;
        if let Some(known) = known
            && known.screen != now.screen
        {
            let part = changed_part(frames, now.screen);
            let seen = size_of(known.screen) != size_of(now.screen)
                && part == LiveViewGeometryPart::Rotation;
            if !seen {
                return Err(denied(geometry_changed(part)));
            }
        }
        Ok(now)
    }

    /// `gesture`, made on the frame `frame_seq` of the geometry `geometry_seq`, on the device:
    /// refused for all that is known before anything is written, pictured or sent.
    pub(super) fn aim_window_press(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        control: &Control,
        token: &LeaseToken,
        (frame_seq, geometry_seq): (u64, u64),
        gesture: LiveViewGesture,
    ) -> Result<AimedPress, RequestFailure> {
        let gesture_ms = match gesture {
            LiveViewGesture::Tap { .. } => 0,
            LiveViewGesture::LongTap { duration_ms, .. }
            | LiveViewGesture::Swipe { duration_ms, .. } => duration_ms,
            LiveViewGesture::Back {} => {
                return Err(control_refusal(LiveViewCode::ControlUnsupported));
            }
        };
        let (connection, view_id, id) = (control.connection_id(), control.view_id(), control.id());
        let frames = self.watch_control_window(connection, view_id, id)?;
        let mut on = self.window_screen(request, control, token, &frames)?;
        let live = self.control_window_live(connection, view_id, id)?;
        let Some(newest) = frames.newest().filter(|_| live) else {
            return Err(denied(unusable(LiveViewVideoProblem::NotLive)));
        };
        if geometry_seq != newest.geometry_seq {
            return Err(denied(geometry_changed(LiveViewGeometryPart::Sequence)));
        }
        let now_ms = self.clock.sample()?.monotonic_ms;
        let fresh = frames
            .judge(frame_seq, gesture_ms, now_ms)
            .map_err(|refusal| denied(video_refused(refusal)))?;
        if geometry_seq != fresh.frame.geometry_seq {
            return Err(denied(geometry_changed(LiveViewGeometryPart::Sequence)));
        }
        let unknown = || denied(unusable(LiveViewVideoProblem::GeometryUnknown));
        let (action, points) = placed_gesture(gesture, |x, y| {
            fresh
                .frame
                .device_point(x, y)
                .map_err(|refusal| match refusal {
                    PointRefusal::Outside => control_refusal(LiveViewCode::ControlPointOutside),
                    PointRefusal::NotPlaced => unknown(),
                })
        })?;
        let placed = fresh.frame.placed_on().ok_or_else(unknown)?;
        if placed.display != size_of(on.screen) {
            // The video shows another screen than the one that was read. Which one it is now only
            // the device says. Where that is the one the person sees, the press is made on it.
            let before = on.screen;
            on = self
                .reread_window_screen(request, control, token, &on)?
                .ok_or_else(busy)?;
            if placed.display != size_of(on.screen) {
                return Err(if on.screen == before {
                    unknown()
                } else {
                    denied(geometry_changed(changed_part(&frames, on.screen)))
                });
            }
        }
        let required = Duration::from_millis(gesture_ms);
        if let Some(limit) = self.window_gesture_limit(control, on.touch, gesture)?
            && required >= limit
        {
            return Err(denied(too_long(required, limit)));
        }
        // What the touch could make, and the window cannot be kept for.
        let limit = Duration::from_millis(MAX_LIVE_VIEW_TTL_MS)
            .saturating_sub(press_margin(control.settings()));
        if required >= limit {
            return Err(denied(outlasts_window(required, limit)));
        }
        Ok(AimedPress {
            on,
            frames,
            fresh,
            placed,
            action,
            points,
            gesture_ms,
        })
    }

    /// What `gesture` has to stay under on the window's device, whatever its screen does; `None`
    /// where nothing bounds it. A phone ends a session it hears nothing from, which a hold is and a
    /// drag is not; an emulator's command has to last for the gesture and its lift.
    fn window_gesture_limit(
        &self,
        control: &Control,
        touch: TouchBackendName,
        gesture: LiveViewGesture,
    ) -> Result<Option<Duration>, RequestFailure> {
        let execution = self.execution()?;
        Ok(match (touch, gesture) {
            (_, LiveViewGesture::Tap { .. }) => None,
            (TouchBackendName::Acipb, LiveViewGesture::LongTap { .. }) => execution
                .acipb_idle_timeout(control.alias())
                .map(acipb_hold_limit),
            (TouchBackendName::NemuIpc, _) => {
                let resolved =
                    self.resolve_registered_backend(&self.resolve_instance(control.alias())?)?;
                resolved
                    .configuration()
                    .zip(execution.nemu_lift_reserve(control.alias()))
                    .map(|(configured, reserve)| {
                        Duration::from_millis(configured.input_command_timeout_ms)
                            .saturating_sub(reserve)
                    })
            }
            _ => None,
        })
    }

    /// The press `aimed`, sent as an input of its own under `token`: the window kept for it, its
    /// picture bound, its intent, what it was made on, the finger, and the picture after it expected.
    /// The caller saw to the hold first, which then has half a minute left at least, more than any
    /// gesture that was aimed takes: only the window's lease has to be made to last
    /// ([`LiveInput::validate`] still asks about both).
    pub(super) fn send_window_press(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        control: &Arc<Control>,
        token: &LeaseToken,
        aimed: AimedPress,
    ) -> Result<OperationSuccess, RequestFailure> {
        let contact = aimed.contact();
        let lasting = contact
            .unwrap_or_default()
            .saturating_add(press_margin(control.settings()));
        self.keep_control_window(control, lasting)?;
        let AimedPress {
            on,
            frames,
            fresh,
            placed,
            action,
            points,
            gesture_ms,
        } = aimed;
        #[cfg(test)]
        run_press_hook(&self.aimed_press_hook_for_test)?;
        // A host without it opens no window. That code says that the control is over, so it is.
        let host = self.own_handle.get().cloned().ok_or_else(|| {
            control.revoke();
            control_refusal(LiveViewCode::ControlUnavailable)
        })?;
        let lift_reserve = self
            .execution()?
            .nemu_lift_reserve(control.alias())
            .unwrap_or_default();

        // Nothing known refuses it any more: only now does it take a place among the pictures.
        let settings = PressPictureSettings::of(control.settings());
        let frame = fresh.frame;
        let (bound, fate, picture) = match frames.picture(frame.frame_seq) {
            None => unpictured(LiveViewPressUnpictured::NotKept),
            Some(pressed) => {
                match self.bind_press_picture(control.device(), &pressed, settings)? {
                    Ok(bound) => {
                        let fate = if bound.shared() {
                            LiveViewPressPictureFate::Shared
                        } else {
                            LiveViewPressPictureFate::Bound
                        };
                        let picture = LiveViewPressPicture::Bound {
                            frame_id: bound.frame_id(),
                            frame_seq: bound.frame().frame_seq,
                        };
                        (Some(bound), fate, picture)
                    }
                    Err(LiveViewPictureAbsence::Capacity) => {
                        unpictured(LiveViewPressUnpictured::Capacity)
                    }
                    Err(_) => unpictured(LiveViewPressUnpictured::Busy),
                }
            }
        };
        let frame_age_ms = self
            .clock
            .sample()?
            .monotonic_ms
            .saturating_sub(frame.arrived_at_ms);
        let mut mapped = Outcome::new(LiveViewCode::PressMapped)
            .operation(CONTROL)
            .frame_seq(frame.frame_seq)
            .geometry_seq(frame.geometry_seq)
            .source_seq(frame.stream_seq)
            .image_width(frame.image.0)
            .image_height(frame.image.1)
            .video_width(frame.video.0)
            .video_height(frame.video.1)
            .screen_width(on.screen.width)
            .screen_height(on.screen.height)
            .crop_left(placed.from.0)
            .crop_top(placed.from.1)
            .press_points(points.into_iter().map(point_record))
            .frame_age_ms(frame_age_ms)
            .live_view_press_picture(fate);
        if let Some(bound) = &bound {
            mapped = mapped.picture_frame_seq(bound.frame().frame_seq);
        }
        // The stream no longer knew how late it came.
        if frame.lag_ms != u64::MAX {
            mapped = mapped.video_lag_ms(frame.lag_ms);
        }
        if let Some(superseded_ms) = fresh.superseded_ms {
            mapped = mapped.superseded_ms(superseded_ms);
        }

        let before_frame_id = bound.as_ref().map(BoundPicture::frame_id);
        let press = Arc::new(VideoPress {
            on: on.clone(),
            frames,
            frame_seq: frame.frame_seq,
            gesture_ms,
            lift_reserve,
            bound: Mutex::new(bound),
            links: PressLinks::of(request, control.device(), token, None),
            mapped,
            found: Mutex::default(),
        });
        let sent = self.input(
            request,
            token,
            &action,
            control.connection_id(),
            ExecutionBackendProvenance::PhysicalDevice,
            RuntimeInputContext {
                before_frame_id,
                live: Some(LiveInput::new(
                    LiveBasis::Screen(Arc::clone(&press)),
                    Arc::clone(control),
                    contact,
                    host,
                )),
                ..RuntimeInputContext::default()
            },
        );
        let found = std::mem::take(&mut *press.found());
        match found.screen {
            ScreenNow::AsKnown => {}
            ScreenNow::Is(screen) => control.set_screen(Some(WindowScreen { screen, ..on }))?,
            ScreenNow::Unread => control.set_screen(None)?,
        }
        let (sent, _) = sent?;
        let RuntimeResult::InputCommitted { action_id } = sent.result else {
            return Err(receipt_error().into());
        };
        if let Some((stream, above)) = found.newest {
            self.expect_after_picture(
                PressLinks::of(request, control.device(), token, Some(action_id)),
                &stream,
                above,
                settings,
            )
            .map_err(|error| RequestFailure::poison(error, sent.terminal))?;
        }
        let answer = LiveViewControlAnswer::Pressed {
            view_id: control.view_id(),
            control_id: control.id(),
            action_id,
            expires_at_unix_ms: unix_ms_at(
                token.expires_at_monotonic_ms(),
                self.runtime_clock_sample()?,
            ),
            picture,
        };
        // The receipt ends with the input's own record, not with one of the command.
        Ok(OperationSuccess {
            terminal: sent.terminal,
            ..completed(answer)
        })
    }
}

/// Tests: what happens to a press on its way, once it was aimed and nothing of it is bound, written or
/// sent yet, or once its intent is written.
#[cfg(test)]
fn run_press_hook(hook: &Mutex<Option<Box<dyn FnOnce() + Send>>>) -> RuntimeHostResult<()> {
    // The lock is let go before it runs, for it may last.
    let hook = lock(hook, CONTROL)?.take();
    if let Some(hook) = hook {
        hook();
    }
    Ok(())
}

#[cfg(test)]
impl RuntimeHost {
    /// The next press on a window's video runs `hook`, once, when it was aimed.
    pub(crate) fn run_on_next_aimed_press_for_test(
        &self,
        hook: Box<dyn FnOnce() + Send>,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(CONTROL)?;
        *lock(&shared.aimed_press_hook_for_test, CONTROL)? = Some(hook);
        Ok(())
    }

    /// The next press on a window's video runs `hook`, once, when its intent is written and before
    /// the time it has left is looked at again.
    pub(crate) fn run_on_next_written_press_for_test(
        &self,
        hook: Box<dyn FnOnce() + Send>,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(CONTROL)?;
        *lock(&shared.written_press_hook_for_test, CONTROL)? = Some(hook);
        Ok(())
    }
}

/// An item of `press_points`.
pub(super) fn point_record((image, device): PressPoint) -> Record {
    Record::new()
        .image_x(image.0)
        .image_y(image.1)
        .device_x(device.0)
        .device_y(device.1)
}

/// A press without a picture of the frame it was made on, and why.
fn unpictured(
    why: LiveViewPressUnpictured,
) -> (
    Option<BoundPicture>,
    LiveViewPressPictureFate,
    LiveViewPressPicture,
) {
    let fate = match why {
        LiveViewPressUnpictured::NotKept => LiveViewPressPictureFate::NotKept,
        LiveViewPressUnpictured::Busy => LiveViewPressPictureFate::Busy,
        LiveViewPressUnpictured::Capacity => LiveViewPressPictureFate::Capacity,
    };
    (None, fate, LiveViewPressPicture::None { reason: why })
}
