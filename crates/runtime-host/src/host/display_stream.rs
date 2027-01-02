// SPDX-License-Identifier: AGPL-3.0-only

//! The console's live view, slice S6 (since 0.12.185; `actingd-config` 63; the coordinator's
//! rulings of 12-20 on S6 and of 12-25 on the S6 review; `contracts/live-view.md`, "The managed
//! stream"): when the Runtime opens a stream of a device for its live views alone, when it closes
//! it, and what happens when one does not open. The stream itself is the execution kernel's
//! (`ExecutionKernel::open_display_stream`); the hub (`live_view.rs`) reads it as it reads a
//! session's.
//!
//! - **One device, one stream** (item 1). Every view of a device whose configuration names an
//!   application of it (`live_view.display_stream.instances`) and each explicit device window
//!   shares one. A preview uses the first application the list names, a window its own fixed
//!   binding. A view wants it while no session of the device hands a stream and the level allows
//!   frames; it is opened only while no application of the device is fenced or lent, on a running
//!   emulator or, for a window alone, a bound Android handset. The emulator is on as the latest
//!   reading of any of the device's applications says (since 0.12.190). A bound iPhone's window
//!   (since 0.12.205) keeps its pin here and asks for no stream ([`ViewDisplay::has_no_video`]).
//!   An emulator whose endpoint the configuration gives has no state the Runtime reads: it
//!   counts as on, and an open that finds it off fails as any other does.
//! - **A list that names nothing** (since 0.12.190). An entry of the list no application has, or
//!   whose application is on no emulator, does nothing and refuses nothing: one warning says so, at
//!   the start and when an instruction sets the list ([`HostShared::warn_unusable_displays`]), as
//!   `check-config` notes it.
//! - **The keeper.** One thread for each open: it opens the stream, keeps it, and closes it once
//!   no view wants it and the last preview's `linger_ms` has passed, once it stopped by itself,
//!   once its application is no longer registered, before the Runtime stops its emulator, or at
//!   the shutdown; then it ends. So
//!   no request, no view's writer and no holder of a lock ever waits for an open or a close (item
//!   5), but the Runtime's own stop of the emulator (below). An open can take as long as the
//!   device's own capture does to open; the shutdown has it give up at once.
//! - **A failure** (item 5). A stream that did not open or stopped by itself is tried again
//!   `retry_ms` later and never before, whichever views come and go meanwhile; until then each
//!   view of the device that could have one shows `paused` `capture_failed` with that time. A
//!   preview goes on through the frame tap; a window waits for video. No view ends for it.
//!   The daemon's log says it once (since 0.12.190): the failures that follow for the same
//!   cause at the same step are not said again
//!   until a stream opened; one of another cause is.
//! - **The Runtime's own control of the emulator** (since 0.12.190). Before the Runtime stops a
//!   device's emulator it takes the device's stream down ([`HostShared::withhold_display`]): it
//!   closes as one no view wants, an open under way gives up, and neither is a failure, whatever
//!   the stop does to it meanwhile. The stop waits for the close, [`CLOSE_WAIT`] at most. No stream
//!   of the device is opened until the control, a start too, is over.
//! - **None for now.** For a preview a provider that opens none just then (the emulator stopped or the
//!   application was removed a moment before the registry says so) failed at nothing: no line, and
//!   the views show the words of an emulator that is off. It is asked again `retry_ms` later, or as
//!   soon as the device may have a stream again after it could not. A window requested video
//!   explicitly, so a refusal there is a stream failure.
//! - **A close that is not clean** (item 6) is a line in the daemon's log and nothing else: no
//!   application is fenced. The kernel tries what was left again before the next open. No open
//!   follows for an application that was removed, so what its last stream left is tried once more
//!   on its own then ([`HostShared::retire_display`]).
//! - **The shutdown.** The keepers close their streams, every device's at once, from the
//!   shutdown's beginning, beside the end of the host's other threads; once those ended the
//!   keepers are joined and what closes left is tried a last time, again every one at once.
//! - **The daemon's log** (item 7): a line when a stream opened, one when it was closed or failed,
//!   one when a close left something; codes, the application's alias and numbers. Nothing is
//!   recorded (item 2).
//!
//! **Locks.** A window's video check may take the registry and a device's state, in that order.
//! The device state takes only the stream's own lock, to ask whether it lives. The list of keepers
//! is taken alone. Nothing calls the kernel or waits for a Manager read under these locks.

use super::live_control::Control;
use super::*;
use crate::codes::LiveViewCode;
use actingcommand_contract::{
    DeviceSystem, EmulatorInstanceAction, EmulatorRunningState, LiveViewEnd,
};
use actingcommand_device::{DisplayStreamSettings, LiveStream, StreamCaptureCode};
use actingcommand_execution_kernel::{DisplayStreamFailure, HandsetEndpoint};
use actingcommand_runtime_config::LiveViewDisplayStream;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{PoisonError, Weak};
use std::time::Duration;

/// The longest a keeper sleeps before it looks at its stream, its views and the shutdown again. An
/// implementation detail, not a bound of the stream.
const WAKE_INTERVAL: Duration = Duration::from_millis(250);
/// The longest the Runtime's stop of an emulator waits for its device's stream to be closed. Past
/// it the stop goes on and the close, no failure either way, ends on its own: only an adb that
/// answers nothing takes longer. An implementation detail, not a bound of the stream.
const CLOSE_WAIT: Duration = Duration::from_secs(5);

/// The streams managed for the views (a part of the hub's memory): each device's, and the keepers
/// not joined yet.
#[derive(Default)]
pub(super) struct DisplayStreams {
    devices: Mutex<BTreeMap<InstanceId, Arc<DeviceStream>>>,
    keepers: Mutex<Vec<JoinHandle<()>>>,
    /// Set by the shutdown under the keepers' lock: no keeper starts any more.
    stopping: AtomicBool,
    /// Tests: the next thread does not start (taken once).
    #[cfg(test)]
    refuse_thread_once: AtomicBool,
}

/// What became of a thread of the managed streams.
enum ThreadStart {
    Running,
    /// The shutdown began: none starts any more.
    Stopping,
    /// The system did not start it.
    Refused,
}

/// One device's place.
#[derive(Default)]
struct DeviceStream {
    state: Mutex<DeviceState>,
    /// Signalled at each change of the state the keeper or a test waits for.
    changed: Condvar,
}

#[derive(Default)]
struct DeviceState {
    phase: StreamPhase,
    /// One entry per view, even when both its writer and a status request serve it.
    users: BTreeMap<u64, Demand>,
    /// Only the last preview to leave sets this deadline. A window neither shortens nor extends it.
    preview_until_ms: u64,
    /// Mark the old pin withdrawn before replacing it. A writer may be sampling outside its
    /// view lock and must not take this state lock to check its pin at publication.
    registration: Arc<AtomicBool>,
    /// Revocation only: the control owner and its lease live in the host's control path.
    window_control: Weak<Control>,
    /// A poll can see a new port while a pause prevents recognition. Block the whole device
    /// until each conflicting application has had its binding checked, even with no view open.
    awaiting_binding: BTreeSet<InstanceId>,
    /// Unlike a changed port, a stopped emulator needs no new binding. A new window can
    /// verify its return directly; a preview must not reopen on the old cached On reading.
    awaiting_restart: bool,
    /// One bounded Manager read per device at a time, even across a change of binding.
    checking: Weak<WindowRead>,
    /// A phone's video is for explicit windows only, even if a preview lists the alias.
    handset: bool,
    /// After a failure, or an open the provider gave none for, when the next one is tried; it
    /// stays until one succeeds.
    next_try: Option<NextTry>,
    /// How many controls of the device's emulator the Runtime drives now ([`DisplayHold`]): no
    /// stream is opened meanwhile.
    controls: u32,
    /// Cancellation of this open or stream (device control or the last window leaving). Stays
    /// set until the next open so a new arrival cannot revive a cancelled open.
    taken_down: bool,
    /// The failure the daemon's log was told last, until a stream opened.
    told: Option<DisplayStreamFailure>,
}

