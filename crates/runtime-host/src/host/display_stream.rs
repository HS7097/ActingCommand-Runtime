// SPDX-License-Identifier: AGPL-3.0-only

//! The console's live view, slice S6 (since 0.12.185; `actingd-config` 63; the coordinator's
//! rulings of 12-20 on S6; `contracts/live-view.md`, "The managed stream"): when the Runtime opens
//! a stream of a device for its live views alone, when it closes it, and what happens when one
//! does not open. The stream itself is the execution kernel's
//! (`ExecutionKernel::open_display_stream`); the hub (`live_view.rs`) reads it as it reads a
//! session's.
//!
//! - **One device, one stream** (item 1). Every view of a device whose configuration names an
//!   application of it (`live_view.display_stream.instances`) shares one, opened for the first of
//!   the device's applications the list names. A view wants it while no session of the device
//!   hands a stream and the level allows frames; it is opened only while no application of the
//!   device is fenced or lent and that application's emulator is on, never for a handset (item
//!   3). An emulator whose endpoint the configuration gives has no state the Runtime reads: it
//!   counts as on, and an open that finds it off fails as any other does.
//! - **The keeper.** One thread for each open: it opens the stream, keeps it, and closes it once
//!   no view has wanted it for `linger_ms`, once it stopped by itself, once its application is no
//!   longer registered, or at the shutdown; then it ends. So no request, no view's writer and no
//!   holder of a lock ever waits for an open or a close (item 5). An open can take as long as the
//!   device's own capture does to open; the shutdown has it give up at its next step.
//! - **A failure** (item 5). A stream that did not open or stopped by itself is tried again
//!   `retry_ms` later and never before, whichever views come and go meanwhile; until then each
//!   view of the device that could have one shows `paused` `capture_failed` with that time, and
//!   goes on through the frame tap. No view ends for it.
//! - **A close that is not clean** (item 6) is a line in the daemon's log and nothing else: no
//!   application is fenced. The kernel tries what was left again before the next open.
//! - **The daemon's log** (item 7): a line when a stream opened, one when it was closed or failed,
//!   one when a close left something; codes, the application's alias and numbers. Nothing is
//!   recorded (item 2).
//!
//! **Locks.** A device's state here is taken alone; under it only the stream's own lock, to ask
//! whether it lives. The list of keepers is taken alone. The kernel is called, and the registry
//! read, with none of them held.

use super::*;
use crate::codes::LiveViewCode;
use actingcommand_contract::EmulatorRunningState;
use actingcommand_device::{DisplayStreamSettings, LiveStream, StreamCaptureCode};
use actingcommand_execution_kernel::DisplayStreamFailure;
use actingcommand_runtime_config::LiveViewDisplayStream;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{PoisonError, Weak};
use std::time::Duration;

/// The longest a keeper sleeps before it looks at its stream, its views and the shutdown again. An
/// implementation detail, not a bound of the stream.
const WAKE_INTERVAL: Duration = Duration::from_millis(250);

/// The streams managed for the views (a part of the hub's memory): each device's, and the keepers
/// not joined yet.
#[derive(Default)]
pub(super) struct DisplayStreams {
    devices: Mutex<BTreeMap<InstanceId, Arc<DeviceStream>>>,
    keepers: Mutex<Vec<JoinHandle<()>>>,
    /// Set by the shutdown under the keepers' lock: no keeper starts any more.
    stopping: AtomicBool,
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
    /// The open views that want the stream.
    users: BTreeSet<u64>,
    /// When, on the Runtime's monotonic clock, the last of them let it go, and how long the stream
    /// stays open from then (that view's `linger_ms`).
    unused_since_ms: u64,
    linger_ms: u64,
    /// After a failure, when the next open is tried; it stays until one succeeds.
    next_try: Option<NextTry>,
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

/// When a stream that failed is tried again, on both of the Runtime's clocks.
#[derive(Debug, Clone, Copy)]
struct NextTry {
    monotonic_ms: u64,
    unix_ms: u64,
}

impl NextTry {
    fn after(now: RuntimeClockSample, retry_ms: u64) -> Self {
        Self {
            monotonic_ms: now.monotonic_ms.saturating_add(retry_ms),
            unix_ms: now.unix_ms.saturating_add(retry_ms),
        }
    }