enum Demand {
    Preview { linger_ms: u64 },
    Window(Arc<VideoPhase>),
}

#[derive(Default)]
enum StreamPhase {
    #[default]
    Closed,
    /// A keeper opens it.
    Opening,
    Open(LiveStream),
    /// Its keeper closes it.
    Closing,
}

/// When a stream that is not open is tried again, on both of the Runtime's clocks.
#[derive(Debug, Clone, Copy)]
struct NextTry {
    monotonic_ms: u64,
    unix_ms: u64,
    /// Whether the stream failed, which the views are told; else the provider opened none just
    /// then, which is told nowhere.
    failed: bool,
}

impl NextTry {
    fn after(now: RuntimeClockSample, retry_ms: u64, failed: bool) -> Self {
        Self {
            monotonic_ms: now.monotonic_ms.saturating_add(retry_ms),
            unix_ms: now.unix_ms.saturating_add(retry_ms),
            failed,
        }
    }

    const fn due(self, now_ms: u64) -> bool {
        now_ms >= self.monotonic_ms
    }
}

/// What a view that may use its device's managed stream keeps: the device's place, the view's own
/// application, the application the stream is opened for and the settings the view opened with. A
/// keeper runs on a copy of the view's that started it.
#[derive(Clone)]
pub(super) struct ViewDisplay {
    device: Arc<DeviceStream>,
    instance_id: InstanceId,
    alias: String,
    settings: LiveViewDisplayStream,
    window: Option<WindowTarget>,
}

#[derive(Clone)]
struct WindowTarget {
    key: InstanceId,
    endpoint: ResolvedAdbEndpoint,
    instance: Arc<OnceLock<()>>,
    registration: Arc<AtomicBool>,
    /// The keeper and every outstanding serve retain the phase they started in.
    video: Arc<VideoPhase>,
}

#[derive(Default)]
struct VideoPhase {
    retired: AtomicBool,
    evidence: Mutex<WindowVideo>,
}

#[derive(Default)]
enum WindowVideo {
    #[default]
    Unchecked,
    /// After a grant, even an in-flight check of the same borrowed stream is too old.
    Resumed,
    Checking(Arc<WindowRead>),
    Confirmed(LiveStream),
    Refused,
    Closed,
}

/// A read may serve simultaneous first readers of the very same stream and registration.
/// A control or a new managed open must make its own read (`stream` absent).
struct WindowRead {
    registration: Arc<AtomicBool>,
    instance: Arc<OnceLock<()>>,
    endpoint: ResolvedAdbEndpoint,
    stream: Option<LiveStream>,
    result: OnceLock<TargetReading>,
}

/// What a check of the target of a window found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TargetCheck {
    /// The device the window was opened on, running.
    Same,
    /// Another one, or none that can be told to be the same.
    NotSame,
    /// Nothing was asked: another window's check of the same device is under way.
    UnderWay,
}

impl From<bool> for TargetCheck {
    fn from(same: bool) -> Self {
        if same { Self::Same } else { Self::NotSame }
    }
}

#[derive(Clone, Copy)]
enum TargetReading {
    Same,
    Stopped,
    Conflict,
    Unknown,
    Failed,
}

impl WindowTarget {
    fn video(&self) -> MutexGuard<'_, WindowVideo> {
        self.video
            .evidence
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn remember(&self, video: WindowVideo) {
        let mut current = self.video();
        if !self.video.retired.load(Ordering::Acquire) && !matches!(*current, WindowVideo::Closed) {
            *current = video;
        }
    }
}

impl ViewDisplay {
    fn demand(&self) -> Demand {
        if let Some(target) = &self.window {
            Demand::Window(Arc::clone(&target.video))
        } else {
            Demand::Preview {
                linger_ms: self.settings.linger_ms,
            }
        }
    }

    fn matches(&self, state: &DeviceState) -> bool {
        state.awaiting_binding.is_empty()
            && match &self.window {
                Some(target) => Arc::ptr_eq(&state.registration, &target.registration),
                None => !state.handset && !state.awaiting_restart,
            }
    }

    pub(super) fn window_revoked(&self) -> bool {
        self.window
            .as_ref()
            .is_some_and(|target| target.registration.load(Ordering::Acquire))
    }

    /// Register for synchronous revocation on a binding change. No view lock is held here.
    pub(super) fn watch_control(&self, control: &Arc<Control>) -> bool {
        let mut state = self.device.state();
        if self.window.is_none()
            || !self.matches(&state)
            || state.controls != 0
            || state
                .window_control
                .upgrade()
                .is_some_and(|previous| !previous.revoked())
        {
            return false;
        }
        state.window_control = Arc::downgrade(control);
        true
    }

    /// Retire under the view's state lock. No other window or device generation is changed.
    pub(super) fn retire_video(&self) {
        if let Some(target) = &self.window {
            target.video.retired.store(true, Ordering::Release);
        }
    }

    pub(super) fn video_retired(&self) -> bool {
        self.window
            .as_ref()
            .is_some_and(|target| target.video.retired.load(Ordering::Acquire))
    }

    /// Keep the binding pin but never reuse a previous viewer's check or an opener's reply.
    pub(super) fn resumed(&self) -> Self {
        let mut resumed = self.clone();
        if let Some(target) = &mut resumed.window {
            target.video = Arc::new(VideoPhase {
                retired: AtomicBool::new(false),
                evidence: Mutex::new(WindowVideo::Resumed),
            });
        }
        resumed
    }

    /// An iPhone's window (`runtime-client` 54): nothing of it is a stream, neither a session's nor
    /// a managed one, so it asks for none and waits until it is controlled.
    pub(super) fn has_no_video(&self) -> bool {
        self.window
            .as_ref()
            .and_then(|target| target.endpoint.handset())
            .is_some_and(|phone| phone.keyed_binding().is_some())
    }

    pub(super) fn checks_video(&self) -> bool {
        self.window
            .as_ref()
            .is_some_and(|target| target.endpoint.discovered_binding().is_some())
    }

    pub(super) fn video_refused(&self) -> bool {
        self.checks_video()
            && self
                .window
                .as_ref()
                .is_some_and(|target| matches!(*target.video(), WindowVideo::Refused))
    }

    pub(super) fn forget_video(&self) {
        if let Some(target) = &self.window {
            *target.video() = WindowVideo::Closed;
        }
    }
}

/// A control of a device's emulator the Runtime drives ([`HostShared::withhold_display`]): until
/// the last one of the device is dropped, no stream of it is opened for the views.
pub(super) struct DisplayHold {
    device: Arc<DeviceStream>,
}

impl DisplayHold {
    /// A stop may outlast the bounded wait. A swap cannot carry that stream to another device.
    pub(super) fn closed(&self) -> bool {
        matches!(self.device.state().phase, StreamPhase::Closed)
    }

    /// No window or retry delay transfers to the new registration.
    pub(super) fn registration_changed(&self) {
        self.device.invalidate_binding(BindingChange::Replaced);
    }
}

impl Drop for DisplayHold {
    fn drop(&mut self) {
        let mut state = self.device.state();
        state.controls = state.controls.saturating_sub(1);
    }
}

/// What a device's managed stream gives a view now.
#[derive(Default)]
pub(super) struct DisplayRead {
    /// The stream, while it is open and has not ended.
    pub(super) stream: Option<LiveStream>,
    /// With none, and a view that could have one: when the open that failed is tried again (or
    /// was, while it is being tried).
    pub(super) next_try_unix_ms: Option<u64>,
}

impl DisplayStreams {
    fn device(&self, key: InstanceId) -> Arc<DeviceStream> {
        let mut devices = self.devices.lock().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(devices.entry(key).or_default())
    }

    fn keepers(&self) -> MutexGuard<'_, Vec<JoinHandle<()>>> {
        self.keepers.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn stopping(&self) -> bool {
        self.stopping.load(Ordering::Acquire)
    }
}

enum BindingChange {
    /// The registration was replaced under a display hold.
    Replaced,
    /// The registered endpoint changed or was retired.
    Changed(InstanceId),
    /// A different endpoint was reported, but has not been bound.
    Conflict(InstanceId),
    /// The process ended; the next process needs a fresh identity check even at the same port.
    Stopped,
}

impl DeviceStream {
    fn state(&self) -> MutexGuard<'_, DeviceState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Fence the previous stream *before* the new endpoint becomes visible. The keeper, never
    /// the registry writer, finishes any close. A preview may ask again on the new device.
    fn invalidate_binding(&self, change: BindingChange) {
        let mut state = self.state();
        self.invalidate_held_binding(&mut state, change);
    }

    fn invalidate_held_binding(&self, state: &mut DeviceState, change: BindingChange) {
        // A confirmed stop or conflict can retire the pin under this same lock.
        // Revoke its control before a new registration can become visible.
        if let Some(control) = state.window_control.upgrade() {
            control.revoke();
        }
        state.awaiting_restart = matches!(change, BindingChange::Stopped);
        match change {
            BindingChange::Replaced => state.awaiting_binding.clear(),
            BindingChange::Stopped => {}
            BindingChange::Changed(id) => {
                state.awaiting_binding.remove(&id);
            }
            BindingChange::Conflict(id) => {
                if !state.awaiting_binding.insert(id) {
                    return;
                }
            }
        }
        state.taken_down = true;
        state.registration.store(true, Ordering::Release);
        state.registration = Arc::default();
        state.users.clear();
        state.preview_until_ms = 0;
        state.handset = false;
        state.next_try = None;
        state.told = None;
        self.changed.notify_all();
    }

    /// Puts the stream in `phase`, with `next_try`, and wakes whoever waits for it.
    fn settle(&self, phase: StreamPhase, next_try: Option<NextTry>) {
        {
            let mut state = self.state();
            state.phase = phase;
            state.next_try = next_try;
        }
        self.changed.notify_all();
    }

    /// Waits for a change, at most [`WAKE_INTERVAL`].
    fn wait(&self) {
        let state = self.state();
        if !state.taken_down {
            drop(self.changed.wait_timeout(state, WAKE_INTERVAL));
        }
    }
}

impl DeviceState {
    fn checking(&self) -> Option<Arc<WindowRead>> {
        self.checking
            .upgrade()
            .filter(|read| read.result.get().is_none())
    }

    fn begin_check(
        &mut self,
        instance: &Arc<OnceLock<()>>,
        endpoint: &ResolvedAdbEndpoint,
        stream: Option<LiveStream>,
    ) -> Arc<WindowRead> {
        let read = Arc::new(WindowRead {
            registration: Arc::clone(&self.registration),
            instance: Arc::clone(instance),
            endpoint: endpoint.clone(),
            stream,
            result: OnceLock::new(),
        });
        self.checking = Arc::downgrade(&read);
        read
    }

    /// The stream while it is open and has not ended.
    fn live(&self) -> Option<LiveStream> {
        match &self.phase {
            StreamPhase::Open(stream) if !self.taken_down && stream.video_size().is_ok() => {
                Some(stream.clone())
            }
            _ => None,
        }
    }

    /// What a view is told: `may_open`, whether the device may have a stream opened now. A failure
    /// whose next try is due and that no view waits for is no longer told.
    fn read(&self, may_open: bool, now_ms: u64) -> DisplayRead {
        let stream = self.live();
        let next_try = self.next_try.filter(|next| {
            next.failed
                && stream.is_none()
                && may_open
                && !(self.users.is_empty() && next.due(now_ms))
        });
        DisplayRead {
            stream,
            next_try_unix_ms: next_try.map(|next| next.unix_ms),
        }
    }

    /// The view `view_id` wants the stream no more; whether it was the last that did.
    fn leave(&mut self, view_id: u64, display: &ViewDisplay, now_ms: u64) -> bool {
        // A delayed serve of this view must not remove the next phase's demand.
        if let Some(Demand::Window(phase)) = self.users.get(&view_id)
            && !display
                .window
                .as_ref()
                .is_some_and(|target| Arc::ptr_eq(phase, &target.video))
        {
            return false;
        }
        let Some(demand) = self.users.remove(&view_id) else {
            return false;
        };
        if let Demand::Preview { linger_ms } = demand
            && !self
                .users
                .values()
                .any(|user| matches!(user, Demand::Preview { .. }))
        {
            self.preview_until_ms = now_ms.saturating_add(linger_ms);
        }
        let last = self.users.is_empty();
        if last && matches!(demand, Demand::Window(_)) && now_ms >= self.preview_until_ms {
            self.taken_down = true;
        }
        last
    }
}

/// Whether `named` is on an emulator the Runtime takes as running (the module's description), as
/// the latest reading of any of the device's `applications` says: the Runtime reads their one
/// emulator for each of them on its own, and a stop through one of them is read there first.
fn on_running_emulator<'a>(
    named: &RegisteredInstance,
    applications: impl Iterator<Item = &'a RegisteredInstance>,
) -> bool {
    if named.unresolved_emulator().is_some() {
        return false;
    }
    let Some(endpoint) = named
        .bound_adb_endpoint()
        .filter(|endpoint| endpoint.handset().is_none())
    else {
        return false;
    };
    if matches!(named.emulator_state, EmulatorRunningState::Unknown)
        && endpoint.discovered_binding().is_some()
    {
        return false;
    }
    applications
        .filter_map(|application| match application.emulator_state {
            EmulatorRunningState::On {
                observed_at_unix_ms,
            } => Some((observed_at_unix_ms, true)),
            EmulatorRunningState::Off {
                observed_at_unix_ms,
            } => Some((observed_at_unix_ms, false)),
            EmulatorRunningState::Unknown => None,
        })
        .max()
        .is_none_or(|(_, on)| on)
}

/// The keeper of the stream `display` names: it opens it, looks after it at each wake and ends once
/// it is closed. A panic closes the stream as a failure and ends nothing else.
fn keep_stream(host: &Weak<HostShared>, display: &ViewDisplay) {
    let mut opened_at_ms = None;
    loop {
        // Without a host the kernel is gone too, and closed the stream.
        let Some(shared) = host.upgrade() else {
            return;
        };
        let served = catch_unwind(AssertUnwindSafe(|| match opened_at_ms {
            None => shared.open_display(display),
            Some(opened_at_ms) => shared.serve_display(display, opened_at_ms),
        }));
        match served {
            Ok(Some(at_ms)) => opened_at_ms = Some(at_ms),
            Ok(None) => return,
            Err(_) => {
                shared.abandon_display(display);
                return;
            }
        }
        drop(shared);
        display.device.wait();
    }
}