    const fn due(self, now_ms: u64) -> bool {
        now_ms >= self.monotonic_ms
    }
}

/// What a view that may use its device's managed stream keeps: the device's place, the application
/// the stream is opened for and the settings the view opened with. A keeper runs on a copy of the
/// view's that started it.
#[derive(Clone)]
pub(super) struct ViewDisplay {
    device: Arc<DeviceStream>,
    alias: String,
    settings: LiveViewDisplayStream,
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

impl DeviceStream {
    fn state(&self) -> MutexGuard<'_, DeviceState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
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
        drop(self.changed.wait_timeout(self.state(), WAKE_INTERVAL));
    }
}

impl DeviceState {
    /// The stream while it is open and has not ended.
    fn live(&self) -> Option<LiveStream> {
        match &self.phase {
            StreamPhase::Open(stream) if stream.video_size().is_ok() => Some(stream.clone()),
            _ => None,
        }
    }

    /// What a view is told: `may_open`, whether the device may have a stream opened now. A failure
    /// whose next try is due and that no view waits for is no longer told.
    fn read(&self, may_open: bool, now_ms: u64) -> DisplayRead {
        let stream = self.live();
        let next_try = self.next_try.filter(|next| {
            stream.is_none() && may_open && !(self.users.is_empty() && next.due(now_ms))
        });
        DisplayRead {
            stream,
            next_try_unix_ms: next_try.map(|next| next.unix_ms),
        }
    }