impl HostShared {
    fn known_display(&self, instance_id: InstanceId) -> Option<Arc<DeviceStream>> {
        let key = self.device_key(instance_id);
        self.live_views
            .streams
            .devices
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&key)
            .cloned()
    }

    /// A discovery or a removal can change a binding without a display hold.
    pub(super) fn invalidate_display_binding(&self, instance_id: InstanceId) {
        if let Some(device) = self.known_display(instance_id) {
            device.invalidate_binding(BindingChange::Changed(instance_id));
        }
    }

    /// Called under the registry lock. An observation can withdraw a target, not bind the new
    /// one or undo an earlier withdrawal. In particular this takes no admission guard and makes
    /// no change to the scheduling pause that may be holding recognition back.
    pub(super) fn observe_display_binding(
        &self,
        instance: &RegisteredInstance,
        port: Option<u16>,
        name: Option<&str>,
    ) {
        let Some(endpoint) = instance.bound_adb_endpoint() else {
            return;
        };
        let Some(binding) = endpoint.discovered_binding() else {
            return;
        };
        if port.is_some_and(|port| port != endpoint.port())
            || name.is_some_and(|name| name != binding.instance_name())
        {
            let id = instance.instance_id();
            self.live_views
                .streams
                .device(self.device_key(id))
                .invalidate_binding(BindingChange::Conflict(id));
        } else if port == Some(endpoint.port())
            && name == Some(binding.instance_name())
            && let Some(device) = self.known_display(instance.instance_id())
        {
            device.state().awaiting_restart = false;
        }
    }

    /// A formal bind or a self-check confirmed the already registered endpoint. Old windows
    /// keep their withdrawn pins; only a new one can use this confirmation.
    pub(super) fn confirm_display_binding(&self, instance_id: InstanceId) {
        if let Some(device) = self.known_display(instance_id) {
            let mut state = device.state();
            state.awaiting_binding.remove(&instance_id);
            state.awaiting_restart = false;
        }
    }

    /// Recheck immediately before an actual open or first access on a control grant. Never
    /// borrow a check that was started before the grant. No lock crosses a provider call.
    pub(super) fn confirm_window_target(
        &self,
        instance_id: InstanceId,
        alias: &str,
    ) -> RuntimeHostResult<bool> {
        Ok(self.check_control_target(instance_id, alias)? == TargetCheck::Same)
    }

    /// [`Self::confirm_window_target`] for a control that can come back to it: it tells a check it
    /// could not begin from a device that is another one.
    pub(super) fn check_control_target(
        &self,
        instance_id: InstanceId,
        alias: &str,
    ) -> RuntimeHostResult<TargetCheck> {
        self.check_window_target(instance_id, alias, None)
    }

    fn check_window_target(
        &self,
        instance_id: InstanceId,
        alias: &str,
        viewing: Option<&ViewDisplay>,
    ) -> RuntimeHostResult<TargetCheck> {
        let Some(device) = self.known_display(instance_id) else {
            return Ok(TargetCheck::NotSame);
        };
        let read = {
            let registry = lock(&self.registered_instances, ContractLocation::LiveViewStatus)?;
            let Some(current) = registry.get(&instance_id) else {
                return Ok(TargetCheck::NotSame);
            };
            let Some(endpoint) = current.bound_adb_endpoint() else {
                return Ok(TargetCheck::NotSame);
            };
            if current.instance_alias != alias || current.unresolved_emulator().is_some() {
                return Ok(TargetCheck::NotSame);
            }
            if endpoint.discovered_binding().is_none() {
                return Ok(endpoint
                    .handset()
                    .is_none_or(HandsetEndpoint::is_bound)
                    .into());
            }
            let mut state = device.state();
            if state.controls != 0 || !state.awaiting_binding.is_empty() {
                return Ok(TargetCheck::NotSame);
            }
            if state.checking().is_some() {
                return Ok(TargetCheck::UnderWay);
            }
            state.begin_check(&current.window_registration, endpoint, None)
        };
        let result = self.read_window_emulator(alias, &read)?;
        self.accept_window_read(instance_id, alias, &device, &read, result, viewing)
            .map(TargetCheck::from)
    }

    /// The status and name rule of `emulator_name.rs`, read-only: confirm a different name
    /// once, taking the second answer *whole*. An uncertain answer cannot authorize a window.
    /// The window holds no admission or lease and never places or lifts a scheduling hold.
    fn read_window_emulator(
        &self,
        alias: &str,
        read: &WindowRead,
    ) -> RuntimeHostResult<TargetReading> {
        let Some(binding) = read.endpoint.discovered_binding() else {
            return Ok(TargetReading::Unknown);
        };
        let kernel = self.execution()?;
        let sample = || {
            if self.live_views.streams.stopping() || read.registration.load(Ordering::Acquire) {
                return None;
            }
            match kernel.read_emulator_instance_state(alias) {
                Ok(status) => Some(status),
                Err(error) => {
                    self.fatal.report_warning(&self.emulator_watch_read_failure(
                        alias,
                        ContractLocation::LiveViewOpen,
                        error.to_string(),
                    ));
                    None
                }
            }
        };
        let Some(first) = sample() else {
            return Ok(TargetReading::Unknown);
        };
        let state = if let Some(name) = first.instance_name.as_deref()
            && name != binding.instance_name()
        {
            let Some(second) = sample() else {
                return Ok(TargetReading::Unknown);
            };
            if second.instance_name.as_deref() == Some(name) {
                return Ok(TargetReading::Conflict);
            }
            second
        } else {
            first
        };
        // Since 0.12.205 (`emulator_status.rs`): a status that denies Android for an old launch error is
        // as ADB last answered for it.
        let running = state.running()
            || (state.started_despite_launch_error() && self.contradicted_status_runs(alias)?);
        // An absent or unsettled name cannot prove identity. It does not erase a definite
        // stop or a conflicting port in the effective (possibly second) status.
        Ok(match state.adb_port {
            Some(port) if port != 0 && port != read.endpoint.port() => TargetReading::Conflict,
            _ if !state.process_started => TargetReading::Stopped,
            Some(port)
                if port != 0
                    && running
                    && state.instance_name.as_deref() == Some(binding.instance_name()) =>
            {
                TargetReading::Same
            }
            _ => TargetReading::Unknown,
        })
    }

    /// A late answer never authorizes or withdraws a replacement. A confirmed conflict goes
    /// through the same revocation as a poll, without changing a session or the scheduler.
    fn accept_window_read(
        &self,
        instance_id: InstanceId,
        alias: &str,
        device: &DeviceStream,
        read: &WindowRead,
        result: TargetReading,
        viewing: Option<&ViewDisplay>,
    ) -> RuntimeHostResult<bool> {
        let registry = lock(&self.registered_instances, ContractLocation::LiveViewStatus)?;
        let Some(current) = registry.get(&instance_id) else {
            return Ok(false);
        };
        if current.instance_alias != alias
            || !Arc::ptr_eq(&current.window_registration, &read.instance)
            || current.bound_adb_endpoint() != Some(&read.endpoint)
            || current.unresolved_emulator().is_some()
            || read.registration.load(Ordering::Acquire)
            || self.live_views.streams.stopping()
        {
            return Ok(false);
        }
        // Check and retire the very same generation under one lock, never a successor
        // opened between testing the pin and applying a late result.
        let mut state = device.state();
        if viewing.is_some_and(ViewDisplay::video_retired)
            || !Arc::ptr_eq(&state.registration, &read.registration)
            || state.controls != 0
            || (read.stream.is_none()
                && matches!(state.phase, StreamPhase::Opening)
                && state.taken_down)
        {
            return Ok(false);
        }
        match result {
            TargetReading::Same => state.awaiting_restart = false,
            TargetReading::Stopped => {
                device.invalidate_held_binding(&mut state, BindingChange::Stopped);
            }
            TargetReading::Conflict => {
                device.invalidate_held_binding(&mut state, BindingChange::Conflict(instance_id));
            }
            TargetReading::Unknown | TargetReading::Failed => {}
        }
        Ok(matches!(result, TargetReading::Same))
    }

    /// Authorize one borrowed source, not a frame at a time. The same device has at most one
    /// check under way. Another window can join a check only for the exact same registration
    /// and stream. The keeper list owns and joins the short reader even if all views leave.
    pub(super) fn window_video_ready(
        &self,
        display: &ViewDisplay,
        stream: &LiveStream,
    ) -> Result<bool, LiveViewEnd> {
        let Some(target) = display.window.as_ref().filter(|_| display.checks_video()) else {
            return Ok(true);
        };
        let same = |read: &WindowRead| {
            Arc::ptr_eq(&target.registration, &read.registration)
                && Arc::ptr_eq(&target.instance, &read.instance)
                && read
                    .stream
                    .as_ref()
                    .is_some_and(|other| other.same_stream(stream))
        };
        let (read, start) = {
            let mut video = target.video();
            if display.video_retired() {
                return Ok(false);
            }
            match &*video {
                WindowVideo::Confirmed(previous) if previous.same_stream(stream) => {
                    return Ok(true);
                }
                WindowVideo::Refused => return Err(LiveViewEnd::StreamFailed),
                WindowVideo::Closed => return Ok(false),
                WindowVideo::Checking(read) if same(read) => (Arc::clone(read), false),
                _ => {
                    let mut state = display.device.state();
                    if !display.matches(&state) || state.controls != 0 {
                        return Ok(false);
                    }
                    let (read, start) = match state.checking() {
                        Some(read) if !matches!(*video, WindowVideo::Resumed) && same(&read) => {
                            (read, false)
                        }
                        Some(_) => return Ok(false),
                        None => (
                            state.begin_check(
                                &target.instance,
                                &target.endpoint,
                                Some(stream.clone()),
                            ),
                            true,
                        ),
                    };
                    *video = WindowVideo::Checking(Arc::clone(&read));
                    (read, start)
                }
            }
        };
        if start {
            let alias = display.alias.clone();
            let pending = Arc::clone(&read);
            let started = self.start_display_thread(move |host| {
                let Some(shared) = host.upgrade() else {
                    return;
                };
                let result = catch_unwind(AssertUnwindSafe(|| {
                    shared.read_window_emulator(&alias, &pending)
                }));
                let answer = match result {
                    Ok(Ok(answer)) => answer,
                    Ok(Err(error)) => {
                        shared.fatal.report_warning(&error.outcome());
                        TargetReading::Failed
                    }
                    Err(_) => TargetReading::Failed,
                };
                let _ = pending.result.set(answer);
            });
            if !matches!(started, ThreadStart::Running) {
                let _ = read.result.set(TargetReading::Failed);
            }
        }
        let Some(result) = read.result.get().copied() else {
            return Ok(false);
        };
        // The window may have closed or switched sources during the read. Do not apply an
        // old verdict to either the new source or a new registration with the same alias.
        let mut video = target.video();
        if display.video_retired() {
            return Ok(false);
        }
        match &*video {
            WindowVideo::Checking(current) if Arc::ptr_eq(current, &read) => {}
            WindowVideo::Confirmed(current) => return Ok(current.same_stream(stream)),
            _ => return Ok(false),
        }
        if matches!(result, TargetReading::Failed) {
            return Err(LiveViewEnd::InternalFailure);
        }
        if self
            .accept_window_read(
                display.instance_id,
                &display.alias,
                &display.device,
                &read,
                result,
                Some(display),
            )
            .map_err(|_| LiveViewEnd::InternalFailure)?
        {
            *video = WindowVideo::Confirmed(stream.clone());
            Ok(true)
        } else if display.window_revoked() {
            Err(LiveViewEnd::InstanceRemoved)
        } else {
            Err(LiveViewEnd::StreamFailed)
        }
    }

    /// What a view of the device of `instance_id` that opens with `settings` keeps of the device's
    /// managed stream; `None` when they name no application of the device.
    pub(super) fn view_display(
        &self,
        instance_id: InstanceId,
        settings: &LiveViewDisplayStream,
    ) -> RuntimeHostResult<Option<ViewDisplay>> {
        if settings.instances.is_empty() {
            return Ok(None);
        }
        let named = self
            .device_aliases(instance_id)?
            .into_iter()
            .find(|alias| settings.instances.contains(alias));
        Ok(named.map(|alias| ViewDisplay {
            device: self.live_views.streams.device(self.device_key(instance_id)),
            instance_id,
            alias,
            settings: settings.clone(),
            window: None,
        }))
    }

    /// An explicit window does not need a configured preview. Pin the device and the actual
    /// binding, not just the alias (a handset's public endpoint label survives a rebind).
    /// `takes_ios`: the request says it can show an iPhone's window, which has no video; without it
    /// an iPhone has none, as before `runtime-client` 54.
    pub(super) fn window_display(
        &self,
        registered: &RegisteredInstance,
        settings: &LiveViewDisplayStream,
        takes_ios: bool,
    ) -> RuntimeHostResult<Option<ViewDisplay>> {
        let Some(endpoint) = registered.bound_adb_endpoint().filter(|endpoint| {
            takes_ios
                || endpoint
                    .handset()
                    .is_none_or(|phone| phone.system() != DeviceSystem::Ios)
        }) else {
            return Ok(None);
        };
        let instance_id = registered.instance_id();
        let key = self.device_key(instance_id);
        let device = self.live_views.streams.device(key);
        let registration = {
            let state = device.state();
            if state.controls != 0 || !state.awaiting_binding.is_empty() {
                return Ok(None);
            }
            Arc::clone(&state.registration)
        };
        let display = ViewDisplay {
            device,
            instance_id,
            alias: registered.instance_alias.clone(),
            settings: settings.clone(),
            window: Some(WindowTarget {
                key,
                endpoint: endpoint.clone(),
                instance: Arc::clone(&registered.window_registration),
                registration,
                video: Arc::default(),
            }),
        };
        Ok(self.window_current(&display, None)?.then_some(display))
    }

    /// Check after taking a session's stream handle, before reading it: a tap of an application
    /// removed from this device must not follow its alias onto another one. A preview has no pin.
    pub(super) fn window_current(
        &self,
        display: &ViewDisplay,
        session: Option<(InstanceId, &str)>,
    ) -> RuntimeHostResult<bool> {
        let Some(target) = &display.window else {
            return Ok(true);
        };
        let current = {
            // Admission and removal update the instance table under the registry lock. Look
            // up the group in that same order so a reused alias cannot pass an old member list.
            let registry = lock(&self.registered_instances, ContractLocation::LiveViewStatus)?;
            if self.device_key(display.instance_id) != target.key {
                return Ok(false);
            }
            let members = self.device_members(display.instance_id);
            let Some(named) = registry.get(&display.instance_id) else {
                return Ok(false);
            };
            let applications = || members.iter().filter_map(|member| registry.get(member));
            named.instance_alias == display.alias
                && target.instance.get().is_none()
                && Arc::ptr_eq(&named.window_registration, &target.instance)
                && named.provenance() == ExecutionBackendProvenance::PhysicalDevice
                && named.unresolved_emulator().is_none()
                && named.bound_adb_endpoint() == Some(&target.endpoint)
                && session.is_none_or(|(id, alias)| {
                    applications().any(|application| {
                        application.instance_id() == id
                            && application.instance_alias == alias
                            && application.provenance()
                                == ExecutionBackendProvenance::PhysicalDevice
                            && application.unresolved_emulator().is_none()
                            && application.bound_adb_endpoint().is_some_and(|endpoint| {
                                match (target.endpoint.handset(), endpoint.handset()) {
                                    (Some(_), Some(phone)) => phone.is_bound(),
                                    (None, None) => endpoint == &target.endpoint,
                                    _ => false,
                                }
                            })
                    })
                })
                && match target.endpoint.handset() {
                    Some(handset) => handset.is_bound(),
                    None => on_running_emulator(named, applications()),
                }
        };
        Ok(current && display.matches(&display.device.state()))
    }

    /// Says in the daemon's log which entries of `live_view.display_stream.instances` in effect do
    /// nothing, and why (the module's description): one line each, nothing for a list whose every
    /// entry is an application on an emulator, running or not.
    pub(super) fn warn_unusable_displays(&self) -> RuntimeHostResult<()> {
        let settings = self.live_view_settings()?.display_stream;
        if settings.instances.is_empty() {
            return Ok(());
        }
        let on_emulator = lock(&self.registered_instances, ContractLocation::LiveViewStatus)?
            .values()
            .map(|instance| {
                let emulator = instance.provenance() == ExecutionBackendProvenance::PhysicalDevice
                    && instance.handset_system().is_none();
                (instance.instance_alias.clone(), emulator)
            })
            .collect::<BTreeMap<_, _>>();
        for warning in settings.unusable_instances(&|alias| on_emulator.get(alias).copied()) {
            self.fatal.report_live_view_stream(&warning);
        }
        Ok(())
    }

    /// The Runtime drives `action` on the emulator of `instance_id`'s device: no stream of the
    /// device is opened until the answer is dropped. A stop first takes the device's stream down,
    /// whichever application of the device asked for it, and waits until it is closed,
    /// [`CLOSE_WAIT`] at most; with no stream there is nothing to wait for. Since 0.12.200 a change that
    /// gives the instance another emulator withholds it as a stop does (`instance_edit.rs`).
    pub(super) fn withhold_display(
        &self,
        instance_id: InstanceId,
        action: EmulatorInstanceAction,
    ) -> DisplayHold {
        let device = self.live_views.streams.device(self.device_key(instance_id));
        let stops = action != EmulatorInstanceAction::Start;
        {
            let mut state = device.state();
            state.controls = state.controls.saturating_add(1);
            state.taken_down |= stops;
        }
        if stops {
            device.changed.notify_all();
            drop(
                device
                    .changed
                    .wait_timeout_while(device.state(), CLOSE_WAIT, |state| {
                        !matches!(state.phase, StreamPhase::Closed)
                    }),
            );
        }
        DisplayHold { device }
    }

    /// What `display`'s stream gives a view now, changing nothing. `free`: no application of the
    /// device is fenced or lent and its level allows frames.
    pub(super) fn peek_display(
        &self,
        display: &ViewDisplay,
        free: bool,
        now: RuntimeClockSample,
    ) -> DisplayRead {
        let may_open = free && (display.window.is_some() || self.display_emulator_on(display));
        let state = display.device.state();
        if !display.matches(&state) {
            return DisplayRead::default();
        }
        state.read(may_open && state.controls == 0, now.monotonic_ms)
    }

    /// The view `view_id` wants `display`'s stream: it uses the open one, or has one opened when it
    /// may be (`free`, as [`Self::peek_display`]) and no failure holds it back, on a thread of its
    /// own. `gone` answers whether the view ended meanwhile, whose end let the stream go already.
    pub(super) fn use_display(
        &self,
        view_id: u64,
        display: &ViewDisplay,
        free: bool,
        now: RuntimeClockSample,
        gone: &dyn Fn() -> bool,
    ) -> DisplayRead {
        if display.video_refused() {
            return DisplayRead::default();
        }
        let available = free && (display.window.is_some() || self.display_emulator_on(display));
        let now_ms = now.monotonic_ms;
        let settings = &display.settings;
        let (read, start, stopped_itself) = {
            let mut state = display.device.state();
            if display.video_retired() || !display.matches(&state) {
                return DisplayRead::default();
            }
            // While the Runtime drives a control of the emulator, it is as one that is off.
            let may_open = available && state.controls == 0;
            let live = state.live().is_some();
            // Its keeper closes it and says so; the next try counts from here.
            let stopped_itself =
                !live && !state.taken_down && matches!(state.phase, StreamPhase::Open(_));
            if stopped_itself {
                state
                    .next_try
                    .get_or_insert(NextTry::after(now, settings.retry_ms, true));
            }
            if !may_open {
                // An emulator that went off is looked at afresh once it is on again.
                state.next_try = state.next_try.filter(|next| next.failed);
            }
            let closed = matches!(state.phase, StreamPhase::Closed);
            if live || may_open {
                if closed
                    && state.users.is_empty()
                    && state.next_try.is_some_and(|next| next.due(now_ms))
                {
                    // No view waited for that failure's next try: this one starts afresh.
                    state.next_try = None;
                }
                state.users.insert(view_id, display.demand());
            } else if state.leave(view_id, display, now_ms) {
                display.device.changed.notify_all();
            }
            let start = may_open
                && closed
                && state.next_try.is_none_or(|next| next.due(now_ms))
                && (!display.checks_video() || state.checking().is_none());
            if start {
                state.phase = StreamPhase::Opening;
                state.taken_down = false;
                // A preview's grace period only keeps *that* stream open. A failure followed
                // by a new window's retry must not give the new stream any extra lifetime.
                state.preview_until_ms = 0;
                state.handset = display
                    .window
                    .as_ref()
                    .is_some_and(|target| target.endpoint.handset().is_some());
                if state.handset {
                    // A preview may have checked its former emulator just before a swap.
                    state
                        .users
                        .retain(|_, user| matches!(user, Demand::Window(_)));
                }
            }
            (state.read(may_open, now_ms), start, stopped_itself)
        };
        if stopped_itself {
            display.device.changed.notify_all();
        }
        if gone() || display.video_retired() || display.video_refused() {
            let mut state = display.device.state();
            let last = state.leave(view_id, display, now_ms);
            if start {
                state.phase = StreamPhase::Closed;
            }
            if last || start {
                display.device.changed.notify_all();
            }
            return DisplayRead::default();
        }
        if start {
            self.start_keeper(display, now);
        }
        read
    }

    /// The view `view_id` wants `display`'s stream no more: it ended, a session's stream is there
    /// or the level allows no frame.
    pub(super) fn leave_display(&self, view_id: u64, display: &ViewDisplay, now_ms: u64) {
        let last = display.device.state().leave(view_id, display, now_ms);
        if last {
            display.device.changed.notify_all();
        }
    }

    /// The shutdown began: no stream is opened any more, an open under way gives up and every
    /// keeper closes its stream, beside whatever the shutdown does next.
    pub(super) fn begin_display_stop(&self) {
        let streams = &self.live_views.streams;
        {
            let _keepers = streams.keepers();
            streams.stopping.store(true, Ordering::Release);
        }
        let devices = streams
            .devices
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .cloned()
            .collect::<Vec<_>>();
        for device in devices {
            device.changed.notify_all();
        }
    }

    /// The end of the shutdown's part here, once the host's other threads are joined: the keepers
    /// are joined, and what closes left is tried a last time, every application's at once.
    pub(super) fn finish_display_stop(&self) {
        let keepers = std::mem::take(&mut *self.live_views.streams.keepers());
        for keeper in keepers {
            let _ = keeper.join();
        }
        if let Ok(kernel) = self.execution() {
            for (alias, unconfirmed) in kernel.close_display_streams() {
                self.report_unconfirmed_display(&alias, unconfirmed);
            }
        }
    }

    /// Whether the application `display`'s stream is opened for is on an emulator the Runtime takes
    /// as running; `false` when the registry cannot be read.
    fn display_emulator_on(&self, display: &ViewDisplay) -> bool {
        let members = self.device_members(display.instance_id);
        lock(&self.registered_instances, ContractLocation::LiveViewStatus).is_ok_and(|registry| {
            registry
                .values()
                .find(|instance| instance.instance_alias == display.alias)
                .is_some_and(|named| {
                    let applications = members.iter().filter_map(|member| registry.get(member));
                    on_running_emulator(named, applications)
                })
        })
    }

    /// Whether the application `alias` is still registered; `true` when the registry cannot be
    /// read.
    fn display_registered(&self, alias: &str) -> bool {
        lock(&self.registered_instances, ContractLocation::LiveViewStatus).map_or(
            true,
            |registry| {
                registry
                    .values()
                    .any(|instance| instance.instance_alias == alias)
            },
        )
    }

    /// The Runtime clock, its zero when it cannot be read: the views, which end then, let the
    /// stream go by themselves.
    fn display_now(&self) -> RuntimeClockSample {
        self.clock.sample().unwrap_or(RuntimeClockSample {
            unix_ms: 0,
            monotonic_ms: 0,
        })
    }

    /// Starts the keeper of `display`'s stream, which is `Opening`; the shutdown and a thread that
    /// does not start close it again, the latter as a failure.
    fn start_keeper(&self, display: &ViewDisplay, now: RuntimeClockSample) {
        let kept = display.clone();
        match self.start_display_thread(move |host| keep_stream(host, &kept)) {
            ThreadStart::Running => {}
            ThreadStart::Stopping => display.device.settle(StreamPhase::Closed, None),
            ThreadStart::Refused => {
                let failure = DisplayStreamFailure {
                    cause: LiveViewCode::StreamKeeperSpawnFailed.code(),
                    step: None,
                    unconfirmed: 0,
                };
                self.display_failed(display, failure, now);
            }
        }
    }

    /// Runs `work` on a thread of its own, given the host, and keeps the thread for the shutdown to
    /// join; the ones that ended already are joined here.
    fn start_display_thread(
        &self,
        work: impl FnOnce(&Weak<HostShared>) + Send + 'static,
    ) -> ThreadStart {
        let streams = &self.live_views.streams;
        let mut keepers = streams.keepers();
        let host = match self.own_handle.get() {
            Some(host) if !streams.stopping() => host.clone(),
            _ => return ThreadStart::Stopping,
        };
        #[cfg(test)]
        if streams.refuse_thread_once.swap(false, Ordering::AcqRel) {
            return ThreadStart::Refused;
        }
        let spawned = thread::Builder::new()
            .name("actingd-display-stream".to_owned())
            .spawn(move || work(&host));
        let Ok(keeper) = spawned else {
            return ThreadStart::Refused;
        };
        let (ended, mut running): (Vec<_>, Vec<_>) = std::mem::take(&mut *keepers)
            .into_iter()
            .partition(JoinHandle::is_finished);
        running.push(keeper);
        *keepers = running;
        drop(keepers);
        for keeper in ended {
            let _ = keeper.join();
        }
        ThreadStart::Running
    }

    /// The application `alias` was removed (`instance_remove.rs`): no open of it will try again
    /// what the close of its last stream left, so that is tried once more now, on a thread of its
    /// own. A stream open, or being opened or closed, is its keeper's, which sees the removal
    /// itself ([`Self::retry_if_removed`]).
    pub(super) fn retire_display(&self, alias: &str) {
        let left = self
            .execution()
            .map_or(0, |kernel| kernel.display_stream_left(alias));
        if left == 0 {
            return;
        }
        let removed = alias.to_owned();
        let started = self.start_display_thread(move |host| {
            let Some(shared) = host.upgrade() else {
                return;
            };
            if let Ok(kernel) = shared.execution() {
                let unconfirmed = kernel.retry_display_stream(&removed);
                shared.report_unconfirmed_display(&removed, unconfirmed);
            }
        });
        if matches!(started, ThreadStart::Refused) {
            // Said here as still left; the shutdown tries it a last time.
            self.report_unconfirmed_display(alias, left);
        }
    }

    /// A close of `alias`'s stream left `unconfirmed` resources: when the application is no longer
    /// registered they are tried once more at once, since no open of it will. How many are left.
    fn retry_if_removed(&self, alias: &str, unconfirmed: u16) -> u16 {
        if unconfirmed == 0 || self.display_registered(alias) {
            return unconfirmed;
        }
        self.retry_now(alias, unconfirmed)
    }

    /// Tries once more at once what a close of `alias`'s stream left, `unconfirmed` resources; the
    /// shutdown tries it itself. How many are left.
    fn retry_now(&self, alias: &str, unconfirmed: u16) -> u16 {
        if unconfirmed == 0 || self.live_views.streams.stopping() {
            return unconfirmed;
        }
        match self.execution() {
            // An open's command that did not end is counted, but no owner can try it again.
            Ok(kernel) if kernel.display_stream_left(alias) > 0 => {
                kernel.retry_display_stream(alias)
            }
            _ => unconfirmed,
        }
    }

    /// The keeper's first step: opens the stream. When it did, on the monotonic clock; `None` once
    /// the keeper is done, the open having failed or been given up.
    fn open_display(&self, display: &ViewDisplay) -> Option<u64> {
        // No view opens before the kernel is prepared, so a keeper finds it.
        let Ok(kernel) = self.execution() else {
            display.device.settle(StreamPhase::Closed, None);
            return None;
        };
        let began = self.display_now();
        if let Some(target) = display.window.as_ref().filter(|_| display.checks_video()) {
            let confirmed = self.window_current(display, None).and_then(|current| {
                if !current || display.video_retired() || display.device.state().taken_down {
                    return Ok(false);
                }
                self.check_window_target(display.instance_id, &display.alias, Some(display))
                    .map(|check| check == TargetCheck::Same)
            });
            if !matches!(confirmed, Ok(true))
                || display.window_revoked()
                || matches!(*target.video(), WindowVideo::Closed)
            {
                if let Err(error) = confirmed {
                    self.fatal.report_warning(&error.outcome());
                }
                if !display.device.state().taken_down {
                    target.remember(WindowVideo::Refused);
                }
                display.device.settle(StreamPhase::Closed, None);
                return None;
            }
        }
        let settings = DisplayStreamSettings {
            video_bit_rate: display.settings.video_bit_rate,
            max_fps: display.settings.max_fps,
        };
        let expected = display.window.as_ref().map(|target| &target.endpoint);
        let opened = kernel.open_display_stream(&display.alias, expected, &settings, &|| {
            self.live_views.streams.stopping() || display.device.state().taken_down
        });
        let now = self.display_now();
        let failure = match opened {
            Ok(Some(stream)) => {
                let line = Outcome::new(LiveViewCode::StreamOpened)
                    .alias(&display.alias)
                    .elapsed_ms(now.monotonic_ms.saturating_sub(began.monotonic_ms));
                let line = match stream.video_size() {
                    Ok(Some(video)) => line.frame_width(video.width()).frame_height(video.height()),
                    _ => line,
                };
                // A cancellation may race the provider's last check. Do not publish a late
                // success, even if another window has arrived in the meantime.
                if display.device.state().taken_down || self.live_views.streams.stopping() {
                    let left = kernel.close_display_stream(&display.alias);
                    let left = self.retry_now(&display.alias, left);
                    self.report_unconfirmed_display(&display.alias, left);
                    display.device.settle(StreamPhase::Closed, None);
                    return None;
                }
                self.fatal.report_live_view_stream(&line);
                if let Some(target) = display.window.as_ref().filter(|_| display.checks_video()) {
                    target.remember(WindowVideo::Confirmed(stream.clone()));
                }
                // A concurrent cancellation also masks the handle in DeviceState::live and
                // bypasses the keeper's wait, including during this notification.
                display.device.state().told = None;
                display.device.settle(StreamPhase::Open(stream), None);
                return Some(now.monotonic_ms);
            }
            Ok(None) if display.device.state().taken_down => {
                display.device.settle(StreamPhase::Closed, None);
                return None;
            }
            Ok(None) if expected.is_some() => DisplayStreamFailure {
                cause: LiveViewCode::Unsupported.code(),
                step: None,
                unconfirmed: 0,
            },
            Ok(None) => {
                // None for now, and no failure (the module's description).
                let next_look = NextTry::after(now, display.settings.retry_ms, false);
                display.device.settle(StreamPhase::Closed, Some(next_look));
                return None;
            }
            Err(failure) => failure,
        };
        if display.device.state().taken_down {
            // Given up for a device control or the last window closing, and no failure. Try
            // what it left again now, while the target still answers.
            let unconfirmed = self.retry_now(&display.alias, failure.unconfirmed);
            self.report_unconfirmed_display(&display.alias, unconfirmed);
            display.device.settle(StreamPhase::Closed, None);
            return None;
        }
        self.display_failed(display, failure, now);
        None
    }

    /// The keeper's look at the stream it opened at `opened_at_ms`: that time while it stays open;
    /// `None` once it is closed (the module's description says when).
    fn serve_display(&self, display: &ViewDisplay, opened_at_ms: u64) -> Option<u64> {
        let Ok(kernel) = self.execution() else {
            display.device.settle(StreamPhase::Closed, None);
            return None;
        };
        let now = self.display_now();
        let wanted = !self.live_views.streams.stopping() && self.display_registered(&display.alias);
        let fault = kernel.display_stream_fault(&display.alias);
        let fault = {
            let mut state = display.device.state();
            let stopped_itself = fault.is_some() || state.live().is_none();
            let lingered = state.users.is_empty() && now.monotonic_ms >= state.preview_until_ms;
            if wanted && !stopped_itself && !lingered && !state.taken_down {
                return Some(opened_at_ms);
            }
            state.phase = StreamPhase::Closing;
            // One the Runtime takes down did not fail.
            let failed = stopped_itself && !state.taken_down;
            if wanted && failed {
                // The views are told the next try from here on, not only once it is closed.
                let next_try = NextTry::after(now, display.settings.retry_ms, true);
                state.next_try.get_or_insert(next_try);
            }
            failed.then(|| {
                fault.unwrap_or(DisplayStreamFailure {
                    cause: StreamCaptureCode::ScrcpyStreamEnded.code(),
                    step: None,
                    unconfirmed: 0,
                })
            })
        };
        let unconfirmed = kernel.close_display_stream(&display.alias);
        if let Some(fault) = fault {
            let failure = DisplayStreamFailure {
                unconfirmed,
                ..fault
            };
            self.display_failed(display, failure, self.display_now());
            return None;
        }
        self.fatal.report_live_view_stream(
            &Outcome::new(LiveViewCode::StreamClosed)
                .alias(&display.alias)
                .elapsed_ms(now.monotonic_ms.saturating_sub(opened_at_ms)),
        );
        let unconfirmed = self.retry_if_removed(&display.alias, unconfirmed);
        self.report_unconfirmed_display(&display.alias, unconfirmed);
        display.device.settle(StreamPhase::Closed, None);
        None
    }

    /// A keeper's step panicked: its stream is closed as one that failed.
    fn abandon_display(&self, display: &ViewDisplay) {
        let unconfirmed = catch_unwind(AssertUnwindSafe(|| {
            self.execution()
                .map_or(0, |kernel| kernel.close_display_stream(&display.alias))
        }))
        .unwrap_or(0);
        let failure = DisplayStreamFailure {
            cause: HostCode::RuntimeThreadPanicked.code(),
            step: None,
            unconfirmed,
        };
        self.display_failed(display, failure, self.display_now());
    }

    /// `display`'s stream did not open or stopped by itself, and is closed: said in the daemon's
    /// log unless the last failure said there, with no stream opened since, had the same cause at
    /// the same step, and tried again at the time the views were told when it stopped, else, and
    /// when the close outlasted that, `retry_ms` from `now`. An open given up by the shutdown is no
    /// failure.
    fn display_failed(
        &self,
        display: &ViewDisplay,
        failure: DisplayStreamFailure,
        now: RuntimeClockSample,
    ) {
        let now_ms = now.monotonic_ms;
        let next_try = (!self.live_views.streams.stopping()).then(|| {
            let told = display.device.state().next_try;
            told.filter(|next| next.failed && !next.due(now_ms))
                .unwrap_or_else(|| NextTry::after(now, display.settings.retry_ms, true))
        });
        let told = display
            .device
            .state()
            .told
            .filter(|told| told.cause == failure.cause && told.step == failure.step);
        if let Some(next_try) = next_try
            && told.is_none()
        {
            let line = Outcome::new(LiveViewCode::StreamFailed)
                .alias(&display.alias)
                .failure_code(failure.cause)
                .retry_after_ms(next_try.monotonic_ms.saturating_sub(now_ms));
            let line = match failure.step {
                Some(step) => line.stage(step),
                None => line,
            };
            self.fatal.report_live_view_stream(&line);
        }
        let unconfirmed = self.retry_if_removed(&display.alias, failure.unconfirmed);
        // As many as were said with the same failure, and still an owner's to try again: the same
        // ones. A command of the open that did not end is another one each time.
        let said = told.is_some_and(|told| told.unconfirmed == unconfirmed)
            && self
                .execution()
                .is_ok_and(|kernel| kernel.display_stream_left(&display.alias) > 0);
        if !said {
            self.report_unconfirmed_display(&display.alias, unconfirmed);
        }
        display.device.state().told = Some(DisplayStreamFailure {
            unconfirmed,
            ..failure
        });
        display.device.settle(StreamPhase::Closed, next_try);
    }

    /// Says in the daemon's log that `unconfirmed` resources of the stream opened for `alias` are
    /// not confirmed closed, when any are not.
    fn report_unconfirmed_display(&self, alias: &str, unconfirmed: u16) {
        if unconfirmed > 0 {
            self.fatal.report_live_view_stream(
                &Outcome::new(LiveViewCode::StreamUnconfirmed)
                    .alias(alias)
                    .count(unconfirmed),
            );
        }
    }
}

/// What a device's managed stream is, as its gate waits for it.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DisplayStreamForTest {
    /// Open and living.
    Open,
    /// Closed, with no failure before it.
    Closed,
    /// Closed after a failure, the next try waiting.
    Failed,
    /// Closed after an open the provider gave none for, the next one waiting.
    Declined,
}

/// The console's live view, S6, test builds: an application's emulator and its device's managed
/// stream, as the gate needs them.
#[cfg(test)]
impl RuntimeHost {
    /// Registers `instance_alias` at `endpoint`, its emulator last read as `state`.
    pub(crate) fn set_emulator_for_test(
        &self,
        instance_alias: &str,
        endpoint: Option<ResolvedInstanceEndpoint>,
        state: EmulatorRunningState,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(ContractLocation::LiveViewStatus)?;
        for instance in lock(
            &shared.registered_instances,
            ContractLocation::LiveViewStatus,
        )?
        .values_mut()
        .filter(|instance| instance.instance_alias == instance_alias)
        {
            if instance.adb_endpoint != endpoint {
                shared.invalidate_display_binding(instance.instance_id());
                instance.adb_endpoint = endpoint.clone();
            }
            instance.emulator_state = state;
        }
        Ok(())
    }

    /// Waits until the managed stream of `instance_alias`'s device is `wanted`; its keeper wakes
    /// the wait at each change. Whether it came to be so within a bound no working keeper needs.
    pub(crate) fn display_stream_becomes_for_test(
        &self,
        instance_alias: &str,
        wanted: DisplayStreamForTest,
    ) -> RuntimeHostResult<bool> {
        let shared = self.shared_ref(ContractLocation::LiveViewStatus)?;
        let instance_id = shared
            .resolve_instance(instance_alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        let device = shared
            .live_views
            .streams
            .device(shared.device_key(instance_id));
        let (_state, waited) = device
            .changed
            .wait_timeout_while(device.state(), Duration::from_secs(30), |state| {
                let now = match (&state.phase, state.next_try) {
                    (StreamPhase::Open(_), _) => Some(DisplayStreamForTest::Open),
                    (StreamPhase::Closed, Some(next)) if next.failed => {
                        Some(DisplayStreamForTest::Failed)
                    }
                    (StreamPhase::Closed, Some(_)) => Some(DisplayStreamForTest::Declined),
                    (StreamPhase::Closed, None) => Some(DisplayStreamForTest::Closed),
                    (StreamPhase::Opening | StreamPhase::Closing, _) => None,
                };
                now != Some(wanted)
            })
            .unwrap_or_else(PoisonError::into_inner);
        Ok(!waited.timed_out())
    }

    /// The next thread of the managed streams does not start, as when the system refuses it.
    pub(crate) fn refuse_display_thread_for_test(&self) -> RuntimeHostResult<()> {
        self.shared_ref(ContractLocation::LiveViewStatus)?
            .live_views
            .streams
            .refuse_thread_once
            .store(true, Ordering::Release);
        Ok(())
    }

    /// Whether the managed stream of `instance_alias`'s device was never asked for: no keeper runs
    /// and none ran.
    pub(crate) fn display_stream_untouched_for_test(
        &self,
        instance_alias: &str,
    ) -> RuntimeHostResult<bool> {
        let shared = self.shared_ref(ContractLocation::LiveViewStatus)?;
        let instance_id = shared
            .resolve_instance(instance_alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        let device = shared
            .live_views
            .streams
            .device(shared.device_key(instance_id));
        let state = device.state();
        Ok(matches!(state.phase, StreamPhase::Closed)
            && state.next_try.is_none()
            && shared.live_views.streams.keepers().is_empty())
    }
}