    /// The view `view_id` wants the stream no more; whether it was the last that did.
    fn leave(&mut self, view_id: u64, now_ms: u64, linger_ms: u64) -> bool {
        let last = self.users.remove(&view_id) && self.users.is_empty();
        if last {
            self.unused_since_ms = now_ms;
            self.linger_ms = linger_ms;
        }
        last
    }
}

/// Whether `instance` is on an emulator the Runtime takes as running (the module's description).
fn on_running_emulator(instance: &RegisteredInstance) -> bool {
    let Some(endpoint) = instance
        .adb_endpoint
        .as_ref()
        .and_then(ResolvedInstanceEndpoint::bound)
    else {
        return false;
    };
    endpoint.handset().is_none()
        && match instance.emulator_state {
            EmulatorRunningState::On { .. } => true,
            EmulatorRunningState::Off { .. } => false,
            EmulatorRunningState::Unknown => endpoint.discovered_binding().is_none(),
        }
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
            alias,
            settings: settings.clone(),
        }))
    }

    /// What `display`'s stream gives a view now, changing nothing. `free`: no application of the
    /// device is fenced or lent and its level allows frames.
    pub(super) fn peek_display(
        &self,
        display: &ViewDisplay,
        free: bool,
        now: RuntimeClockSample,
    ) -> DisplayRead {
        let may_open = free && self.display_emulator_on(&display.alias);
        display.device.state().read(may_open, now.monotonic_ms)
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
        let may_open = free && self.display_emulator_on(&display.alias);
        let now_ms = now.monotonic_ms;
        let settings = &display.settings;
        let (read, start, stopped_itself) = {
            let mut state = display.device.state();
            let live = state.live().is_some();
            // Its keeper closes it and says so; the next try counts from here.
            let stopped_itself = !live && matches!(state.phase, StreamPhase::Open(_));
            if stopped_itself {
                state
                    .next_try
                    .get_or_insert(NextTry::after(now, settings.retry_ms));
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
                state.users.insert(view_id);
            } else {
                state.leave(view_id, now_ms, settings.linger_ms);
            }
            let start = may_open && closed && state.next_try.is_none_or(|next| next.due(now_ms));
            if start {
                state.phase = StreamPhase::Opening;
            }
            (state.read(may_open, now_ms), start, stopped_itself)
        };
        if stopped_itself {
            display.device.changed.notify_all();
        }
        if gone() {
            let mut state = display.device.state();
            state.leave(view_id, now_ms, settings.linger_ms);
            if start {
                state.phase = StreamPhase::Closed;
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
        let last = display
            .device
            .state()
            .leave(view_id, now_ms, display.settings.linger_ms);
        if last {
            display.device.changed.notify_all();
        }
    }

    /// The shutdown began: no stream is opened any more, an open under way gives up at its next
    /// step and every keeper closes its stream.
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

    /// The end of the shutdown's part here, once no view is served any more: the keepers are
    /// joined, and what earlier closes left is tried a last time.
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

    /// Whether the application `alias` is on an emulator the Runtime takes as running; `false` when
    /// the registry cannot be read.
    fn display_emulator_on(&self, alias: &str) -> bool {
        lock(&self.registered_instances, ContractLocation::LiveViewStatus).is_ok_and(|registry| {
            registry
                .values()
                .any(|instance| instance.instance_alias == alias && on_running_emulator(instance))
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
        let streams = &self.live_views.streams;
        let mut keepers = streams.keepers();
        let host = match self.own_handle.get() {
            Some(host) if !streams.stopping() => host.clone(),
            _ => {
                drop(keepers);
                display.device.settle(StreamPhase::Closed, None);
                return;
            }
        };
        let kept = display.clone();
        let spawned = thread::Builder::new()
            .name("actingd-display-stream".to_owned())
            .spawn(move || keep_stream(&host, &kept));
        let keeper = match spawned {
            Ok(keeper) => keeper,
            Err(_) => {
                drop(keepers);
                let failure = DisplayStreamFailure {
                    cause: HostCode::InstanceWorkerSpawnFailed.code(),
                    step: None,
                    unconfirmed: 0,
                };
                self.display_failed(display, failure, now);
                return;
            }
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
        let settings = DisplayStreamSettings {
            video_bit_rate: display.settings.video_bit_rate,
            max_fps: display.settings.max_fps,
        };
        let opened = kernel.open_display_stream(&display.alias, &settings, &|| {
            self.live_views.streams.stopping()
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
                self.fatal.report_live_view_stream(&line);
                display.device.settle(StreamPhase::Open(stream), None);
                return Some(now.monotonic_ms);
            }
            Ok(None) => DisplayStreamFailure {
                cause: HostCode::DeviceSystemBackendMissing.code(),
                step: None,
                unconfirmed: 0,
            },
            Err(failure) => failure,
        };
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
            let lingered = state.users.is_empty()
                && now.monotonic_ms >= state.unused_since_ms.saturating_add(state.linger_ms);
            if wanted && !stopped_itself && !lingered {
                return Some(opened_at_ms);
            }
            state.phase = StreamPhase::Closing;
            stopped_itself.then(|| {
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
    /// log, and tried again `retry_ms` from `now`. An open given up by the shutdown is no failure.
    fn display_failed(
        &self,
        display: &ViewDisplay,
        failure: DisplayStreamFailure,
        now: RuntimeClockSample,
    ) {
        let retry_ms = display.settings.retry_ms;
        let stopping = self.live_views.streams.stopping();
        if !stopping {
            let line = Outcome::new(LiveViewCode::StreamFailed)
                .alias(&display.alias)
                .failure_code(failure.cause)
                .retry_after_ms(retry_ms);
            let line = match failure.step {
                Some(step) => line.stage(step),
                None => line,
            };
            self.fatal.report_live_view_stream(&line);
        }
        self.report_unconfirmed_display(&display.alias, failure.unconfirmed);
        let next_try = (!stopping).then(|| NextTry::after(now, retry_ms));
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
            instance.adb_endpoint = endpoint.clone();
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
                let now = match state.phase {
                    StreamPhase::Open(_) => Some(DisplayStreamForTest::Open),
                    StreamPhase::Closed if state.next_try.is_some() => {
                        Some(DisplayStreamForTest::Failed)
                    }
                    StreamPhase::Closed => Some(DisplayStreamForTest::Closed),
                    StreamPhase::Opening | StreamPhase::Closing => None,
                };
                now != Some(wanted)
            })
            .unwrap_or_else(PoisonError::into_inner);
        Ok(!waited.timed_out())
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
