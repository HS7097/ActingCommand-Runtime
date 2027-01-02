// SPDX-License-Identifier: AGPL-3.0-only

// The console's live view, slice S6 (since 0.12.185; `actingd-config` 63; the coordinator's rulings
// of 12-20 on S6 and of 12-25 on the S6 review; contracts/live-view.md, "The managed stream"), on a
// real host with a fake emulator and the Runtime's manual clock, the console's side read through the
// surface crate's reader. The fake emulator's streams for the views are the gate's own
// (`FakeDisplays`): what each open answers, what each close leaves, and every step in order. The
// emulator's endpoint is one the configuration gives, so no watch of the Runtime's reads it.
// - s6_h1: the application named: the first view has one stream opened with the configured rates and
//   is `live` from it, off the tap, its frames naming no session; a second view of the device shares
//   it; once both are closed it stays for `linger_ms`, a view opened within that uses it again, and
//   after it the stream is closed. One line at its open and one at its close.
// - s6_h2: with the shipped defaults a preview opens no stream; windows of an emulator or a bound
//   Android phone do, until the last close, disconnect, expiry or change of binding. On the UI
//   connection a held phone shows the frame its gestures name and keeps its prior pause. An EOF
//   during the input open prevents the first press and gives the phone back. A first-start
//   pause can leave this member or its sibling unprepared; a failed self-check cannot. Since 0.12.206
//   a control on the window's video opens the touch of such a phone afresh too.
// - s6_h3: no stream is opened, and the view shows S2's words, for an application not named, on a
//   handset, at the level of no frames, fenced, lent, on an emulator that is off, and on one the
//   Runtime could not read. A window refuses a stale instance id and unsupported targets. A stale
//   or foreign control, wrong frame or geometry, or unsupported gesture sends nothing. Neither
//   a short remaining grant nor a link that went down and back permits a press. An emulator
//   replaced while a control waits cannot supply the new holder's first control frame. A late
//   open from before takeover cannot authorize video after release.
// - s6_h4: an open that fails: `paused` `capture_failed` until `retry_ms` later, the view not ended;
//   nothing is tried a millisecond before then, and one open then makes it `live`. A window never
//   falls back to work frames.
// - s6_h5: a stream that stops by itself: the same, the view back on the tap meanwhile.
// - s6_h6: a session of the device hands a stream: the view follows that one, and the managed one is
//   closed after `linger_ms`. A window that leaves the session's stream does not close it.
// - s6_h7: a close that leaves a resource: one warning, the application still served; the next open
//   tries what was left first, and while it is still left opens nothing.
// - s6_h8: the same run without a view, with a preview or with a window: the task succeeds, each
//   whole ledger the same record by record, normalised as gate_live_view_s2 normalises it; the
//   session copies nothing for the view, which shows the stream alone. A takeover waits behind
//   a run; cancelling it leaves the run alone, and disconnecting releases a granted one.
// - s6_h9: the shutdown closes an open stream, and has an open under way give up; while one is under
//   way the view's requests are answered. A last window closing cancels its own pending open.
//   An input whose effect is uncertain is recorded once and never sent again. A refusal of
//   the first press is distinguished from a failure with the same cause after contact. At the
//   first touch open too, only a confirmed refusal says nothing was pressed.
// - s6_h10: the keys set by an instruction: the views opened before keep what they read, the next one
//   has its stream opened with the values set.
// - s6_h11: views of two applications on one device share its one stream, which stays open for the
//   other's view once the first's is closed. A window does not renew a preview's linger.
// - s6_h12: an open the provider gives none for just then: no line, the words of an emulator that is
//   off; it is asked again `retry_ms` later and not before, or once the emulator was off and on.
// - s6_h13: a keeper's thread that does not start: a failure of its own code, tried again.
// - s6_h14: a stream that stopped by itself shows the next try from the moment its close begins.
// - s6_h15: an original view of a display the stream crops is not outgrown by the display's own frame
//   once the stream stopped, whether or not a session took a frame before the view opened.
// - s6_h16: an open that panics is a failure like another, its thread alone gone.
// - s6_h17: an application removed while its stream is open: the stream is closed, its view ends
//   `instance_removed`, which the record of its end says too (S5), and what the close left is tried
//   once more at once.
// - s6_h18: an application removed after its stream was closed: what that close left is tried once
//   more.
// - s6_h19: the shutdown tries what closes left once, every application's at the same time, and says
//   what is still left.
// The three fixes of 0.12.190 (what the managed stream did wrong on a running emulator):
// - s6_h20: a stop and a start of the emulator the Runtime drives: the stream is closed before the
//   Stop reaches the emulator, none is opened until the Start is over, then one is; nothing failed.
// - s6_h21: an open under way is given up for the Runtime's own Stop, and none is tried while the
//   emulator is read as off; no line.
// - s6_h22: a device whose emulator a later reading of another of its applications says is off has
//   none opened, until a reading says it is on.
// - s6_h23: a failure is said once while the tries fail for the same cause at the same step, again
//   for another cause and after a stream opened; none is tried while the emulator is off.
// - s6_h24: what a close left is not said again while the next opens fail for it alone.
// - s6_h25: a list entry no application has, and one on a handset: one warning each, at the start and
//   when an instruction sets the list, not for another key; the other entries work.
// Since 0.12.200 (Workflow #513, an emulator renumbered):
// - s6_h26: a changed file gives the application another emulator: the stream of the one before is
//   closed before its registration is replaced. The preview follows it; the fixed window ends.
//   Under a pause a poll or an explicit discovery can see a different port before the binding
//   changes. Neither an existing view nor a new window may use the old port then.
//   Between polls a window checks the name and port on each open and before borrowing a stream.
//   A confirmed stop retires all old windows even if a new process later reuses the port;
//   an absent name does not hide a conflicting port.
// Since 0.12.205 (Workflow #535, window control):
// - s6_h27: a window takes the device beside the pause of a battle that runs out, which stays as it
//   is: a look that comes due and the pause's deadline wait for the window and come after it. Any
//   other pause with a deadline refuses the window.
// - s6_h28: behind a run the window waits to the end of the run's lease and its end grace, and on
//   when the run renews it. Nothing the window asks meanwhile reaches the device or that lease.
// - s6_h29: a refresh or a gesture on a current picture renews the grant once less than half of it
//   is left; a poll, the view's renewal and a stale gesture do not. Unattended it ends on time, and
//   another client's lease is neither renewed nor pressed under.
// - s6_h30: refreshes alone renew the grant for five minutes from the grant, or from the last gesture,
//   and no longer: the next one still gives its picture, and the grant ends at the deadline it had.
// - s6_h31: a refresh and a gesture whose renewal the scheduler refuses because the lease is gone: the
//   control ends, no picture is taken and nothing is pressed.
// No test reads the wall clock or sleeps: a wait for a stream blocks on the condition its keeper
// signals (`display_stream_becomes_for_test`), one for a step on the fake emulator's. The view's
// writer thread asks for the stream too, and shows what it read of it a moment later: once the
// stream, the emulator or the clock changed, a test waits for the writer's next serve
// (`Managed::served`) before it checks what the view shows.

use super::gate_369_s6c::{instance_scope, of_request, pause};
use super::gate_398_rd1b::bound;
use super::gate_479_f3a::bound_ios;
use super::gate_513_b1_1b::spec_of;
use super::gate_515_acipb_wire::{acipb_failure, acipb_handset, acipb_open_failure};
use super::gate_live_view_s2::{
    ALIAS, FRAME, assert_refused, assert_same_run, configured_state, connection, ended_header_of,
    header_of, latest_frame, longest_lease, manual_clock, observe, open_of, reader_of,
    recovery_off, request_of, run_task, send, status_of, succeeded, traced_run_in, writer_served,
};
use super::gate_live_view_s3::{FakeStream, INTERVAL_AT_60, all_of, defer_dispatch};
use super::gate_live_view_s5::opened_then_ended;
use super::instance_workers::{closed_ledger_events, wait_until_or};
use super::*;
use crate::codes::InstanceChangeProblem;
use crate::host::DisplayStreamForTest;
use actingcommand_contract::outcome::{Category, Location, Outcome};
use actingcommand_contract::{
    ConfigSettingChange, DeviceLinkState, EmulatorInstanceAction, EmulatorRunningState,
    InstanceChangeKind, InstancePauseStage, InstancePauseState, LiveViewControlAction as Control,
    LiveViewControlAnswer as Answer, LiveViewEdge, LiveViewEnd, LiveViewGesture as Gesture,
    LiveViewOpened, LiveViewPause, LiveViewRequest, LiveViewSource, LiveViewState,
    LiveViewStatusEntry, RequestId, RuntimeChannel, RuntimeConfigManifest, SchedulingPauseMode,
    SchedulingPauseReason, TAKEOVER_RUNNING_OUT_PAUSE_REASON,
};
use actingcommand_device::codes::DeviceStage;
use actingcommand_device::{
    AcipbFailure, AcipbProblem, DisplayStream, DisplayStreamFault, DisplayStreamOpenFailure,
    DisplayStreamSettings, InputBridgeGesture, MumuDiscoveryReport, OpenedDisplayStream,
    StreamCaptureCode, handset_label,
};
use actingcommand_execution_kernel::{
    HandsetEndpoint, ResolvedAdbEndpoint, ResolvedInstanceEndpoint,
};
use actingcommand_live_view_surface::{
    EndWord, FrameSource, ImageBound, PauseWord, SurfaceSize, ViewState as SurfaceState,
};
use actingcommand_runtime_config::{
    DefaultsFile, annotate_settable, mechanism_rows, render_parameters,
};
use actingcommand_scheduler::{ClaimKind, SchedulerError};
use serde_json::{Value, json};
use std::sync::{Condvar, Mutex, MutexGuard};

// Since 0.12.205: the Lab's probe of a window's control, on this gate's phone (s6_l1, s6_l2) and on its
// paired emulator (s6_l3); since 0.12.206 on the window's live video too (s6_l4, s6_l5).
mod lab_control;
// Since 0.12.206: a control that acts on a window's video, and the frames the window keeps for a press
// (s6_p1, s6_p2), and that control's own takeover, presses and presence (s6_v1 and on).
mod press_frames;
mod video_control;

// Since 0.12.206: what a window goes by is the configuration's (s6_k1, s6_k2).
mod control_settings;

/// The configured `retry_ms`, shorter than a view's longest lease.
const RETRY_MS: u64 = 10_000;
/// The shortest `retry_ms`, for many tries within one lease.
const SHORT_RETRY_MS: u64 = 1_000;
/// The shipped `linger_ms`.
const LINGER_MS: u64 = 5_000;
/// How long a window's grant lasts here: `live_view.control.hold_ms` of this gate's configuration
/// ([`manifest`]), the shortest it takes. It outlasts a window that nobody keeps open ([`pass`]).
const GRANT_MS: u64 = 60_000;
/// How long everybody else's lease lasts: the lease time of the tests' scheduler (`config`).
const LEASE_MS: u64 = 5_000;
/// The shipped `live_view.control.picture_max_age_ms`.
const PICTURE_MS: u64 = 3_000;
/// Another application, on `ALIAS`'s device or on one of its own.
const OTHER: &str = "node.b";
/// The most a wait of the gate lasts, longer than any working keeper needs, and than the Runtime's
/// stop of an emulator waits for a stream's close (5 seconds). A wait that outlasts it fails.
const GATE_WAIT: Duration = Duration::from_secs(30);

/// One step the fake emulator's streams took.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    /// A stream opened, with these settings.
    Opened(DisplayStreamSettings),
    /// An open that failed.
    Refused,
    /// An open that gave no stream just then.
    Declined,
    /// An open that panicked.
    Panicked,
    /// An open held until the script lets it finish or its owner gives it up.
    Held,
    /// An owner told to close that waits before it does ([`Script::holding_close`]).
    Closing,
    /// An owner closed.
    Closed,
    /// An owner's close that waited for others in vain ([`Script::together`]).
    ClosedAlone,
    /// The backend table took a new registration of `ALIAS` ([`ChangedAlias`]).
    Replaced,
}

#[derive(Default)]
struct Script {
    steps: Vec<Step>,
    streams: Vec<Arc<FakeStream>>,
    /// How many of the next opens fail, give no stream, and panic.
    failing: usize,
    declining: usize,
    panicking: usize,
    /// The step the opens that fail fail at, when it is not the push of the server.
    failing_at: Option<Location>,
    /// Whether to hold an open until this flag is cleared or the open is given up.
    held: bool,
    /// The size of the pictures of each stream opened, [`FRAME`] when not set, and the display they
    /// are cropped from.
    cropped: Option<((u32, u32), (u32, u32))>,
    /// Whether the owner of the open stream says that it stopped while its handle still lives.
    stopped: bool,
    /// Whether an owner's close waits, its stream ended, until this is false.
    holding_close: bool,
    /// How many closes began, and how many must have before one that began goes on.
    closes_begun: usize,
    together: usize,
    /// What each of the next closes leaves, in order; nothing once they are used up.
    left: VecDeque<u16>,
}

/// The streams the fake emulator opens for the views, their first picture all `10` × their number.
#[derive(Clone, Default)]
pub(super) struct FakeDisplays {
    script: Arc<(Mutex<Script>, Condvar)>,
}

impl FakeDisplays {
    fn script(&self) -> MutexGuard<'_, Script> {
        self.script.0.lock().expect("fake displays")
    }

    fn step(&self, step: Step) {
        self.script().steps.push(step);
        self.script.1.notify_all();
    }

    fn steps(&self) -> Vec<Step> {
        self.script().steps.clone()
    }

    fn opens(&self) -> usize {
        self.steps()
            .iter()
            .filter(|step| matches!(step, Step::Opened(_)))
            .count()
    }

    /// The stream opened last.
    fn stream(&self) -> Arc<FakeStream> {
        Arc::clone(self.script().streams.last().expect("an opened stream"))
    }

    /// Waits until the steps taken are as `wanted` says.
    fn wait_steps(&self, wanted: impl Fn(&[Step]) -> bool) {
        let (script, waited) = self
            .script
            .1
            .wait_timeout_while(self.script(), GATE_WAIT, |script| !wanted(&script.steps))
            .expect("fake displays");
        assert!(!waited.timed_out(), "the steps came: {:?}", script.steps);
    }

    /// The steps that closed an owner.
    fn closes(&self) -> usize {
        self.steps()
            .iter()
            .filter(|step| **step == Step::Closed)
            .count()
    }

    /// Lets an owner's close that waits go on.
    fn let_close(&self) {
        self.script().holding_close = false;
        self.script.1.notify_all();
    }
}

fn start_failed(at: Option<Location>) -> DisplayStreamOpenFailure {
    DisplayStreamOpenFailure {
        fault: DisplayStreamFault {
            code: StreamCaptureCode::ScrcpyServerStartFailed,
            step: Some(at.unwrap_or(DeviceStage::CaptureScrcpyServerPush.location())),
        },
        remaining: 0,
        left: None,
    }
}

impl FakeDisplayStreams for FakeDisplays {
    fn open(
        &self,
        settings: &DisplayStreamSettings,
        stopped: &dyn Fn() -> bool,
    ) -> Result<Option<OpenedDisplayStream>, DisplayStreamOpenFailure> {
        let (held, instead, cropped, failing_at) = {
            let mut script = self.script();
            let script = &mut *script;
            let instead = [
                (&mut script.failing, Step::Refused),
                (&mut script.declining, Step::Declined),
                (&mut script.panicking, Step::Panicked),
            ]
            .into_iter()
            .find(|(left, _)| **left > 0)
            .map(|(left, step)| {
                *left -= 1;
                step
            });
            (script.held, instead, script.cropped, script.failing_at)
        };
        if held {
            self.step(Step::Held);
            while self.script().held {
                if stopped() {
                    return Err(start_failed(failing_at));
                }
                thread::yield_now();
            }
        }
        if let Some(instead) = instead {
            self.step(instead);
            return match instead {
                Step::Declined => Ok(None),
                Step::Panicked => panic!("injected panic of an open for the views"),
                _ => Err(start_failed(failing_at)),
            };
        }
        let number = u8::try_from(self.script().streams.len() + 1).expect("a small number");
        let size = cropped.map_or(FRAME, |(size, _)| size);
        let (stream, handle) = FakeStream::started(size, number * 10);
        if let Some((_, display)) = cropped {
            stream.crops(display);
        }
        self.script().streams.push(Arc::clone(&stream));
        self.step(Step::Opened(*settings));
        Ok(Some(OpenedDisplayStream {
            stream: handle,
            owner: Box::new(FakeOwner {
                displays: self.clone(),
                stream,
            }),
        }))
    }
}

/// The owner of a stream of [`FakeDisplays`].
struct FakeOwner {
    displays: FakeDisplays,
    stream: Arc<FakeStream>,
}

impl DisplayStream for FakeOwner {
    fn fault(&mut self) -> Option<DisplayStreamFault> {
        let stopped = self.stream.has_ended() || self.displays.script().stopped;
        stopped.then_some(DisplayStreamFault {
            code: StreamCaptureCode::ScrcpyStreamEnded,
            step: None,
        })
    }

    fn close(&mut self) -> u16 {
        self.stream.end();
        let mut script = self.displays.script();
        script.stopped = false;
        script.closes_begun += 1;
        if script.holding_close {
            script.steps.push(Step::Closing);
        }
        self.displays.script.1.notify_all();
        let (mut script, waited) = self
            .displays
            .script
            .1
            .wait_timeout_while(script, GATE_WAIT, |script| {
                script.holding_close || script.closes_begun < script.together
            })
            .expect("fake displays");
        script.steps.push(if waited.timed_out() {
            Step::ClosedAlone
        } else {
            Step::Closed
        });
        let left = script.left.pop_front().unwrap_or(0);
        self.displays.script.1.notify_all();
        left
    }
}

/// The daemon's log of the managed streams.
#[derive(Default)]
struct StreamLog {
    lines: Mutex<Vec<Outcome>>,
}

impl RuntimeDaemonReporter for StreamLog {
    fn fatal_latched(&self, _outcome: &Outcome) {}

    fn step_skipped(&self, _outcome: &Outcome) {}

    fn warning_recorded(&self, _outcome: &Outcome) {}

    fn live_view_stream(&self, outcome: &Outcome) {
        self.lines
            .lock()
            .expect("the daemon's log")
            .push(outcome.clone());
    }
}

impl StreamLog {
    fn lines(&self) -> Vec<Outcome> {
        self.lines.lock().expect("the daemon's log").clone()
    }

    fn codes(&self) -> Vec<String> {
        self.lines()
            .iter()
            .map(|line| line.code().as_str().to_owned())
            .collect()
    }
}

/// The values of `line`, whole.
pub(super) fn values(line: &Outcome) -> Value {
    Value::Object(line.values().clone())
}

/// The configuration a start renders from a file whose `live_view` section holds `stream` as its
/// `display_stream`, and [`GRANT_MS`], over the shipped defaults.
fn manifest(stream: Value) -> RuntimeConfigManifest {
    section(json!({"display_stream": stream, "control": {"hold_ms": GRANT_MS}}))
}

/// The configuration a start renders from a file whose `live_view` section is `live_view`, over the
/// shipped defaults. Read by `gate_535_ios_window` too.
pub(super) fn section(live_view: Value) -> RuntimeConfigManifest {
    let (_, defaults) = DefaultsFile::shipped().expect("the defaults file parses");
    let mut parameters = render_parameters(
        &mechanism_rows(),
        &[],
        &defaults,
        &json!({ "live_view": live_view }),
        &|_| None,
    )
    .expect("the section resolves");
    annotate_settable(&mut parameters).expect("every key is in the key table");
    RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters,
    }
}

/// `display_stream` naming `ALIAS`, tried again after [`RETRY_MS`].
fn named() -> Value {
    json!({"instances": [ALIAS], "retry_ms": RETRY_MS})
}

/// The endpoint of an emulator the configuration addresses itself.
fn endpoint() -> ResolvedAdbEndpoint {
    ResolvedAdbEndpoint::new("127.0.0.1", FAKE_EMULATOR_ADB_PORT, false)
}

fn window_request(host: &RuntimeHost) -> LiveViewRequest {
    let state = host
        .instance_state_summary_for_test()
        .expect("the registered application");
    LiveViewRequest {
        window_for: Some(state.registered[ALIAS].0),
        ..longest_lease()
    }
}

fn control(view_id: u64, action: Control) -> RuntimeOperation {
    RuntimeOperation::LiveViewControl {
        instance_alias: ALIAS.to_owned(),
        view_id,
        action,
    }
}

// A control's answers are read by `gate_535_ios_window` too (`pub(super)`).
pub(super) fn answer(receipt: &RuntimeReceipt) -> Answer {
    let Some(RuntimeResult::LiveViewControlled { answer }) = receipt.result() else {
        panic!("a control reply: {receipt:?}");
    };
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    *answer
}

pub(super) fn held(receipt: &RuntimeReceipt) -> RequestId {
    let Answer::Held {
        control_id,
        capabilities,
        ..
    } = answer(receipt)
    else {
        panic!("the window holds the device: {receipt:?}");
    };
    assert!(capabilities.tap && capabilities.long_tap && capabilities.swipe);
    assert!(!capabilities.back);
    control_id
}

pub(super) fn on_frame(frame: Answer, gesture: Gesture) -> Control {
    let Answer::Refreshed {
        control_id,
        frame_id,
        frame_seq,
        geometry_seq,
        ..
    } = frame
    else {
        panic!("a refreshed frame: {frame:?}");
    };
    Control::Input {
        control_id,
        frame_id,
        frame_seq,
        geometry_seq,
        gesture,
    }
}

/// The watch's actual list entry, as in the handset link gate.
fn phone_link(host: &RuntimeHost, state: DeviceLinkState) {
    use actingcommand_execution_kernel::DeviceLinkWatchEvent;

    host.device_link_event_for_test(DeviceLinkWatchEvent::Links(BTreeMap::from([(
        ALIAS.to_owned(),
        state,
    )])))
    .expect("the handset's link");
}

/// A failure after admission has exactly one input outcome, the receipt's terminal. Read by
/// `gate_535_ios_window` too.
pub(super) fn failed_press(
    host: &RuntimeHost,
    receipt: &RuntimeReceipt,
    effect: EffectDisposition,
) -> Outcome {
    let records = of_request(host, receipt.request_id());
    let writes = records
        .iter()
        .filter(|record| matches!(record.payload(), EventPayload::Input(_)))
        .collect::<Vec<_>>();
    let [intent, terminal] = writes.as_slice() else {
        panic!("one intent and one outcome: {writes:?}");
    };
    assert_eq!(intent.event_type(), EventType::InputIntent);
    let EventPayload::Input(InputPayload::Failed(failed)) = terminal.payload() else {
        panic!("one failed input: {terminal:?}");
    };
    assert_eq!(intent.links().action_id(), terminal.links().action_id());
    assert_eq!(
        receipt.terminal().expect("failure terminal").sequence,
        terminal.sequence()
    );
    assert_eq!(failed.effect_disposition(), effect);
    failed.outcome().clone()
}

const ON: EmulatorRunningState = EmulatorRunningState::On {
    observed_at_unix_ms: POLICY_NOW_UNIX_MS,
};
const OFF: EmulatorRunningState = EmulatorRunningState::Off {
    observed_at_unix_ms: POLICY_NOW_UNIX_MS,
};

fn phone_registration(
    alias: &str,
    id: InstanceId,
    state: &FakeState,
    clock: &Arc<ManualRuntimeClock>,
) -> ResolvedExecutionInstance {
    let resolved = acipb_handset(alias, id);
    let config = resolved.configuration().expect("the ACIPB pair");
    *state.backends.lock().expect("use the registration") = None;
    *state.capture_clock.lock().expect("capture clock") = Some(Arc::clone(clock));
    *state.input_selection.lock().expect("input selection") =
        Some(actingcommand_device::InputSelectionContext {
            backend: actingcommand_device::TouchBackendName::Acipb,
            serial: config.resolved_serial.clone(),
        });
    *state.capture_selection.lock().expect("capture selection") =
        Some(actingcommand_device::CaptureSelectionContext {
            requested: actingcommand_device::CaptureBackendChoice::Acipb,
            configured_adb: config.capture_adb.clone(),
            configured_serial: config.configured_serial.clone(),
            resolved_adb: config.capture_adb.clone(),
            selected_serial: config.resolved_serial.clone(),
            mumu: None,
            nemu_frame: None,
        });
    state.acipb_idle_ms.store(10_000, Ordering::Release);
    state.observed_open.store(true, Ordering::Release);
    resolved
}

/// A host of `ALIAS` alone on a running emulator or a bound ACIPB handset. Its read-only
/// video comes from `displays`, independently of the registered capture and input backends.
fn host_of(
    root: &TempDir,
    clock: &Arc<ManualRuntimeClock>,
    state: Arc<FakeState>,
    displays: &FakeDisplays,
    log: &Arc<StreamLog>,
    stream: Value,
    phone: bool,
) -> RuntimeHost {
    let settings = config(root).with_config_manifest(manifest(stream));
    host_as(settings, clock, state, displays, log, phone)
}

/// [`host_of`] on `settings`, the configuration included.
fn host_as(
    settings: RuntimeHostConfig,
    clock: &Arc<ManualRuntimeClock>,
    state: Arc<FakeState>,
    displays: &FakeDisplays,
    log: &Arc<StreamLog>,
    phone: bool,
) -> RuntimeHost {
    let scripted: Arc<dyn FakeDisplayStreams> = Arc::new(displays.clone());
    *state.display_streams.lock().expect("fake display streams") = Some(scripted);
    let id = instance_id();
    let mut provider = FakeProvider::one(ALIAS, id, Arc::clone(&state));
    if phone {
        provider = provider
            .with_resolved_for(ALIAS, phone_registration(ALIAS, id, &state, clock))
            .with_link_watch(Arc::new(FakeLinkWatches::default()))
            .with_handset(ALIAS, Arc::new(FakeHandset::default()));
    }
    let reporter: Arc<dyn RuntimeDaemonReporter> = Arc::clone(log) as _;
    let host = RuntimeHost::start(
        settings
            .with_runtime_clock(clock.clone())
            .with_stuck_recovery(recovery_off(&[ALIAS]))
            .with_daemon_reporter(reporter),
        Arc::new(provider),
    )
    .expect("runtime host");
    if phone {
        phone_link(&host, DeviceLinkState::Device);
    } else {
        // Addressed by the configuration itself, no state read yet: taken as running.
        host.set_emulator_for_test(
            ALIAS,
            Some(ResolvedInstanceEndpoint::Bound(endpoint())),
            EmulatorRunningState::Unknown,
        )
        .expect("the application on its emulator");
    }
    host
}

/// A host of `ALIAS` alone on a discovered emulator whose capture and input are registered as one
/// pair, as a window's control needs them; its video comes from `displays`. The fake's own frames are
/// no such pair's, so the Runtime refuses each refresh of a control here once it captured.
fn paired_emulator(
    root: &TempDir,
    clock: &Arc<ManualRuntimeClock>,
    displays: &FakeDisplays,
) -> (Arc<FakeState>, RuntimeHost) {
    let pair = super::gate_hs3::registration(actingcommand_device::TouchBackendChoice::NemuIpc);
    let resolved = ExecutionBackendRegistry::new([pair])
        .expect("paired registry")
        .resolve(super::gate_hs3::ALIAS)
        .expect("paired emulator");
    let registration = resolved.configuration().expect("the configured backends");
    let state = Arc::new(FakeState {
        emulator_profile: Some(resolved.capabilities().expect("paired profile").clone()),
        ..FakeState::default()
    });
    *state.backends.lock().expect("the pair") = Some((
        registration.input_backend.clone(),
        registration.capture_backend.clone(),
    ));
    state.emulator_control.store(true, Ordering::Release);
    state.physical_task_geometry.store(true, Ordering::Release);
    state.observed_open.store(true, Ordering::Release);
    *state.display_streams.lock().expect("video") = Some(Arc::new(displays.clone()));
    let host = RuntimeHost::start(
        config(root)
            .with_runtime_clock(clock.clone())
            .with_config_manifest(manifest(named())),
        Arc::new(FakeProvider::one(
            ALIAS,
            resolved.instance_id(),
            Arc::clone(&state),
        )),
    )
    .expect("host with a paired emulator");
    (state, host)
}

/// `display_stream` naming `ALIAS` and `OTHER`, tried again after [`RETRY_MS`].
fn both_named() -> Value {
    json!({"instances": [ALIAS, OTHER], "retry_ms": RETRY_MS})
}

/// The hash of the file without `ALIAS`.
const WITHOUT_ALIAS: &str =
    "sha256:5555555555555555555555555555555555555555555555555555555555555555";

/// The hash of the file that has `ALIAS` on another emulator.
const RENUMBERED_ALIAS: &str =
    "sha256:7777777777777777777777777777777777777777777777777777777777777777";

/// What the removal of `ALIAS` (`id`), and its other emulator, while the host of [`host_of_two`] runs
/// need of the daemon: a reader of its configuration that answers an apply with the file of its hash,
/// without that application ([`WITHOUT_ALIAS`]) or with it on another emulator
/// ([`RENUMBERED_ALIAS`]), and the backend table that takes it out, or gives the fake provider its new
/// registration and notes that among the steps of `displays`.
struct ChangedAlias {
    state_root: PathBuf,
    id: InstanceId,
    displays: FakeDisplays,
    /// How the fake provider resolves `ALIAS`, as its registration in use says.
    resolved: Arc<Mutex<ResolvedExecutionInstance>>,
}

impl InstanceReassembler for ChangedAlias {
    fn reassemble_candidate(
        &self,
        _part: &str,
        _config_sha256: &str,
    ) -> Result<ReassembledCandidate, InstanceChangeRefusal> {
        Err(InstanceChangeRefusal::new(
            InstanceChangeProblem::UnsupportedChange,
        ))
    }

    fn reassemble_configuration(
        &self,
        config_sha256: &str,
        _discovered: &[DiscoveredPlace],
    ) -> Result<AppliedConfiguration, InstanceChangeRefusal> {
        let renumbered = config_sha256 == RENUMBERED_ALIAS;
        let (kind, changed_members, order) = if renumbered {
            (
                InstanceChangeKind::Change,
                vec!["instance_index".to_owned()],
                vec![ALIAS.to_owned(), OTHER.to_owned()],
            )
        } else {
            (
                InstanceChangeKind::Remove,
                Vec::new(),
                vec![OTHER.to_owned()],
            )
        };
        Ok(AppliedConfiguration {
            candidate: ReassembledCandidate {
                config_sha256: config_sha256.to_owned(),
                kind,
                instance: Some((ALIAS.to_owned(), self.id)),
                changed_members,
                manifest: manifest(both_named()),
                discovery_bound: BTreeSet::new(),
                added_binding: None,
            },
            host: RuntimeHostConfig::new(self.state_root.as_path(), b"runtime-host-test-salt")
                .with_instance_order(order)
                .with_policy_inputs(PolicyInputSnapshot::new(policy_facts(), policy_resources()))
                .with_config_manifest(manifest(both_named())),
            added: renumbered.then(|| AddedInstance::Registered(spec_of(ALIAS, self.id))),
            application_id: None,
        })
    }

    fn adopt(&self, _config_sha256: &str) -> bool {
        true
    }
}

impl InstanceRegistry for ChangedAlias {
    fn stage_instance(&self, _spec: InstanceSpec) -> RuntimeHostResult<StagedInstance> {
        unreachable!("this file adds nothing")
    }

    fn register_staged(&self, _staged: StagedInstance) -> RuntimeHostResult<()> {
        unreachable!("this file adds nothing")
    }

    fn discover_for_change(&self) -> Result<MumuDiscoveryReport, Box<InstanceDiscoveryFailure>> {
        unreachable!("this file adds nothing")
    }

    fn retire_registered(&self, _alias: &str, _instance_id: InstanceId) -> RuntimeHostResult<()> {
        Ok(())
    }

    fn stage_replacement(&self, spec: InstanceSpec) -> RuntimeHostResult<StagedInstance> {
        let port = FAKE_EMULATOR_ADB_PORT + 32;
        Ok(StagedInstance::for_test(
            spec.alias(),
            spec.instance_id(),
            ResolvedExecutionInstance::new(spec.instance_id(), format!("127.0.0.1:{port}"))
                .with_adb_endpoint(ResolvedAdbEndpoint::new("127.0.0.1", port, false)),
        ))
    }

    // The provider answers for the new registration from here on, as the daemon's one table does for the
    // host and the kernel alike: the host compares the two at every use of the application.
    fn replace_registered(&self, staged: StagedInstance) -> RuntimeHostResult<()> {
        *self.resolved.lock().expect("the fake's resolution") = staged.resolved().clone();
        self.displays.step(Step::Replaced);
        Ok(())
    }
}

/// A host of `ALIAS` and `OTHER`, both named, on one device's running emulator (`one_device`) or
/// each on its own, whose streams for the views are `displays`; it can remove `ALIAS`, and give it
/// another emulator.
fn host_of_two(
    root: &TempDir,
    clock: &Arc<ManualRuntimeClock>,
    displays: &FakeDisplays,
    log: &Arc<StreamLog>,
    one_device: bool,
) -> RuntimeHost {
    let scripted: Arc<dyn FakeDisplayStreams> = Arc::new(displays.clone());
    let entries = [ALIAS, OTHER].map(|alias| {
        let state = configured_state();
        *state.display_streams.lock().expect("fake display streams") = Some(Arc::clone(&scripted));
        (alias.to_owned(), instance_id(), state)
    });
    let (a, b) = (entries[0].1, entries[1].1);
    // As the fake resolves an instance no test says more of: `ALIAS`'s changes with its registration.
    let plain = |id: InstanceId| ResolvedExecutionInstance::new(id, "127.0.0.1:16384");
    let resolved = Arc::new(Mutex::new(plain(a)));
    let daemon = Arc::new(ChangedAlias {
        state_root: root.path().to_path_buf(),
        id: a,
        displays: displays.clone(),
        resolved: Arc::clone(&resolved),
    });
    let reporter: Arc<dyn RuntimeDaemonReporter> = Arc::clone(log) as _;
    let settings = config(root)
        .with_runtime_clock(clock.clone())
        .with_stuck_recovery(recovery_off(&[ALIAS, OTHER]))
        .with_instance_order(vec![ALIAS.to_owned(), OTHER.to_owned()])
        .with_config_manifest(manifest(both_named()))
        .with_daemon_reporter(reporter)
        .with_instance_reassembler(Arc::clone(&daemon) as Arc<dyn InstanceReassembler>);
    let settings = if one_device {
        let device = a.min(b);
        let group = "device.one".to_owned();
        settings
            .with_device_keys(BTreeMap::from([(a, device), (b, device)]))
            .with_device_group_names(BTreeMap::from([
                (ALIAS.to_owned(), group.clone()),
                (OTHER.to_owned(), group),
            ]))
    } else {
        settings
    };
    let table: Arc<dyn InstanceRegistry> = daemon;
    let provider: Arc<dyn ExecutionBackendProvider> = Arc::new(
        FakeProvider::from_entries(entries)
            .with_resolved_override(resolved)
            .with_resolved_for(OTHER, plain(b)),
    );
    let host = RuntimeHost::start_with_provider(settings, move |startup| {
        startup.offer_instance_registry(table);
        Ok(provider)
    })
    .expect("the host of two applications");
    for alias in [ALIAS, OTHER] {
        host.set_emulator_for_test(
            alias,
            Some(ResolvedInstanceEndpoint::Bound(endpoint())),
            EmulatorRunningState::Unknown,
        )
        .expect("the application on its emulator");
    }
    host
}

struct Managed {
    root: TempDir,
    clock: Arc<ManualRuntimeClock>,
    state: Arc<FakeState>,
    displays: FakeDisplays,
    log: Arc<StreamLog>,
    host: RuntimeHost,
    ids: IdentifierIssuer,
    console: ConnectionId,
}

impl Managed {
    fn start(console: u64, stream: Value) -> Self {
        Self::start_on(console, stream, false)
    }

    fn start_on(console: u64, stream: Value, phone: bool) -> Self {
        Self::start_as(console, phone, |settings| {
            settings.with_config_manifest(manifest(stream))
        })
    }

    /// The fake phone on a host whose file holds `control` as `live_view.control`, on the tests'
    /// settings (`config`) otherwise.
    fn start_controlled(console: u64, control: Value) -> Self {
        Self::start_as(console, true, |settings| {
            settings.with_config_manifest(section(json!({ "control": control })))
        })
    }

    /// A host on the tests' settings (`config`) as `arranged` changes them.
    fn start_as(
        console: u64,
        phone: bool,
        arranged: impl FnOnce(RuntimeHostConfig) -> RuntimeHostConfig,
    ) -> Self {
        Self::start_from(manual_clock(), console, phone, arranged)
    }

    /// [`Self::start_as`] on `clock`, whatever it shows as the Runtime starts.
    fn start_from(
        clock: Arc<ManualRuntimeClock>,
        console: u64,
        phone: bool,
        arranged: impl FnOnce(RuntimeHostConfig) -> RuntimeHostConfig,
    ) -> Self {
        let root = TempDir::new().expect("tempdir");
        let state = configured_state();
        let displays = FakeDisplays::default();
        let log = Arc::new(StreamLog::default());
        let host = host_as(
            arranged(config(&root)),
            &clock,
            Arc::clone(&state),
            &displays,
            &log,
            phone,
        );
        Self {
            root,
            clock,
            state,
            displays,
            log,
            host,
            ids: IdentifierIssuer::new().expect("identifier issuer"),
            console: connection(console),
        }
    }

    /// [`host_of_two`]'s; `state` is no device's.
    fn start_two(console: u64, one_device: bool) -> Self {
        let root = TempDir::new().expect("tempdir");
        let clock = manual_clock();
        let displays = FakeDisplays::default();
        let log = Arc::new(StreamLog::default());
        let host = host_of_two(&root, &clock, &displays, &log, one_device);
        Self {
            root,
            clock,
            state: configured_state(),
            displays,
            log,
            host,
            ids: IdentifierIssuer::new().expect("identifier issuer"),
            console: connection(console),
        }
    }

    fn open(&self) -> LiveViewOpened {
        self.open_on(ALIAS)
    }

    fn open_on(&self, alias: &str) -> LiveViewOpened {
        open_of(&self.host, &self.ids, self.console, alias, longest_lease())
    }

    fn window(&self, owner: ConnectionId) -> LiveViewOpened {
        let window = open_of(
            &self.host,
            &self.ids,
            owner,
            ALIAS,
            window_request(&self.host),
        );
        assert_eq!(window.source, LiveViewSource::Stream);
        assert_eq!(window.capture_backend, RuntimeCaptureBackend::Scrcpy);
        window
    }

    fn command(&self, view_id: u64, action: Control) -> RuntimeReceipt {
        let reply = send(
            &self.host,
            &self.ids,
            self.console,
            control(view_id, action),
        );
        if reply.state() == RuntimeReceiptState::Completed {
            assert!(
                reply.matches_live_view_control(view_id, &action),
                "{reply:?}"
            );
        }
        reply
    }

    fn claims(&self) -> (Option<ClaimKind>, Vec<ClaimKind>) {
        self.host.instance_claims_for_test(ALIAS).expect("claims")
    }

    /// `ALIAS` paused by a person and taken out of the running host ([`ChangedAlias`]).
    fn remove_alias(&self, connection: u64) {
        self.change_alias(connection, WITHOUT_ALIAS);
    }

    /// `ALIAS` paused by a person, then the file `config_sha256` applied ([`ChangedAlias`]).
    fn change_alias(&self, connection: u64, config_sha256: &str) {
        let paused = pause(&self.host, instance_scope(ALIAS), connection);
        assert_eq!(paused.state(), RuntimeReceiptState::Completed, "{paused:?}");
        let changed = send(
            &self.host,
            &self.ids,
            self.console,
            RuntimeOperation::ApplyInstanceChange {
                config_sha256: config_sha256.to_owned(),
                part: None,
                dry_run: false,
                with_paused_tasks: false,
                with_device: false,
                expected_binding: None,
                expected_group_binding: None,
            },
        );
        assert_eq!(
            changed.state(),
            RuntimeReceiptState::Completed,
            "{changed:?}"
        );
    }

    fn status(&self, view: &LiveViewOpened) -> LiveViewStatusEntry {
        status_of(&self.host, &self.ids, self.console, view.view_id)
    }

    fn close(&self, view: &LiveViewOpened) {
        let closed = send(
            &self.host,
            &self.ids,
            self.console,
            RuntimeOperation::CloseLiveView {
                view_id: view.view_id,
            },
        );
        assert_eq!(closed.state(), RuntimeReceiptState::Completed, "{closed:?}");
    }

    fn becomes(&self, wanted: DisplayStreamForTest) {
        self.becomes_on(ALIAS, wanted);
    }

    fn becomes_on(&self, alias: &str, wanted: DisplayStreamForTest) {
        assert!(
            self.host
                .display_stream_becomes_for_test(alias, wanted)
                .expect("the device's managed stream"),
            "the managed stream is {wanted:?}: {:?} {:?}",
            self.displays.steps(),
            self.log.codes()
        );
    }

    /// The writer of `view` is done with any serve it began before this ([`writer_served`]).
    fn served(&self, view: &LiveViewOpened) {
        writer_served(&self.clock, view.view_id);
    }

    /// `view` once its device's managed stream is open: `live`.
    fn live(&self, view: &LiveViewOpened) -> LiveViewStatusEntry {
        self.becomes(DisplayStreamForTest::Open);
        self.served(view);
        let status = self.status(view);
        assert_eq!(
            (status.state, status.pause, status.end),
            (LiveViewState::Live, None, None)
        );
        status
    }

    fn on_tap(&self) -> bool {
        self.host
            .frame_tap_subscribed_for_test(ALIAS)
            .expect("the application's tap point")
    }

    /// `alias` on an emulator the configuration addresses itself, last read as `state`.
    fn read_as(&self, alias: &str, state: EmulatorRunningState) {
        self.host
            .set_emulator_for_test(
                alias,
                Some(ResolvedInstanceEndpoint::Bound(endpoint())),
                state,
            )
            .expect("the application's emulator");
    }

    /// `ALIAS` on a running emulator the Runtime discovered, which it can stop and start; the
    /// device's session opens then as a Start's preparation asks.
    fn on_controlled_emulator(&self) {
        self.state.emulator_control.store(true, Ordering::Release);
        self.state.observed_open.store(true, Ordering::Release);
        let discovered = fake_discovered_instance(instance_id(), Some(FAKE_EMULATOR_ADB_PORT));
        self.host
            .set_emulator_for_test(ALIAS, discovered.adb_endpoint().cloned(), ON)
            .expect("the application's emulator");
    }

    /// `action` of `ALIAS`'s emulator, asked for on a connection of its own.
    fn control(&self, action: EmulatorInstanceAction, number: u64) -> RuntimeReceipt {
        send(
            &self.host,
            &self.ids,
            connection(number),
            RuntimeOperation::ControlEmulatorInstance {
                instance_alias: ALIAS.to_owned(),
                action,
            },
        )
    }

    /// `live_view.display_stream.<key>` set to `value` by an instruction.
    fn set(&self, key: &str, value: Value) {
        let set = send(
            &self.host,
            &self.ids,
            self.console,
            RuntimeOperation::ConfigureSettings {
                expected_version: None,
                changes: vec![ConfigSettingChange {
                    key: format!("live_view.display_stream.{key}"),
                    value: Some(value),
                }],
            },
        );
        assert_eq!(set.state(), RuntimeReceiptState::Completed, "{set:?}");
    }
}

/// The fake emulator's Stop waits until this is dropped, however the test ends.
struct HeldStop<'a>(&'a FakeState);

impl<'a> HeldStop<'a> {
    fn of(state: &'a FakeState) -> Self {
        state.block_emulator_stop.store(true, Ordering::Release);
        Self(state)
    }
}

impl Drop for HeldStop<'_> {
    fn drop(&mut self) {
        self.0.block_emulator_stop.store(false, Ordering::Release);
    }
}

/// `status` shows the words of an emulator that is off, its view not ended.
fn assert_off(status: &LiveViewStatusEntry) {
    assert_eq!(
        (status.state, status.pause, status.until_unix_ms, status.end),
        (
            LiveViewState::Paused,
            Some(LiveViewPause::BackendNotStreaming),
            None,
            None
        )
    );
}

/// `status` waits for a managed stream's next try at `until_unix_ms`, its view not ended.
fn assert_waits(status: &LiveViewStatusEntry, until_unix_ms: u64) {
    assert_eq!(
        (status.state, status.pause, status.until_unix_ms, status.end),
        (
            LiveViewState::Paused,
            Some(LiveViewPause::CaptureFailed),
            Some(until_unix_ms),
            None
        )
    );
}

#[test]
fn s6_h1_a_devices_views_share_one_stream_that_lingers_once_they_are_closed() {
    let managed = Managed::start(4_601, named());
    let first = managed.open();
    assert_eq!(first.source, LiveViewSource::Work, "no stream is open yet");
    let live = managed.live(&first);
    assert_eq!((live.frames_delivered, live.frames_dropped), (1, 0));
    assert!(!managed.on_tap(), "off the tap");
    let reader = reader_of(&first);
    let frame = latest_frame(&reader);
    assert_eq!(
        (frame.meta.source, frame.meta.source_seq),
        (FrameSource::Stream, Some(1))
    );
    assert_eq!(frame.meta.session_alias, None, "no session's stream");
    assert!(all_of(&frame, 10));
    assert_eq!(header_of(&reader).status.state, SurfaceState::Live);
    let asked = DisplayStreamSettings {
        video_bit_rate: 8_000_000,
        max_fps: 60,
    };
    assert_eq!(managed.displays.steps(), [Step::Opened(asked)]);

    // A second view of the device: the same stream, there as it opens.
    let second = managed.open();
    assert_eq!(second.source, LiveViewSource::Stream);
    managed.displays.stream().publish(FRAME, 11);
    managed.clock.advance(INTERVAL_AT_60);
    for view in [&first, &second] {
        assert_eq!(managed.status(view).state, LiveViewState::Live);
        assert!(all_of(&latest_frame(&reader_of(view)), 11));
    }
    assert_eq!(managed.displays.opens(), 1);

    // Both closed: within the linger another view uses it again, and it is not opened anew.
    managed.close(&first);
    managed.close(&second);
    managed.clock.advance(LINGER_MS - 1);
    let third = managed.open();
    assert_eq!(third.source, LiveViewSource::Stream);
    assert_eq!(managed.status(&third).state, LiveViewState::Live);
    managed.close(&third);
    managed.clock.advance(LINGER_MS);
    managed.becomes(DisplayStreamForTest::Closed);
    assert_eq!(
        managed.displays.steps(),
        [Step::Opened(asked), Step::Closed]
    );

    let lines = managed.log.lines();
    assert_eq!(
        managed.log.codes(),
        ["live_view_stream_opened", "live_view_stream_closed"]
    );
    assert_eq!(
        values(&lines[0]),
        json!({
            "alias": ALIAS,
            "elapsed_ms": 0,
            "frame_width": FRAME.0,
            "frame_height": FRAME.1,
        })
    );
    assert_eq!(
        values(&lines[1]),
        json!({"alias": ALIAS, "elapsed_ms": INTERVAL_AT_60 + 2 * LINGER_MS - 1})
    );
    managed.host.close().expect("close host");
}

#[test]
fn s6_h2_the_shipped_defaults_open_no_stream() {
    let managed = Managed::start(4_602, json!({}));
    let view = managed.open();
    let status = managed.status(&view);
    assert_eq!(
        (status.state, status.pause),
        (
            LiveViewState::Paused,
            Some(LiveViewPause::BackendNotStreaming)
        )
    );
    assert!(
        managed
            .host
            .display_stream_untouched_for_test(ALIAS)
            .expect("the device's managed stream")
    );
    assert!(managed.displays.steps().is_empty());
    assert!(managed.log.lines().is_empty());
    managed.close(&view);

    // Two windows ask for one stream without naming the emulator in the settings. The second
    // survives the first's close; its own disconnect releases the stream without a clock tick.
    let first = managed.window(managed.console);
    managed.live(&first);
    let other = connection(4_645);
    let second = managed.window(other);
    let reader = reader_of(&second);
    let status = || status_of(&managed.host, &managed.ids, other, second.view_id);
    assert_eq!(status().state, LiveViewState::Live);
    managed.close(&first);
    managed.displays.stream().publish(FRAME, 11);
    managed.clock.advance(INTERVAL_AT_60);
    managed.served(&second);
    assert_eq!(status().state, LiveViewState::Live);
    let frame = latest_frame(&reader);
    assert_eq!(frame.meta.source, FrameSource::Stream);
    assert!(all_of(&frame, 11));
    managed
        .host
        .end_connection_for_test(other)
        .expect("disconnect");
    managed.becomes(DisplayStreamForTest::Closed);
    assert_eq!(
        ended_header_of(&reader).status.state,
        SurfaceState::Ended {
            end: EndWord::ConnectionClosed
        }
    );
    assert_eq!(
        (managed.displays.opens(), managed.displays.closes()),
        (1, 1)
    );

    // A phone's serial changes under the same alias and id. The new phone needs a new window.
    let bind = |serial| {
        managed
            .host
            .set_emulator_for_test(
                ALIAS,
                Some(ResolvedInstanceEndpoint::Bound(
                    ResolvedAdbEndpoint::new("127.0.0.1", 0, true)
                        .with_handset(bound(ALIAS, serial)),
                )),
                EmulatorRunningState::Unknown,
            )
            .expect("the bound phone");
    };
    bind("TESTSERIALWINDOW1");
    let phone = managed.window(managed.console);
    managed.live(&phone);
    assert!(all_of(&latest_frame(&reader_of(&phone)), 20));
    bind("TESTSERIALWINDOW2");
    assert_eq!(
        managed.status(&phone).end,
        Some(LiveViewEnd::InstanceRemoved)
    );
    managed.becomes(DisplayStreamForTest::Closed);
    let next = managed.window(managed.console);
    managed.live(&next);
    let reader = reader_of(&next);
    assert!(all_of(&latest_frame(&reader), 30));
    managed.clock.advance(longest_lease().ttl_ms);
    assert_eq!(
        ended_header_of(&reader).status.state,
        SurfaceState::Ended {
            end: EndWord::Expired
        }
    );
    managed.becomes(DisplayStreamForTest::Closed);
    assert_eq!(
        (managed.displays.opens(), managed.displays.closes()),
        (3, 3)
    );
    managed.host.close().expect("close host");

    // An actual UI connection, including its channel gate. A person's earlier pause is not
    // a window's to lift. The two dimensions round differently on this scaled surface.
    let managed = Managed::start_on(4_660, json!({}), true);
    let host = &managed.host;
    *managed
        .state
        .physical_task_extent
        .lock()
        .expect("phone size") = Some((803, 481));
    let paused = pause(host, instance_scope(ALIAS), 4_661);
    assert_eq!(paused.state(), RuntimeReceiptState::Completed, "{paused:?}");
    let before = host.scheduling_pauses_for_test().expect("old pause");
    assert!(before.1.contains_key(ALIAS));
    let mut ui = TestClient::connect(host);
    ui.set_receipt_read_timeout();
    let mut send_ui = |operation| ui.send(&request_of(&managed.ids, operation));
    let bound = send_ui(RuntimeOperation::BindChannel {
        channel: RuntimeChannel::Ui,
        via: None,
        initiator: None,
    });
    assert_eq!(bound.state(), RuntimeReceiptState::Completed, "{bound:?}");
    let opened = send_ui(RuntimeOperation::OpenLiveView {
        instance_alias: ALIAS.to_owned(),
        request: LiveViewRequest {
            edge: LiveViewEdge::Scaled { max_edge: 320 },
            ..window_request(host)
        },
    });
    let Some(RuntimeResult::LiveViewOpened { opened }) = opened.result() else {
        panic!("UI window: {opened:?}");
    };
    let view_id = opened.view_id;
    let reader = reader_of(opened);
    managed.live(opened);
    assert_eq!(latest_frame(&reader).meta.source, FrameSource::Stream);
    let mut ask = |action| {
        let reply = send_ui(control(view_id, action));
        if reply.state() == RuntimeReceiptState::Completed {
            assert!(
                reply.matches_live_view_control(view_id, &action),
                "{reply:?}"
            );
        }
        reply
    };
    let takeover = ask(Control::TakeOver {});
    let control_id = held(&takeover);
    assert_eq!(control_id, takeover.request_id());
    assert_eq!(managed.claims(), (Some(ClaimKind::ClientLease), vec![]));
    managed.becomes(DisplayStreamForTest::Closed);
    for gesture in [
        Gesture::Tap { x: 319, y: 191 },
        Gesture::LongTap {
            x: 1,
            y: 1,
            duration_ms: 350,
        },
        Gesture::Swipe {
            from_x: 0,
            from_y: 0,
            to_x: 160,
            to_y: 96,
            duration_ms: 400,
        },
    ] {
        let refreshed = ask(Control::Refresh { control_id });
        let basis = answer(&refreshed);
        let Answer::Refreshed {
            frame_id,
            frame_seq,
            geometry_seq,
            ..
        } = basis
        else {
            panic!("the authoritative frame: {basis:?}");
        };
        managed.clock.advance(INTERVAL_AT_60);
        managed.served(opened);
        assert_eq!(managed.status(opened).state, LiveViewState::FollowingWork);
        let image = latest_frame(&reader);
        assert_eq!(
            (image.frame_seq, image.geometry_seq),
            (frame_seq, geometry_seq)
        );
        assert_eq!(image.meta.source, FrameSource::Work);
        assert_eq!(image.meta.frame_id, Some(frame_id));
        assert_eq!(image.meta.session_alias.as_deref(), Some(ALIAS));
        assert_eq!((image.meta.run_id, image.meta.source_seq), (None, None));
        assert_eq!(
            (image.meta.image.width(), image.meta.image.height()),
            (320, 192)
        );
        let captured = of_request(host, refreshed.request_id());
        let capture = captured
            .iter()
            .find(|record| record.event_type() == EventType::CaptureCompleted)
            .expect("the authorized capture");
        assert_eq!(capture.links().frame_id(), Some(&frame_id));
        assert!(capture.links().lease_id().is_some());

        let action = on_frame(basis, gesture);
        let input = ask(action);
        let Some(RuntimeResult::InputCommitted { action_id }) = input.result() else {
            panic!("a committed gesture: {input:?}");
        };
        let records = of_request(host, input.request_id());
        let writes = records
            .iter()
            .filter(|record| matches!(record.payload(), EventPayload::Input(_)))
            .collect::<Vec<_>>();
        let [intent, committed] = writes.as_slice() else {
            panic!("one intent and one outcome: {writes:?}");
        };
        let EventPayload::Input(InputPayload::Intent(intent_data)) = intent.payload() else {
            panic!("the intent: {intent:?}");
        };
        assert_eq!(
            intent_data.provenance().expect("gesture").before_frame_id,
            Some(frame_id)
        );
        assert_eq!(intent.links().lease_id(), capture.links().lease_id());
        assert_eq!(intent.links().action_id(), Some(action_id));
        assert_eq!(committed.links().action_id(), Some(action_id));
        assert_eq!(committed.event_type(), EventType::InputCommitted);
        assert_eq!(
            input.terminal().expect("input terminal").sequence,
            committed.sequence()
        );
        assert_refused(&ask(action), "live_view_control_frame_stale");
    }
    assert_eq!(
        managed
            .state
            .input_actions
            .lock()
            .expect("gestures")
            .as_slice(),
        [
            InputAction::Tap { x: 800, y: 478 },
            InputAction::LongTap {
                x: 2,
                y: 2,
                duration_ms: 350
            },
            InputAction::Swipe {
                x1: 0,
                y1: 0,
                x2: 401,
                y2: 240,
                duration_ms: 400
            },
        ]
    );
    assert_eq!(
        answer(&ask(Control::Release { control_id })),
        Answer::Released {
            view_id,
            control_id
        }
    );
    assert_eq!(managed.claims(), (None, vec![]));
    assert_eq!(host.scheduling_pauses_for_test().expect("pause"), before);
    assert_refused(
        &ask(Control::Refresh { control_id }),
        "live_view_control_invalid",
    );
    managed.clock.advance(INTERVAL_AT_60);
    managed.live(opened);
    let video = latest_frame(&reader);
    assert_eq!(video.meta.source, FrameSource::Stream);
    assert_eq!(video.meta.frame_id, None);

    // Handing back the window uses a single close, without reviving video through release.
    held(&ask(Control::TakeOver {}));
    managed.becomes(DisplayStreamForTest::Closed);
    let opens = managed.displays.opens();
    let closed = send_ui(RuntimeOperation::CloseLiveView { view_id });
    assert_eq!(closed.state(), RuntimeReceiptState::Completed, "{closed:?}");
    assert_eq!(managed.claims(), (None, vec![]));
    assert_eq!(managed.displays.opens(), opens);
    assert_eq!(host.scheduling_pauses_for_test().expect("pause"), before);
    assert_eq!(
        ended_header_of(&reader).status.state,
        SurfaceState::Ended {
            end: EndWord::Closed
        }
    );

    // The owner disconnects after admission, while the worker is still opening the touch
    // backend. Half-close only the request direction so the actual refusal can be read.
    host.close_session_for_test(ALIAS)
        .expect("fresh touch open");
    let opened = send_ui(RuntimeOperation::OpenLiveView {
        instance_alias: ALIAS.to_owned(),
        request: window_request(host),
    });
    let Some(RuntimeResult::LiveViewOpened { opened }) = opened.result() else {
        panic!("UI window: {opened:?}");
    };
    let view_id = opened.view_id;
    let control_id = held(&send_ui(control(view_id, Control::TakeOver {})));
    let basis = answer(&send_ui(control(view_id, Control::Refresh { control_id })));
    let target = on_frame(basis, Gesture::Tap { x: 1, y: 1 });
    let input = request_of(&managed.ids, control(view_id, target));
    let attempts = || {
        managed
            .state
            .input_actions
            .lock()
            .expect("gesture attempts")
            .len()
    };
    let previous = attempts();
    let (entered, in_open) = mpsc::channel();
    let (release, go_on) = mpsc::channel();
    *managed.state.open_hold.lock().expect("hold open") = Some((entered, go_on));
    write_frame(&mut ui.stream, &input, DEFAULT_RUNTIME_MAX_FRAME_BYTES)
        .expect("one gesture request");
    in_open.recv_timeout(GATE_WAIT).expect("inside touch open");
    ui.stream
        .shutdown(std::net::Shutdown::Write)
        .expect("send EOF");
    wait_until_or(
        "the control connection to see EOF before pressing",
        || host.control_peer_eof_for_test(view_id).expect("peer state"),
        || format!("window {view_id}, claims: {:?}", managed.claims()),
    );
    release.send(()).expect("finish touch open");
    let FrameRead::Data(bytes) =
        read_frame(&mut ui.stream, DEFAULT_RUNTIME_MAX_FRAME_BYTES).expect("the refusal frame")
    else {
        panic!("missing refusal after write EOF");
    };
    let denied: RuntimeReceipt = serde_json::from_slice(&bytes).expect("the refusal");
    denied.validate().expect("a valid refusal");
    assert_eq!(denied.request_id(), input.request_id());
    assert_refused(&denied, "live_view_control_invalid");
    failed_press(host, &denied, EffectDisposition::NotPerformed);
    assert_eq!(attempts(), previous);
    assert_eq!(managed.claims(), (None, vec![]));
    assert_eq!(host.scheduling_pauses_for_test().expect("pause"), before);
    drop(ui);
    managed.host.close().expect("close host");

    // A first-start pause prevented preparation, on this application or on a sibling sharing
    // the phone. The window must not lift the pause, nor turn its own proof into an automatic
    // preparation. A failed self-check is different from one omitted solely for the pause.
    for grouped in [false, true] {
        use super::gate_398_rd1b::last_availability;
        use super::gate_398_rd2::instance_facts;
        use super::instance_workers::{all_events, phases};
        use actingcommand_contract::RuntimeLifecyclePhase;

        let root = TempDir::new().expect("tempdir");
        let clock = manual_clock();
        let aliases: &[&str] = if grouped {
            &[POLICY_INSTANCE_ALIAS, POLICY_INSTANCE_ALIAS_B]
        } else {
            &[POLICY_INSTANCE_ALIAS]
        };
        let target = aliases[0];
        let paused = *aliases.last().expect("a paused application");
        let members = aliases
            .iter()
            .map(|&alias| (alias, (instance_id(), configured_state())))
            .collect::<BTreeMap<_, _>>();
        let (paused_id, skipped) = &members[paused];
        let mut settings = config(&root)
            .with_runtime_clock(clock.clone())
            .with_stuck_recovery(recovery_off(aliases))
            .with_start_paused(BTreeSet::from([*paused_id]));
        if grouped {
            let key = members[target].0.min(members[paused].0);
            settings = settings
                .with_policy_inputs(PolicyInputSnapshot::new(
                    pending_policy_facts(),
                    pending_policy_resources(),
                ))
                .with_device_keys(members.values().map(|(id, _)| (*id, key)).collect())
                .with_device_group_names(
                    aliases
                        .iter()
                        .map(|alias| (alias.to_string(), "phone.one".to_owned()))
                        .collect(),
                );
        }
        let handset = Arc::new(FakeHandset::default());
        let mut provider = FakeProvider::from_entries(
            members
                .iter()
                .map(|(&alias, (id, state))| (alias.to_owned(), *id, Arc::clone(state))),
        )
        .with_link_watch(Arc::new(FakeLinkWatches::default()));
        for (&alias, (id, state)) in &members {
            let package = if alias == target {
                "neutral.a"
            } else {
                "neutral.b"
            };
            *state.application_id.lock().expect("application") = Some(package.to_owned());
            provider = provider
                .with_resolved_for(alias, phone_registration(alias, *id, state, &clock))
                .with_handset(alias, Arc::clone(&handset));
        }
        *members[target].1.display_streams.lock().expect("video") =
            Some(Arc::new(FakeDisplays::default()));
        let host = RuntimeHost::start(settings, Arc::new(provider)).expect("paused phone");
        let prior = host.scheduling_pauses_for_test().expect("original pause");
        assert_eq!(
            prior.1[paused].stage,
            actingcommand_contract::InstancePauseStage::Released
        );
        assert_eq!(
            prior.1[paused].pause_reason.as_str(),
            actingcommand_contract::INSTANCE_ADDED_PAUSE_REASON
        );
        let ids = IdentifierIssuer::new().expect("issuer");
        let owner = connection(4_673);
        let window = open_of(
            &host,
            &ids,
            owner,
            target,
            LiveViewRequest {
                window_for: Some(members[target].0),
                ..longest_lease()
            },
        );
        let call = |action| {
            send(
                &host,
                &ids,
                owner,
                RuntimeOperation::LiveViewControl {
                    instance_alias: target.to_owned(),
                    view_id: window.view_id,
                    action,
                },
            )
        };
        let take = || call(Control::TakeOver {});
        assert_refused(&take(), "live_view_control_unavailable");
        host.device_link_event_for_test(
            actingcommand_execution_kernel::DeviceLinkWatchEvent::Links(
                aliases
                    .iter()
                    .map(|alias| (alias.to_string(), DeviceLinkState::Device))
                    .collect(),
            ),
        )
        .expect("the phone is listed");
        clock.advance(2_999);
        assert_refused(&take(), "live_view_control_unavailable");
        clock.advance(1);
        host.device_link_tick_for_test().expect("settled");
        assert!(
            host.device_link_waits_out_a_pause_for_test(*paused_id)
                .expect("restore held")
        );
        assert_eq!(skipped.open_count.load(Ordering::Acquire), 0);
        assert_eq!(skipped.capture_open_count.load(Ordering::Acquire), 0);
        let unprepared = || {
            assert_eq!(
                last_availability(&all_events(&host), paused),
                (false, "backend_selfcheck:unchecked".to_owned())
            );
            assert!(
                !instance_facts(&host, *paused_id)
                    .iter()
                    .any(|fact| fact.key.starts_with("backend.selfcheck."))
            );
        };
        unprepared();
        let control_id = held(&take());
        let refresh = call(Control::Refresh { control_id });
        let action = on_frame(answer(&refresh), Gesture::Tap { x: 1, y: 1 });
        let input = call(action);
        assert!(
            input.matches_live_view_control(window.view_id, &action),
            "{input:?}"
        );
        for reply in [&refresh, &input] {
            let events = of_request(&host, reply.request_id());
            assert!(
                phases(&events)
                    .iter()
                    .any(|(_, phase)| matches!(phase, RuntimeLifecyclePhase::BackendOpenObserved)),
                "the window's own open: {events:?}"
            );
        }
        assert!(matches!(
            answer(&call(Control::Release { control_id })),
            Answer::Released { .. }
        ));
        // A control on the video opens the touch afresh in the same way. The session the one before
        // left is closed first, where the phone has one application alone and keeps it.
        let touch = &members[target].1;
        let used =
            || [&touch.open_count, &touch.close_count].map(|count| count.load(Ordering::Acquire));
        let [opens, closes] = used();
        let control_id = held(&call(Control::TakeOverVideo {}));
        assert_eq!(used(), [opens + 1, closes + usize::from(!grouped)]);
        assert!(matches!(
            answer(&call(Control::Release { control_id })),
            Answer::Released { .. }
        ));
        assert_eq!(host.scheduling_pauses_for_test().expect("pause"), prior);
        unprepared();
        assert!(
            host.device_link_waits_out_a_pause_for_test(*paused_id)
                .expect("still held")
        );
        if grouped {
            assert_eq!(skipped.open_count.load(Ordering::Acquire), 0);
            assert_eq!(skipped.capture_open_count.load(Ordering::Acquire), 0);
        }

        let check = || {
            let checked = send(
                &host,
                &ids,
                connection(4_674),
                RuntimeOperation::SelfCheckInstance {
                    instance_alias: paused.to_owned(),
                    accept_name: None,
                },
            );
            let Some(RuntimeResult::InstanceSelfChecked { selfcheck, .. }) = checked.result()
            else {
                panic!("the paused member's self-check: {checked:?}");
            };
            selfcheck.clone()
        };
        host.close_session_for_test(paused)
            .expect("fresh self-check");
        *skipped.capture_open_error.lock().expect("capture open") = Some(
            DeviceError::fatal("fixture capture backend does not open").with_resource_summary(
                actingcommand_device::DeviceResourceQuiescence::Confirmed,
                1,
            ),
        );
        let failed = check();
        assert!(
            !failed.capture.ok && failed.failure_code.is_some(),
            "{failed:?}"
        );
        assert_refused(&take(), "live_view_control_unavailable");
        *skipped.capture_open_error.lock().expect("capture open") = None;
        let passed = check();
        assert!(
            passed.capture.ok && passed.touch.ok && passed.failure_code.is_none(),
            "{passed:?}"
        );
        let control_id = held(&take());
        assert!(matches!(
            answer(&call(Control::Refresh { control_id })),
            Answer::Refreshed { .. }
        ));
        assert!(matches!(
            answer(&call(Control::Release { control_id })),
            Answer::Released { .. }
        ));
        assert_eq!(host.scheduling_pauses_for_test().expect("pause"), prior);
        assert_eq!(
            host.instance_claims_for_test(target).expect("unclaimed"),
            (None, vec![])
        );
        host.close().expect("close host");
    }
}

#[test]
fn s6_h3_no_stream_is_opened_for_what_may_have_none_and_the_view_shows_s2s_words() {
    type Arranged = fn(&Managed);
    fn at(managed: &Managed, endpoint: ResolvedAdbEndpoint, state: EmulatorRunningState) {
        managed
            .host
            .set_emulator_for_test(
                ALIAS,
                Some(ResolvedInstanceEndpoint::Bound(endpoint)),
                state,
            )
            .expect("the application's device");
    }
    let cases: [(&str, Value, Arranged, LiveViewPause); 7] = [
        (
            "not named",
            json!({"instances": ["node.other"]}),
            |_| {},
            LiveViewPause::BackendNotStreaming,
        ),
        (
            "a handset, though named",
            named(),
            |managed| {
                at(
                    managed,
                    endpoint().with_handset(HandsetEndpoint::Unbound),
                    ON,
                );
            },
            LiveViewPause::BackendNotStreaming,
        ),
        (
            "the level of no frames",
            named(),
            |managed| {
                defer_dispatch(&managed.host);
            },
            LiveViewPause::HostBusy,
        ),
        (
            "fenced",
            named(),
            |managed| {
                managed
                    .host
                    .fence_instance_awaiting_person_for_test(
                        ALIAS,
                        actingcommand_contract::codes::SharedCode::CaptureBackendOperationFailed
                            .code(),
                    )
                    .expect("the application is fenced");
            },
            LiveViewPause::InstanceFenced,
        ),
        (
            "lent",
            named(),
            |managed| {
                managed
                    .host
                    .lend_instance_for_test(ALIAS, true)
                    .expect("the device is lent");
            },
            LiveViewPause::DeviceLent,
        ),
        (
            "an emulator that is off",
            named(),
            |managed| at(managed, endpoint(), OFF),
            LiveViewPause::BackendNotStreaming,
        ),
        (
            "a discovered emulator without a reading",
            named(),
            |managed| {
                at(
                    managed,
                    endpoint().with_discovered_binding(
                        actingcommand_execution_kernel::DiscoveredInstanceBinding::new(
                            FAKE_EMULATOR_INDEX,
                            "fixture",
                            "1.0.0",
                            "C:/fixture/MuMuManager.exe",
                        ),
                    ),
                    EmulatorRunningState::Unknown,
                );
            },
            LiveViewPause::BackendNotStreaming,
        ),
    ];
    for (number, (case, stream, arrange, pause)) in (4_610_u64..).zip(cases) {
        let managed = Managed::start(number, stream);
        arrange(&managed);
        let view = managed.open();
        let status = managed.status(&view);
        assert_eq!(
            (status.state, status.pause, status.until_unix_ms),
            (LiveViewState::Paused, Some(pause), None),
            "{case}"
        );
        assert!(
            managed
                .host
                .display_stream_untouched_for_test(ALIAS)
                .expect("the device's managed stream"),
            "{case}"
        );
        assert!(managed.displays.steps().is_empty(), "{case}");
        managed
            .host
            .lend_instance_for_test(ALIAS, false)
            .expect("the device is back");
        managed.host.close().expect("close host");
    }

    let managed = Managed::start(4_646, json!({}));
    let refused = |request, code| {
        let answer = send(
            &managed.host,
            &managed.ids,
            managed.console,
            RuntimeOperation::OpenLiveView {
                instance_alias: ALIAS.to_owned(),
                request,
            },
        );
        assert_refused(&answer, code);
    };
    let request = window_request(&managed.host);
    refused(
        LiveViewRequest {
            window_for: Some(instance_id()),
            ..request
        },
        "instance_unknown",
    );
    for (target, state) in [
        (endpoint(), OFF),
        (endpoint().with_handset(HandsetEndpoint::Unbound), ON),
        (endpoint().with_handset(bound_ios()), ON),
    ] {
        at(&managed, target, state);
        refused(request, "live_view_unsupported");
    }
    assert!(managed.displays.steps().is_empty());
    assert!(!managed.on_tap());
    managed.read_as(ALIAS, ON);
    let preview = managed.open();
    for takeover in [Control::TakeOver {}, Control::TakeOverVideo {}] {
        assert_refused(
            &managed.command(preview.view_id, takeover),
            "live_view_control_invalid",
        );
    }
    managed.close(&preview);
    let window = managed.window(managed.console);
    for takeover in [Control::TakeOver {}, Control::TakeOverVideo {}] {
        assert_refused(
            &managed.command(window.view_id, takeover),
            "live_view_control_unsupported",
        );
    }
    assert_eq!(managed.claims(), (None, vec![]));
    managed.host.close().expect("close host");

    // A gesture is not instantaneous. It must fit what is left of the window and of the grant,
    // both as it is asked for and once its touch is open: where the open spends the time, the
    // frame and the grant are still current, with just one millisecond left. Half of the grant is
    // left at the last refresh, so neither the refresh nor the gesture renews it; a picture is current
    // here for that long, and the console keeps the window, whose own end is never further away than
    // that, while the touch opens.
    let plan = InputBridgeGesture::Tap { at: (1, 1) }.planned().0;
    let hold_ms = u64::try_from(plan.as_millis()).expect("tap duration");
    let half = GRANT_MS / 2;
    let window_ms = longest_lease().ttl_ms;
    let tap = Gesture::Tap { x: 1, y: 1 };
    let as_long_as_the_window = Gesture::LongTap {
        x: 1,
        y: 1,
        duration_ms: window_ms,
    };
    for (ttl_ms, before_ms, open_ms, gesture) in [
        (2_000, 2_000 - 1, 0, tap),
        (2_000, 2_000 - hold_ms - 1, hold_ms, tap),
        (window_ms, 0, 0, as_long_as_the_window),
        (window_ms, half, half - 1, tap),
    ] {
        let managed = Managed::start_controlled(
            4_667,
            json!({"hold_ms": GRANT_MS, "picture_max_age_ms": half}),
        );
        let host = &managed.host;
        host.close_session_for_test(ALIAS)
            .expect("fresh touch open");
        let window = open_of(
            host,
            &managed.ids,
            managed.console,
            ALIAS,
            LiveViewRequest {
                ttl_ms,
                ..window_request(host)
            },
        );
        let call = |action| managed.command(window.view_id, action);
        let taken = call(Control::TakeOver {});
        let control_id = held(&taken);
        let Answer::Held {
            expires_at_unix_ms, ..
        } = answer(&taken)
        else {
            unreachable!();
        };
        assert_eq!(expires_at_unix_ms, POLICY_NOW_UNIX_MS + GRANT_MS);
        let kept = ttl_ms == window_ms;
        if kept {
            pass(&managed, window.view_id, before_ms);
        } else {
            managed.clock.advance(before_ms);
        }
        let ready = answer(&call(Control::Refresh { control_id }));
        let input = on_frame(ready, gesture);
        if open_ms > 0 {
            let denied = thread::scope(|scope| {
                let (entered, in_open) = mpsc::channel();
                let (release, go_on) = mpsc::channel();
                *managed.state.open_hold.lock().expect("hold open") = Some((entered, go_on));
                let press = scope.spawn(|| call(input));
                in_open.recv_timeout(GATE_WAIT).expect("inside touch open");
                managed.clock.advance(open_ms);
                if kept {
                    keep_view(&managed, window.view_id);
                }
                release.send(()).expect("finish touch open");
                press.join().expect("input request")
            });
            assert_refused(&denied, "live_view_control_lost");
            failed_press(host, &denied, EffectDisposition::NotPerformed);
            assert_eq!(managed.claims(), (None, vec![]));
        } else {
            let denied = call(input);
            assert_refused(&denied, "live_view_control_unavailable");
            assert!(
                !of_request(host, denied.request_id())
                    .iter()
                    .any(|record| record.event_type() == EventType::InputIntent)
            );
        }
        assert!(
            managed
                .state
                .input_actions
                .lock()
                .expect("writes")
                .is_empty()
        );
        managed.host.close().expect("close host");
    }

    // No command was made during the loss. A new device list alone cannot restore the key or
    // its old frame, even though the device's current link level is already back to 'device'.
    let managed = Managed::start_on(4_668, json!({}), true);
    let host = &managed.host;
    let paused = pause(host, instance_scope(ALIAS), 4_669);
    assert_eq!(paused.state(), RuntimeReceiptState::Completed, "{paused:?}");
    let prior = host.scheduling_pauses_for_test().expect("the pause");
    let window = managed.window(managed.console);
    let call = |action| managed.command(window.view_id, action);
    let control_id = held(&call(Control::TakeOver {}));
    let old = answer(&call(Control::Refresh { control_id }));
    phone_link(host, DeviceLinkState::Offline);
    phone_link(host, DeviceLinkState::Device);
    let refused = call(on_frame(old, Gesture::Tap { x: 1, y: 1 }));
    assert_refused(&refused, "live_view_control_invalid");
    assert_eq!(managed.claims(), (None, vec![]));
    assert_refused(&call(Control::TakeOver {}), "live_view_control_unavailable");
    assert_eq!(managed.claims(), (None, vec![]));
    assert!(
        managed
            .state
            .input_actions
            .lock()
            .expect("writes")
            .is_empty()
    );
    assert_eq!(host.scheduling_pauses_for_test().expect("pause"), prior);
    managed.host.close().expect("close host");

    // A paired emulator changes name under the same number and port while the window waits.
    // Its video was opened successfully; the first actual access on the grant must check again.
    let displays = FakeDisplays::default();
    let root = TempDir::new().expect("tempdir");
    let clock = manual_clock();
    let (state, host) = paired_emulator(&root, &clock, &displays);
    let ids = IdentifierIssuer::new().expect("issuer");
    let owner = connection(4_670);
    let running = || emulator_controller::running_state(FAKE_EMULATOR_ADB_PORT);
    // The first open has checked the running emulator, but its video has not arrived yet.
    // A preview joins so that taking control cannot cancel that open. The reply arrives
    // during control and belongs to the old viewing period, even on the same registration.
    displays.script().held = true;
    state.emulator.script_read(running());
    let waiting = open_of(&host, &ids, owner, ALIAS, window_request(&host));
    displays.wait_steps(|steps| steps.contains(&Step::Held));
    let observer = connection(4_671);
    let preview = open_of(&host, &ids, observer, ALIAS, longest_lease());
    let watching = || status_of(&host, &ids, observer, preview.view_id);
    assert_off(&watching());
    let command = |action| send(&host, &ids, owner, control(waiting.view_id, action));
    let control_id = held(&command(Control::TakeOver {}));
    displays.script().held = false;
    assert!(
        host.display_stream_becomes_for_test(ALIAS, DisplayStreamForTest::Open)
            .expect("the preview's stream")
    );
    writer_served(&clock, preview.view_id);
    assert_eq!(watching().state, LiveViewState::Live);
    state.emulator.script_read(crate::InstanceState {
        instance_name: None,
        ..running()
    });
    assert!(matches!(
        answer(&command(Control::Release { control_id })),
        Answer::Released { .. }
    ));
    let returned = || status_of(&host, &ids, owner, waiting.view_id);
    wait_until_or(
        "the returned window to check the shared stream afresh",
        || {
            let status = returned();
            status.end.is_some() || status.frames_delivered > 0
        },
        || format!("{:?}", returned()),
    );
    let ended = returned();
    assert_eq!(ended.end, Some(LiveViewEnd::StreamFailed), "{ended:?}");
    assert_eq!(ended.frames_delivered, 0);
    displays.stream().publish(FRAME, 45);
    clock.advance(INTERVAL_AT_60);
    writer_served(&clock, preview.view_id);
    assert_eq!(watching().state, LiveViewState::Live);
    assert!(all_of(&latest_frame(&reader_of(&preview)), 45));
    assert_eq!((displays.opens(), displays.closes()), (1, 0));
    host.end_connection_for_test(observer)
        .expect("close preview");
    clock.advance(LINGER_MS);
    assert!(
        host.display_stream_becomes_for_test(ALIAS, DisplayStreamForTest::Closed)
            .expect("the preview's linger")
    );

    // The next window gets a new stream and its own check.
    state.emulator.script_read(running());
    let window = open_of(&host, &ids, owner, ALIAS, window_request(&host));
    assert!(
        host.display_stream_becomes_for_test(ALIAS, DisplayStreamForTest::Open)
            .expect("open")
    );
    writer_served(&clock, window.view_id);
    assert_eq!(
        status_of(&host, &ids, owner, window.view_id).state,
        LiveViewState::Live
    );
    let task = host
        .request_host_claim_for_test(ALIAS, ClaimKind::DirectTaskRun)
        .expect("task");
    let command = |action| send(&host, &ids, owner, control(window.view_id, action));
    let Answer::Waiting { control_id, .. } = answer(&command(Control::TakeOver {})) else {
        panic!("the window waits for the task");
    };
    for _ in 0..2 {
        state.emulator.script_read(crate::InstanceState {
            instance_name: Some("another-emulator".to_owned()),
            ..running()
        });
    }
    host.release_host_claim_for_test(&task, task.granted.as_ref().expect("held task"))
        .expect("the task gives the key back");
    assert_eq!(held(&command(Control::Poll { control_id })), control_id);
    let captures = state.capture_count.load(Ordering::Acquire);
    let refused = command(Control::Refresh { control_id });
    assert_refused(&refused, "live_view_control_invalid");
    assert_eq!(state.capture_count.load(Ordering::Acquire), captures);
    assert!(
        !of_request(&host, refused.request_id()).iter().any(|event| {
            matches!(
                event.event_type(),
                EventType::CaptureRequested | EventType::InputIntent
            )
        })
    );
    assert_eq!(
        host.instance_claims_for_test(ALIAS).expect("unclaimed"),
        (None, vec![])
    );
    host.close().expect("close host");

    let managed = Managed::start_on(4_662, json!({}), true);
    let window = managed.window(managed.console);
    let call = |action| managed.command(window.view_id, action);
    let taken = call(Control::TakeOver {});
    let control_id = held(&taken);
    let other = connection(4_663);
    let peer = managed.window(other);
    let foreign = |id, action| send(&managed.host, &managed.ids, other, control(id, action));
    assert_refused(
        &foreign(peer.view_id, Control::TakeOver {}),
        "live_view_control_busy",
    );
    assert_refused(
        &foreign(window.view_id, Control::Release { control_id }),
        "live_view_control_invalid",
    );
    let refresh = || answer(&call(Control::Refresh { control_id }));
    let old = on_frame(refresh(), tap);
    let current = on_frame(refresh(), tap);
    assert_refused(&foreign(peer.view_id, current), "live_view_control_invalid");
    assert_refused(&call(old), "live_view_control_frame_stale");
    for geometry in [false, true] {
        let mut wrong = on_frame(refresh(), tap);
        if let Control::Input {
            frame_seq,
            geometry_seq,
            ..
        } = &mut wrong
        {
            if geometry {
                *geometry_seq += 1;
            } else {
                *frame_seq += 1;
            }
        }
        assert_refused(&call(wrong), "live_view_control_frame_stale");
    }
    assert_refused(
        &call(on_frame(refresh(), Gesture::Tap { x: FRAME.0, y: 0 })),
        "live_view_control_point_outside",
    );
    assert_refused(
        &call(on_frame(refresh(), Gesture::Back {})),
        "live_view_control_unsupported",
    );
    let aging = on_frame(refresh(), tap);
    managed.clock.advance(PICTURE_MS + 1);
    assert_refused(&call(aging), "live_view_control_frame_stale");
    // Renewing the view does not renew the device lease.
    let renewal = send(
        &managed.host,
        &managed.ids,
        managed.console,
        RuntimeOperation::RenewLiveView {
            view_id: window.view_id,
        },
    );
    assert_eq!(renewal.state(), RuntimeReceiptState::Completed);
    let Answer::Held {
        expires_at_unix_ms, ..
    } = answer(&taken)
    else {
        unreachable!();
    };
    let left_ms = expires_at_unix_ms - managed.clock.sample().expect("clock").unix_ms;
    pass(&managed, window.view_id, left_ms);
    assert_refused(
        &call(Control::Poll { control_id }),
        "live_view_control_expired",
    );
    assert_eq!(managed.claims(), (None, vec![]));

    // Replacing the phone does not let a valid-looking old reference reach the new target.
    let control_id = held(&call(Control::TakeOver {}));
    let frame = answer(&call(Control::Refresh { control_id }));
    at(
        &managed,
        endpoint().with_handset(bound(ALIAS, "TESTSERIALWINDOW3")),
        ON,
    );
    assert_refused(&call(on_frame(frame, tap)), "live_view_control_invalid");
    assert_eq!(
        managed.status(&window).end,
        Some(LiveViewEnd::InstanceRemoved)
    );
    assert!(
        managed
            .state
            .input_actions
            .lock()
            .expect("no gestures")
            .is_empty()
    );
    assert!(
        !managed
            .host
            .query_persisted_events_for_test(EventQuery::default())
            .expect("refused gestures")
            .iter()
            .any(|event| event.event_type() == EventType::InputIntent)
    );
    assert_eq!(managed.claims(), (None, vec![]));
    managed.host.close().expect("close host");
}

#[test]
fn s6_h4_an_open_that_fails_is_tried_again_at_its_time_and_not_before() {
    let managed = Managed::start(4_604, named());
    managed.displays.script().failing = 1;
    let view = managed.open();
    let reader = reader_of(&view);
    managed.becomes(DisplayStreamForTest::Failed);
    managed.served(&view);
    let next_try = POLICY_NOW_UNIX_MS + RETRY_MS;
    assert_waits(&managed.status(&view), next_try);
    assert!(managed.on_tap(), "a session's frames still reach the view");
    assert_eq!(
        header_of(&reader).status.state,
        SurfaceState::Paused {
            pause: PauseWord::CaptureFailed,
            until_unix_ms: Some(next_try)
        }
    );

    managed.clock.advance(RETRY_MS - 1);
    assert_waits(&managed.status(&view), next_try);
    // Another view that comes and goes meanwhile brings no try forward.
    let other = managed.open();
    assert_waits(&managed.status(&other), next_try);
    managed.close(&other);
    assert_eq!(managed.displays.steps(), [Step::Refused]);

    managed.clock.advance(1);
    managed.status(&view);
    let live = managed.live(&view);
    assert_eq!(live.frames_delivered, 1);
    assert!(!managed.on_tap());
    assert_eq!(managed.displays.steps().len(), 2);
    assert_eq!(managed.displays.opens(), 1);

    let lines = managed.log.lines();
    assert_eq!(
        managed.log.codes(),
        ["live_view_stream_failed", "live_view_stream_opened"]
    );
    assert_eq!(lines[0].category(), Category::Warning);
    assert_eq!(
        values(&lines[0]),
        json!({
            "alias": ALIAS,
            "failure_code": "scrcpy_server_start_failed",
            "stage": "capture_scrcpy_server_push",
            "retry_after_ms": RETRY_MS,
        })
    );
    managed.host.close().expect("close host");

    let managed = Managed::start(4_647, json!({"retry_ms": RETRY_MS}));
    managed.displays.script().failing = 1;
    let window = managed.window(managed.console);
    managed.becomes(DisplayStreamForTest::Failed);
    managed.served(&window);
    assert_waits(&managed.status(&window), next_try);
    assert!(!managed.on_tap());
    observe(&managed.host, &managed.ids, connection(4_648), ALIAS);
    let waiting = managed.status(&window);
    assert_waits(&waiting, next_try);
    assert_eq!(waiting.frames_delivered, 0);
    assert_eq!(managed.displays.steps(), [Step::Refused]);
    managed.host.close().expect("close host");
}

#[test]
fn s6_h5_a_stream_that_stops_by_itself_is_opened_again_and_the_view_goes_on() {
    let managed = Managed::start(4_605, named());
    let view = managed.open();
    let reader = reader_of(&view);
    managed.live(&view);
    managed.displays.stream().end();
    managed.served(&view);
    let next_try = POLICY_NOW_UNIX_MS + RETRY_MS;
    assert_waits(&managed.status(&view), next_try);
    assert!(managed.on_tap(), "back on the tap");
    managed.becomes(DisplayStreamForTest::Failed);
    assert_waits(&managed.status(&view), next_try);

    managed.clock.advance(RETRY_MS);
    managed.status(&view);
    let live = managed.live(&view);
    assert_eq!(live.frames_delivered, 2);
    let frame = latest_frame(&reader);
    assert_eq!(
        frame.meta.source_seq,
        Some(1),
        "the new stream's own number"
    );
    assert!(all_of(&frame, 20));
    assert!(matches!(
        managed.displays.steps().as_slice(),
        [Step::Opened(_), Step::Closed, Step::Opened(_)]
    ));
    assert_eq!(
        managed.log.codes(),
        [
            "live_view_stream_opened",
            "live_view_stream_failed",
            "live_view_stream_opened"
        ]
    );
    assert_eq!(
        values(&managed.log.lines()[1]),
        json!({
            "alias": ALIAS,
            "failure_code": "scrcpy_stream_ended",
            "retry_after_ms": RETRY_MS,
        })
    );
    managed.host.close().expect("close host");
}

#[test]
fn s6_h6_a_sessions_stream_comes_first_and_the_managed_one_is_closed_after_its_linger() {
    let managed = Managed::start(4_606, named());
    // An emulator last read as running, as one the Runtime discovered is.
    managed
        .host
        .set_emulator_for_test(ALIAS, Some(ResolvedInstanceEndpoint::Bound(endpoint())), ON)
        .expect("the application's emulator");
    let view = managed.open();
    let reader = reader_of(&view);
    managed.live(&view);

    // The application's session captures with a stream of its own from now on.
    let session = FakeStream::handed_by(&managed.state, FRAME, 70);
    managed.clock.advance(INTERVAL_AT_60);
    observe(&managed.host, &managed.ids, managed.console, ALIAS);
    managed.served(&view);
    let live = managed.status(&view);
    assert_eq!((live.state, live.pause), (LiveViewState::Live, None));
    let frame = latest_frame(&reader);
    assert_eq!(frame.meta.session_alias.as_deref(), Some(ALIAS));
    assert!(all_of(&frame, 70));

    managed.clock.advance(LINGER_MS);
    managed.becomes(DisplayStreamForTest::Closed);
    assert_eq!(managed.status(&view).state, LiveViewState::Live);
    let owner = connection(4_649);
    let window = managed.window(owner);
    assert_eq!(
        status_of(&managed.host, &managed.ids, owner, window.view_id).state,
        LiveViewState::Live
    );
    let borrowed = latest_frame(&reader_of(&window));
    assert_eq!(borrowed.meta.session_alias.as_deref(), Some(ALIAS));
    assert!(all_of(&borrowed, 70));
    managed
        .host
        .end_connection_for_test(owner)
        .expect("disconnect");
    assert!(!session.has_ended());
    session.publish(FRAME, 71);
    managed.clock.advance(INTERVAL_AT_60);
    managed.served(&view);
    assert_eq!(managed.status(&view).state, LiveViewState::Live);
    assert!(all_of(&latest_frame(&reader), 71));
    assert!(matches!(
        managed.displays.steps().as_slice(),
        [Step::Opened(_), Step::Closed]
    ));
    assert_eq!(
        managed.log.codes(),
        ["live_view_stream_opened", "live_view_stream_closed"]
    );
    managed.host.close().expect("close host");
}

#[test]
fn s6_h7_a_close_that_leaves_a_resource_is_a_warning_and_is_retried_before_the_next_open() {
    let managed = Managed::start(4_607, named());
    // The first close leaves one resource; the next open's retry leaves it still, the one after it
    // nothing.
    managed.displays.script().left = VecDeque::from([1, 1, 0]);
    let view = managed.open();
    managed.live(&view);
    managed.close(&view);
    managed.clock.advance(LINGER_MS);
    managed.becomes(DisplayStreamForTest::Closed);
    let lines = managed.log.lines();
    assert_eq!(
        managed.log.codes(),
        [
            "live_view_stream_opened",
            "live_view_stream_closed",
            "live_view_stream_unconfirmed"
        ]
    );
    assert_eq!(lines[2].category(), Category::Warning);
    assert_eq!(values(&lines[2]), json!({"alias": ALIAS, "count": 1}));
    // The application is not fenced: it is served as before.
    observe(&managed.host, &managed.ids, managed.console, ALIAS);

    let again = managed.open();
    managed.becomes(DisplayStreamForTest::Failed);
    managed.served(&again);
    let next_try = POLICY_NOW_UNIX_MS + LINGER_MS + RETRY_MS;
    assert_waits(&managed.status(&again), next_try);
    assert!(matches!(
        managed.displays.steps().as_slice(),
        [Step::Opened(_), Step::Closed, Step::Closed]
    ));
    managed.clock.advance(RETRY_MS);
    managed.status(&again);
    managed.live(&again);
    assert!(matches!(
        managed.displays.steps().as_slice(),
        [
            Step::Opened(_),
            Step::Closed,
            Step::Closed,
            Step::Closed,
            Step::Opened(_)
        ]
    ));
    assert_eq!(
        managed.log.codes()[3..],
        [
            "live_view_stream_failed",
            "live_view_stream_unconfirmed",
            "live_view_stream_opened"
        ]
    );
    assert_eq!(
        managed.log.lines()[3].value("failure_code"),
        Some(&json!("execution_resource_close_incomplete"))
    );
    managed.host.close().expect("close host");
}

#[test]
fn s6_h8_the_same_run_records_the_same_with_a_managed_stream_open_or_without() {
    let traced = |view_request| {
        let displays = FakeDisplays::default();
        let log = Arc::new(StreamLog::default());
        let trace = traced_run_in(
            configured_state(),
            view_request,
            &|root, clock, state| host_of(root, clock, state, &displays, &log, named(), false),
            &|host, clock, ids, console, view_id| {
                assert!(
                    host.display_stream_becomes_for_test(ALIAS, DisplayStreamForTest::Open)
                        .expect("the device's managed stream")
                );
                writer_served(clock, view_id);
                let live = status_of(host, ids, console, view_id);
                assert_eq!(live.state, LiveViewState::Live, "{live:?}");
                assert!(
                    !host
                        .frame_tap_subscribed_for_test(ALIAS)
                        .expect("the application's tap point"),
                    "the session copies nothing for the view"
                );
            },
        );
        (trace, displays.opens())
    };
    let (without, none) = traced(None);
    let (with, one) = traced(Some(|_| longest_lease()));
    let (window, on_demand) = traced(Some(window_request));
    assert_eq!((none, one, on_demand), (0, 1, 1));
    assert!(without.succeeded && with.succeeded && window.succeeded);
    assert_eq!(window.opened_source, Some(LiveViewSource::Stream));
    assert_same_run(&with, &without);
    assert_same_run(&window, &without);

    // The run's frames never reach the view: it shows the stream alone.
    let managed = Managed::start(4_608, named());
    let view = managed.open();
    let before = managed.live(&view);
    let (_, beside) = run_task(
        &managed.host,
        &managed.ids,
        &managed.root,
        managed.console,
        "beside",
    );
    assert!(succeeded(&beside), "{beside:?}");
    let after = managed.status(&view);
    assert!(!managed.on_tap());
    assert_eq!(
        (after.state, after.frames_delivered, after.frames_dropped),
        (LiveViewState::Live, before.frames_delivered, 0)
    );
    let frame = latest_frame(&reader_of(&view));
    assert_eq!(frame.meta.source, FrameSource::Stream);
    assert!(all_of(&frame, 10));
    managed.host.close().expect("close host");

    // As in live_run_a, hold the run in its first capture. Nothing has to race the scheduler.
    let managed = Managed::start_on(4_664, json!({}), true);
    let window = managed.window(managed.console);
    managed.live(&window);
    let call = |action| managed.command(window.view_id, action);
    let wait = || {
        let reply = call(Control::TakeOver {});
        let Answer::Waiting { control_id, .. } = answer(&reply) else {
            panic!("wait behind the run: {reply:?}");
        };
        assert_eq!(
            managed.claims(),
            (Some(ClaimKind::DirectTaskRun), vec![ClaimKind::ClientLease])
        );
        assert_eq!(managed.status(&window).state, LiveViewState::Live);
        assert_refused(
            &call(Control::Refresh { control_id }),
            "live_view_control_busy",
        );
        control_id
    };
    let (started, in_capture) = std::sync::mpsc::channel();
    let (resume, proceed) = std::sync::mpsc::channel();
    *managed.state.capture_hook.lock().expect("capture hook") = Some(Box::new(move || {
        started.send(()).expect("the run reached capture");
        proceed.recv_timeout(GATE_WAIT).expect("let the run finish");
    }));
    let control_id = thread::scope(|scope| {
        let run = scope.spawn(|| {
            run_task(
                &managed.host,
                &managed.ids,
                &managed.root,
                connection(4_665),
                "ahead",
            )
            .1
        });
        in_capture.recv_timeout(GATE_WAIT).expect("the run starts");
        let control_id = wait();
        assert!(matches!(
            answer(&call(Control::Release { control_id })),
            Answer::Released { .. }
        ));
        assert_eq!(managed.claims(), (Some(ClaimKind::DirectTaskRun), vec![]));
        let next = wait();
        assert_ne!(next, control_id);
        resume.send(()).expect("continue");
        let receipt = run.join().expect("the running task");
        assert!(succeeded(&receipt), "{receipt:?}");
        next
    });
    assert_eq!(held(&call(Control::Poll { control_id })), control_id);
    assert_eq!(managed.claims(), (Some(ClaimKind::ClientLease), vec![]));
    managed
        .host
        .end_connection_for_test(managed.console)
        .expect("disconnect");
    assert_eq!(managed.claims(), (None, vec![]));
    managed.host.close().expect("close host");
}

#[test]
fn s6_h9_the_shutdown_closes_the_stream_and_has_an_open_under_way_give_up() {
    // An open stream, its view still open.
    let managed = Managed::start(4_609, named());
    let view = managed.open();
    managed.live(&view);
    let (displays, log) = (managed.displays.clone(), Arc::clone(&managed.log));
    managed
        .host
        .close()
        .expect("the host closes with no keeper left");
    assert!(matches!(
        displays.steps().as_slice(),
        [Step::Opened(_), Step::Closed]
    ));
    assert_eq!(
        log.codes(),
        ["live_view_stream_opened", "live_view_stream_closed"]
    );

    // An open under way: the view's requests are answered meanwhile, with S2's word.
    let managed = Managed::start(4_619, named());
    managed.displays.script().held = true;
    let view = managed.open();
    managed
        .displays
        .wait_steps(|steps| steps.contains(&Step::Held));
    let opening = managed.status(&view);
    assert_eq!(
        (opening.state, opening.pause, opening.until_unix_ms),
        (
            LiveViewState::Paused,
            Some(LiveViewPause::BackendNotStreaming),
            None
        )
    );
    assert!(managed.on_tap());
    let (displays, log) = (managed.displays.clone(), Arc::clone(&managed.log));
    managed
        .host
        .close()
        .expect("the host closes with no keeper left");
    assert_eq!(displays.steps(), [Step::Held]);
    assert!(log.lines().is_empty(), "an open given up is no failure");

    // Closing only the window must cancel an open too, without waiting for host shutdown.
    let managed = Managed::start(4_650, json!({}));
    managed.displays.script().held = true;
    let window = managed.window(managed.console);
    managed
        .displays
        .wait_steps(|steps| steps.contains(&Step::Held));
    assert_off(&managed.status(&window));
    assert!(!managed.on_tap());
    managed.close(&window);
    managed.becomes(DisplayStreamForTest::Closed);
    assert_eq!(managed.displays.steps(), [Step::Held]);
    assert!(managed.log.lines().is_empty());
    managed.host.close().expect("close host");

    // The same error after contact and at an explicitly rejected Down has different effects.
    // A missing acknowledgement is not an invitation to send the gesture again either.
    for (problem, pressed_nothing) in [
        (AcipbProblem::OutcomeUnknown, false),
        (AcipbProblem::LayoutChanged, false),
        (AcipbProblem::LayoutChanged, true),
    ] {
        let managed = Managed::start_on(4_666, json!({}), true);
        let window = managed.window(managed.console);
        let call = |action| managed.command(window.view_id, action);
        let control_id = held(&call(Control::TakeOver {}));
        let ready = answer(&call(Control::Refresh { control_id }));
        let error = if pressed_nothing {
            DeviceError::transient("the first Down was refused").with_acipb_failure(
                AcipbFailure::of(problem, handset_label(ALIAS)).with_pressed_nothing(),
            )
        } else {
            acipb_failure(problem, ALIAS)
        };
        *managed.state.input_error_once.lock().expect("touch error") = Some(error);
        let failed = call(on_frame(ready, Gesture::Tap { x: 1, y: 1 }));
        if pressed_nothing {
            assert_refused(&failed, "live_view_control_frame_stale");
            let recorded = failed_press(&managed.host, &failed, EffectDisposition::NotPerformed);
            assert!(
                recorded.causes().iter().any(|link| {
                    link.outcome().code().as_str() == "capture_frame_stale"
                        && outcome_str(link.outcome(), "acipb_problem") == Some(problem.as_str())
                }),
                "{recorded:?}"
            );
            assert_eq!(held(&call(Control::Poll { control_id })), control_id);
            managed.close(&window);
        } else {
            assert_eq!(failed.state(), RuntimeReceiptState::Failed, "{failed:?}");
            let recorded = failed_press(&managed.host, &failed, EffectDisposition::Indeterminate);
            assert_eq!(
                outcome_str(&recorded, "acipb_problem"),
                Some(problem.as_str())
            );
        }
        assert_eq!(
            managed
                .state
                .input_actions
                .lock()
                .expect("writes")
                .iter()
                .filter(|input| matches!(input, InputAction::Tap { .. }))
                .count(),
            1,
            "a single attempt at the backend"
        );
        assert_eq!(managed.claims(), (None, vec![]));
        managed.host.close().expect("close host");
    }

    // A refused first open can prove the device never saw a press. The same failure word
    // without that evidence, or no reply, does not. Preserve the open's own code and cause.
    for (problem, proved, code) in [
        (AcipbProblem::WriterBusy, true, "device_in_use"),
        (AcipbProblem::InputUnavailable, true, "device_asleep"),
        (AcipbProblem::WriterBusy, false, "device_in_use"),
        (AcipbProblem::NoHello, false, "input_backend_open_failed"),
    ] {
        let managed = Managed::start_on(4_672, json!({}), true);
        managed
            .host
            .close_session_for_test(ALIAS)
            .expect("fresh session");
        let window = managed.window(managed.console);
        let call = |action| managed.command(window.view_id, action);
        let control_id = held(&call(Control::TakeOver {}));
        let frame = answer(&call(Control::Refresh { control_id }));
        let mut error = acipb_open_failure(problem, ALIAS);
        let effect = if proved {
            let refusal = error
                .acipb_failure()
                .expect("open")
                .clone()
                .with_open_refusal();
            error = error.with_acipb_failure(refusal);
            EffectDisposition::NotPerformed
        } else {
            EffectDisposition::Indeterminate
        };
        let attempts = managed.state.open_count.load(Ordering::Acquire);
        *managed.state.input_open_error.lock().expect("first open") = Some(error);
        let failed = call(on_frame(frame, Gesture::Tap { x: 1, y: 1 }));
        assert_eq!(failed.state(), RuntimeReceiptState::Failed, "{failed:?}");
        assert_eq!(failed.outcome().code().as_str(), code);
        let recorded = failed_press(&managed.host, &failed, effect);
        assert_eq!(recorded.code().as_str(), code);
        assert_eq!(
            outcome_str(&recorded, "acipb_problem"),
            Some(problem.as_str())
        );
        assert_eq!(
            managed.state.open_count.load(Ordering::Acquire),
            attempts + 1
        );
        assert!(
            managed
                .state
                .input_actions
                .lock()
                .expect("writes")
                .is_empty()
        );
        assert_eq!(managed.claims(), (None, vec![]));
        assert!(managed.host.fatal_error().expect("health").is_none());
        managed.host.close().expect("close host");
    }
}

#[test]
fn s6_h10_the_keys_set_by_an_instruction_hold_for_the_next_view() {
    let managed = Managed::start(4_620, json!({}));
    let before = managed.open();
    let change = |key: &str, value: Value| ConfigSettingChange {
        key: format!("live_view.display_stream.{key}"),
        value: Some(value),
    };
    let set = send(
        &managed.host,
        &managed.ids,
        managed.console,
        RuntimeOperation::ConfigureSettings {
            expected_version: None,
            changes: vec![
                change("instances", json!([ALIAS])),
                change("video_bit_rate", json!(4_000_000)),
                change("max_fps", json!(30)),
                change("retry_ms", json!(RETRY_MS)),
                change("linger_ms", json!(0)),
            ],
        },
    );
    assert_eq!(set.state(), RuntimeReceiptState::Completed, "{set:?}");
    // The view opened before keeps what it read: none.
    assert_eq!(
        managed.status(&before).pause,
        Some(LiveViewPause::BackendNotStreaming)
    );
    assert!(
        managed
            .host
            .display_stream_untouched_for_test(ALIAS)
            .expect("the device's managed stream")
    );

    let after = managed.open();
    managed.live(&after);
    assert_eq!(
        managed.displays.steps(),
        [Step::Opened(DisplayStreamSettings {
            video_bit_rate: 4_000_000,
            max_fps: 30,
        })]
    );
    assert_eq!(
        managed.status(&before).pause,
        Some(LiveViewPause::BackendNotStreaming),
        "its own settings still name none"
    );
    // No linger: closed once its one view is.
    managed.close(&after);
    managed.becomes(DisplayStreamForTest::Closed);
    managed.host.close().expect("close host");
}

#[test]
fn s6_h11_two_applications_of_a_device_share_its_one_stream() {
    let managed = Managed::start_two(4_621, true);
    let first = managed.open_on(ALIAS);
    managed.live(&first);
    let second = managed.open_on(OTHER);
    assert_eq!(second.source, LiveViewSource::Stream);
    assert_eq!(managed.status(&second).state, LiveViewState::Live);
    assert!(all_of(&latest_frame(&reader_of(&second)), 10));

    // Even after the first application's preview and then its window leave, the other
    // application's preview keeps the stream past the linger.
    managed.close(&first);
    let early = connection(4_653);
    let short = managed.window(early);
    assert_eq!(
        status_of(&managed.host, &managed.ids, early, short.view_id).state,
        LiveViewState::Live
    );
    managed
        .host
        .end_connection_for_test(early)
        .expect("disconnect");
    managed.clock.advance(LINGER_MS);
    assert_eq!(managed.status(&second).state, LiveViewState::Live);
    assert!(matches!(
        managed.displays.steps().as_slice(),
        [Step::Opened(_)]
    ));
    // A window of the first application keeps the shared stream beyond the last preview's
    // deadline. Its close neither owes a linger nor starts the preview's anew.
    let owner = connection(4_651);
    let window = managed.window(owner);
    let status = || status_of(&managed.host, &managed.ids, owner, window.view_id);
    assert_eq!(status().state, LiveViewState::Live);
    managed.close(&second);
    managed.clock.advance(LINGER_MS);
    managed.served(&window);
    assert_eq!(status().state, LiveViewState::Live);
    let closed = send(
        &managed.host,
        &managed.ids,
        owner,
        RuntimeOperation::CloseLiveView {
            view_id: window.view_id,
        },
    );
    assert_eq!(closed.state(), RuntimeReceiptState::Completed, "{closed:?}");
    managed.becomes_on(OTHER, DisplayStreamForTest::Closed);
    assert!(matches!(
        managed.displays.steps().as_slice(),
        [Step::Opened(_), Step::Closed]
    ));
    assert_eq!(
        managed.log.codes(),
        ["live_view_stream_opened", "live_view_stream_closed"]
    );
    let lines = managed.log.lines();
    assert_eq!(
        lines[0].value("alias"),
        lines[1].value("alias"),
        "one stream, opened for one application"
    );
    managed.host.close().expect("close host");
}

#[test]
fn s6_h12_an_open_the_provider_gives_none_for_is_no_failure_and_is_asked_again() {
    let managed = Managed::start(4_622, named());
    managed.displays.script().declining = 2;
    let view = managed.open();
    managed.becomes(DisplayStreamForTest::Declined);
    let told = || {
        let status = managed.status(&view);
        (status.state, status.pause, status.until_unix_ms, status.end)
    };
    let off = (
        LiveViewState::Paused,
        Some(LiveViewPause::BackendNotStreaming),
        None::<u64>,
        None::<LiveViewEnd>,
    );
    assert_eq!(told(), off, "the words of an emulator that is off");
    assert!(managed.on_tap());
    managed.clock.advance(RETRY_MS - 1);
    assert_eq!(told(), off);
    assert_eq!(managed.displays.steps(), [Step::Declined]);

    // The emulator read as off, then as on: asked again at once.
    let read_as = |state: EmulatorRunningState| {
        managed
            .host
            .set_emulator_for_test(
                ALIAS,
                Some(ResolvedInstanceEndpoint::Bound(endpoint())),
                state,
            )
            .expect("the application's emulator");
    };
    read_as(OFF);
    managed.served(&view);
    assert_eq!(told(), off);
    managed.becomes(DisplayStreamForTest::Closed);
    read_as(ON);
    managed.status(&view);
    managed
        .displays
        .wait_steps(|steps| steps == [Step::Declined, Step::Declined]);
    managed.becomes(DisplayStreamForTest::Declined);
    assert_eq!(told(), off);

    managed.clock.advance(RETRY_MS);
    managed.status(&view);
    managed.live(&view);
    assert!(matches!(
        managed.displays.steps().as_slice(),
        [Step::Declined, Step::Declined, Step::Opened(_)]
    ));
    assert_eq!(
        managed.log.codes(),
        ["live_view_stream_opened"],
        "nothing failed"
    );
    managed.host.close().expect("close host");
}

#[test]
fn s6_h13_a_keeper_that_does_not_start_is_a_failure_of_its_own_code() {
    let managed = Managed::start(4_623, named());
    managed
        .host
        .refuse_display_thread_for_test()
        .expect("the next thread does not start");
    let view = managed.open();
    managed.becomes(DisplayStreamForTest::Failed);
    managed.served(&view);
    assert_waits(&managed.status(&view), POLICY_NOW_UNIX_MS + RETRY_MS);
    assert!(managed.displays.steps().is_empty(), "nothing was opened");
    managed.clock.advance(RETRY_MS);
    managed.status(&view);
    managed.live(&view);
    assert_eq!(
        managed.log.codes(),
        ["live_view_stream_failed", "live_view_stream_opened"]
    );
    assert_eq!(
        values(&managed.log.lines()[0]),
        json!({
            "alias": ALIAS,
            "failure_code": "live_view_stream_keeper_spawn_failed",
            "retry_after_ms": RETRY_MS,
        })
    );
    managed.host.close().expect("close host");
}

#[test]
fn s6_h14_a_stream_that_stopped_shows_its_next_try_while_it_closes() {
    let managed = Managed::start(4_624, named());
    let view = managed.open();
    managed.live(&view);
    // Its keeper sees it stop first: its handle still lives, so no view tells it.
    {
        let mut script = managed.displays.script();
        script.holding_close = true;
        script.stopped = true;
    }
    managed
        .displays
        .wait_steps(|steps| steps.contains(&Step::Closing));
    managed.served(&view);
    let next_try = POLICY_NOW_UNIX_MS + RETRY_MS;
    assert_waits(&managed.status(&view), next_try);
    assert!(managed.on_tap(), "back on the tap meanwhile");
    managed.displays.let_close();
    managed.becomes(DisplayStreamForTest::Failed);
    assert_waits(&managed.status(&view), next_try);
    assert_eq!(
        managed.log.codes(),
        ["live_view_stream_opened", "live_view_stream_failed"]
    );
    managed.host.close().expect("close host");
}

#[test]
fn s6_h15_an_original_view_of_a_cropped_display_is_not_outgrown_when_the_stream_stops() {
    // A display whose sides are no multiples of 8, and the centre of it the stream encodes.
    let (display, cropped) = ((205, 119), (200, 112));
    let slot = |size: (u32, u32)| {
        let bound = ImageBound::Extent {
            width: size.0,
            height: size.1,
        };
        SurfaceSize::for_image(bound, u64::MAX)
            .expect("a surface's size")
            .slot_bytes()
    };
    assert_ne!(slot(display), slot(cropped));
    for (console, seen_before) in [(4_625, true), (4_626, false)] {
        let managed = Managed::start(console, named());
        *managed
            .state
            .physical_task_extent
            .lock()
            .expect("fake physical task extent") = Some(display);
        managed.displays.script().cropped = Some((cropped, display));
        let take_frame = || observe(&managed.host, &managed.ids, managed.console, ALIAS);
        if seen_before {
            take_frame();
        }
        let scaled = managed.open();
        managed.live(&scaled);
        let original = open_of(
            &managed.host,
            &managed.ids,
            managed.console,
            ALIAS,
            LiveViewRequest {
                edge: LiveViewEdge::Original {},
                ..longest_lease()
            },
        );
        assert_eq!(original.source, LiveViewSource::Stream);
        assert_eq!(
            original.surface.slot_bytes,
            slot(display),
            "a frame seen before: {seen_before}"
        );
        assert_eq!(managed.status(&original).state, LiveViewState::Live);
        let reader = reader_of(&original);
        let picture = latest_frame(&reader).meta.image;
        assert_eq!((picture.width(), picture.height()), cropped);

        managed.displays.stream().end();
        managed.served(&original);
        assert_waits(&managed.status(&original), POLICY_NOW_UNIX_MS + RETRY_MS);
        // The device's own frame, whole: the first one taken since, and of a device that took none
        // before the very first.
        managed.clock.advance(1_000);
        managed.served(&original);
        managed.status(&original);
        take_frame();
        assert_eq!(managed.status(&original).end, None);
        let frame = latest_frame(&reader);
        assert_eq!(frame.meta.source, FrameSource::Work);
        assert_eq!(
            (frame.meta.image.width(), frame.meta.image.height()),
            display
        );
        managed.host.close().expect("close host");
    }
}

#[test]
fn s6_h16_an_open_that_panics_is_a_failure_and_the_next_one_is_tried() {
    let managed = Managed::start(4_627, named());
    managed.displays.script().panicking = 1;
    let view = managed.open();
    managed.becomes(DisplayStreamForTest::Failed);
    managed.served(&view);
    assert_waits(&managed.status(&view), POLICY_NOW_UNIX_MS + RETRY_MS);
    managed.clock.advance(RETRY_MS);
    managed.status(&view);
    managed.live(&view);
    assert!(matches!(
        managed.displays.steps().as_slice(),
        [Step::Panicked, Step::Opened(_)]
    ));
    assert_eq!(
        managed.log.codes(),
        ["live_view_stream_failed", "live_view_stream_opened"]
    );
    assert_eq!(
        managed.log.lines()[0].value("failure_code"),
        Some(&json!("runtime_thread_panicked"))
    );
    managed.host.close().expect("close host");
}

#[test]
fn s6_h17_a_removed_applications_stream_is_closed_and_what_it_leaves_tried_once_more() {
    let managed = Managed::start_two(4_628, false);
    managed.displays.script().left = VecDeque::from([1, 0]);
    let view = managed.open();
    managed.live(&view);
    managed.remove_alias(4_638);
    managed.displays.wait_steps(|steps| steps.len() == 3);
    let ended = managed.status(&view);
    assert_eq!(
        (ended.state, ended.end),
        (LiveViewState::Ended, Some(LiveViewEnd::InstanceRemoved))
    );
    // The other application is served as before.
    observe(&managed.host, &managed.ids, managed.console, OTHER);
    let (displays, log) = (managed.displays.clone(), Arc::clone(&managed.log));
    managed.host.close().expect("close host");
    assert!(matches!(
        displays.steps().as_slice(),
        [Step::Opened(_), Step::Closed, Step::Closed]
    ));
    assert_eq!(
        log.codes(),
        ["live_view_stream_opened", "live_view_stream_closed"],
        "nothing is left of it"
    );
    // S5: the view's end is recorded with why, the application gone.
    let events = closed_ledger_events(managed.root.path());
    assert_eq!(
        opened_then_ended(&events, view.view_id).end(),
        LiveViewEnd::InstanceRemoved
    );
}

#[test]
fn s6_h18_what_a_removed_applications_last_stream_left_is_tried_once_more() {
    let managed = Managed::start_two(4_629, false);
    managed.displays.script().left = VecDeque::from([1, 0]);
    let view = managed.open();
    managed.live(&view);
    managed.close(&view);
    managed.clock.advance(LINGER_MS);
    managed.becomes(DisplayStreamForTest::Closed);
    let codes = [
        "live_view_stream_opened",
        "live_view_stream_closed",
        "live_view_stream_unconfirmed",
    ];
    assert_eq!(managed.log.codes(), codes);
    managed.remove_alias(4_639);
    managed.displays.wait_steps(|steps| steps.len() == 3);
    let (displays, log) = (managed.displays.clone(), Arc::clone(&managed.log));
    managed.host.close().expect("close host");
    assert!(matches!(
        displays.steps().as_slice(),
        [Step::Opened(_), Step::Closed, Step::Closed]
    ));
    assert_eq!(log.codes(), codes, "nothing is left of it");
}

#[test]
fn s6_h19_the_shutdown_tries_what_closes_left_once_and_every_application_at_once() {
    let managed = Managed::start_two(4_630, false);
    // Each close leaves one resource, the shutdown's too.
    managed.displays.script().left = VecDeque::from([1; 8]);
    let first = managed.open_on(ALIAS);
    managed.becomes_on(ALIAS, DisplayStreamForTest::Open);
    let second = managed.open_on(OTHER);
    managed.becomes_on(OTHER, DisplayStreamForTest::Open);
    managed.close(&first);
    managed.close(&second);
    managed.clock.advance(LINGER_MS);
    for alias in [ALIAS, OTHER] {
        managed.becomes_on(alias, DisplayStreamForTest::Closed);
    }
    assert_eq!(managed.displays.closes(), 2);

    // Neither of the shutdown's two closes goes on before the other began.
    managed.displays.script().together = 4;
    let (displays, log) = (managed.displays.clone(), Arc::clone(&managed.log));
    managed.host.close().expect("close host");
    assert_eq!(displays.closes(), 4, "{:?}", displays.steps());
    assert_eq!(displays.steps().len(), 6, "{:?}", displays.steps());
    let told = |code: &str| log.codes().iter().filter(|line| *line == code).count();
    assert_eq!(
        (
            told("live_view_stream_opened"),
            told("live_view_stream_closed"),
            told("live_view_stream_unconfirmed"),
        ),
        (2, 2, 4),
        "each application's is said again at the shutdown"
    );
}

#[test]
fn s6_h20_the_runtimes_own_stop_and_start_close_the_stream_first_and_open_it_once_they_are_over() {
    let managed = Managed::start(4_640, named());
    managed.on_controlled_emulator();
    let view = managed.open();
    managed.live(&view);
    let closed_and_none_opened = || {
        // The view, which wants a stream, is served; none is opened for it.
        managed.status(&view);
        managed.becomes(DisplayStreamForTest::Closed);
        assert!(matches!(
            managed.displays.steps().as_slice(),
            [Step::Opened(_), Step::Closed]
        ));
    };
    let stopped = thread::scope(|scope| {
        let (reaches, reached) = mpsc::channel();
        *managed
            .state
            .emulator_stop_held
            .lock()
            .expect("fake emulator stop held") = Some(reaches);
        let held = HeldStop::of(&managed.state);
        let control = scope.spawn(|| managed.control(EmulatorInstanceAction::Stop, 4_641));
        reached
            .recv_timeout(GATE_WAIT)
            .expect("the Stop reaches the emulator");
        // Closed before the Stop was sent: looked at first, since the check below would wait for a
        // close still under way. The emulator is still read as running.
        assert_eq!(
            managed.displays.closes(),
            1,
            "{:?}",
            managed.displays.steps()
        );
        closed_and_none_opened();
        drop(held);
        control.join().expect("the control's thread")
    });
    assert_eq!(
        stopped.state(),
        RuntimeReceiptState::Completed,
        "{stopped:?}"
    );
    managed.clock.advance(RETRY_MS);
    assert_off(&managed.status(&view));
    closed_and_none_opened();

    let started = thread::scope(|scope| {
        let (prepares, preparing) = mpsc::channel();
        let (go_on, goes_on) = mpsc::channel();
        *managed.state.open_hold.lock().expect("fake open hold") = Some((prepares, goes_on));
        let control = scope.spawn(|| managed.control(EmulatorInstanceAction::Start, 4_642));
        preparing
            .recv_timeout(GATE_WAIT)
            .expect("the Start prepares the device");
        // The Start bound the emulator's port, with which it is read as running again; it is not
        // over.
        assert!(managed.state.emulator.bound_port().is_some());
        closed_and_none_opened();
        go_on.send(()).expect("the device's open goes on");
        control.join().expect("the control's thread")
    });
    assert_eq!(
        started.state(),
        RuntimeReceiptState::Completed,
        "{started:?}"
    );
    managed.status(&view);
    managed.live(&view);
    assert!(matches!(
        managed.displays.steps().as_slice(),
        [Step::Opened(_), Step::Closed, Step::Opened(_)]
    ));
    assert_eq!(
        managed.log.codes(),
        [
            "live_view_stream_opened",
            "live_view_stream_closed",
            "live_view_stream_opened"
        ],
        "nothing failed"
    );
    managed.host.close().expect("close host");
}

#[test]
fn s6_h21_the_runtimes_own_stop_has_an_open_give_up_and_none_is_tried_while_it_is_off() {
    let managed = Managed::start(4_643, named());
    managed.on_controlled_emulator();
    managed.displays.script().held = true;
    let view = managed.open();
    managed
        .displays
        .wait_steps(|steps| steps.contains(&Step::Held));
    let stopped = managed.control(EmulatorInstanceAction::Stop, 4_653);
    assert_eq!(
        stopped.state(),
        RuntimeReceiptState::Completed,
        "{stopped:?}"
    );
    managed.becomes(DisplayStreamForTest::Closed);
    for _ in 0..2 {
        assert_off(&managed.status(&view));
        managed.clock.advance(RETRY_MS);
    }
    assert_off(&managed.status(&view));
    managed.becomes(DisplayStreamForTest::Closed);
    assert_eq!(managed.displays.steps(), [Step::Held]);
    assert!(managed.log.lines().is_empty(), "{:?}", managed.log.codes());
    managed.host.close().expect("close host");
}

#[test]
fn s6_h22_the_latest_reading_of_any_application_of_the_device_says_whether_its_emulator_is_on() {
    let managed = Managed::start_two(4_644, true);
    managed.read_as(ALIAS, ON);
    managed.read_as(
        OTHER,
        EmulatorRunningState::observed(false, POLICY_NOW_UNIX_MS + 1),
    );
    let view = managed.open();
    for _ in 0..2 {
        assert_off(&managed.status(&view));
        managed.becomes(DisplayStreamForTest::Closed);
        managed.clock.advance(RETRY_MS);
    }
    assert!(managed.displays.steps().is_empty());

    managed.read_as(
        ALIAS,
        EmulatorRunningState::observed(true, POLICY_NOW_UNIX_MS + 2),
    );
    managed.status(&view);
    managed.live(&view);
    assert_eq!(managed.displays.opens(), 1);
    assert_eq!(managed.log.codes(), ["live_view_stream_opened"]);
    managed.host.close().expect("close host");
}

#[test]
fn s6_h23_a_failure_is_said_once_until_its_cause_changes_or_a_stream_opened() {
    let managed = Managed::start(
        4_645,
        json!({"instances": [ALIAS], "retry_ms": SHORT_RETRY_MS}),
    );
    let fail = |times: usize, at: DeviceStage| {
        let mut script = managed.displays.script();
        script.failing = times;
        script.failing_at = Some(at.location());
    };
    let told = || {
        managed
            .log
            .lines()
            .iter()
            .map(|line| {
                let cause = ["failure_code", "stage"].map(|key| {
                    line.value(key)
                        .and_then(Value::as_str)
                        .unwrap_or("-")
                        .to_owned()
                });
                (line.code().as_str().to_owned(), cause.join(" "))
            })
            .collect::<Vec<_>>()
    };
    let failed = |cause: &str| ("live_view_stream_failed".to_owned(), cause.to_owned());
    let opened = || ("live_view_stream_opened".to_owned(), "- -".to_owned());
    let unreached = "scrcpy_server_start_failed adb_ensure_device_get_state";
    let not_pushed = "scrcpy_server_start_failed capture_scrcpy_server_push";
    let ended = "scrcpy_stream_ended -";

    fail(3, DeviceStage::AdbEnsureDeviceGetState);
    let view = managed.open();
    managed.becomes(DisplayStreamForTest::Failed);
    let mut expected = vec![failed(unreached)];
    assert_eq!(told(), expected);
    // Each try is made at its time, and the views are told the next one; the log says nothing new.
    let next_try = |failures: usize| {
        managed.clock.advance(SHORT_RETRY_MS);
        managed.status(&view);
        managed.becomes(DisplayStreamForTest::Failed);
        assert_eq!(managed.displays.steps(), vec![Step::Refused; failures]);
    };
    for tries in 1..3_u64 {
        next_try(tries as usize + 1);
        managed.served(&view);
        assert_waits(
            &managed.status(&view),
            POLICY_NOW_UNIX_MS + (tries + 1) * SHORT_RETRY_MS,
        );
        assert_eq!(told(), expected);
    }

    // Read as off, nothing is tried, however often one would be due.
    managed.read_as(ALIAS, OFF);
    managed.served(&view);
    fail(1, DeviceStage::CaptureScrcpyServerPush);
    for _ in 0..3 {
        managed.clock.advance(SHORT_RETRY_MS);
        assert_off(&managed.status(&view));
    }
    managed.becomes(DisplayStreamForTest::Failed);
    assert_eq!(managed.displays.steps(), [Step::Refused; 3]);
    assert_eq!(told(), expected);

    // On again: tried at once, and failing at another step, said; back at the first, said again.
    managed.read_as(ALIAS, ON);
    managed.status(&view);
    managed.becomes(DisplayStreamForTest::Failed);
    assert_eq!(managed.displays.steps(), [Step::Refused; 4]);
    expected.push(failed(not_pushed));
    assert_eq!(told(), expected);
    fail(1, DeviceStage::AdbEnsureDeviceGetState);
    next_try(5);
    expected.push(failed(unreached));
    assert_eq!(told(), expected);

    // The same failure twice, a stream opened in between: said twice.
    for _ in 0..2 {
        managed.clock.advance(SHORT_RETRY_MS);
        managed.status(&view);
        managed.live(&view);
        managed.displays.stream().end();
        managed.becomes(DisplayStreamForTest::Failed);
        expected.extend([opened(), failed(ended)]);
        assert_eq!(told(), expected);
    }
    managed.host.close().expect("close host");
}

#[test]
fn s6_h24_what_a_close_left_is_not_said_again_while_the_next_opens_fail_for_it_alone() {
    let managed = Managed::start(
        4_646,
        json!({"instances": [ALIAS], "retry_ms": SHORT_RETRY_MS, "linger_ms": 0}),
    );
    // The close leaves one resource, and so do the first two opens' tries of it.
    managed.displays.script().left = VecDeque::from([1, 1, 1, 0]);
    let view = managed.open();
    managed.live(&view);
    managed.close(&view);
    managed.becomes(DisplayStreamForTest::Closed);
    let again = managed.open();
    managed.becomes(DisplayStreamForTest::Failed);
    let said = [
        "live_view_stream_opened",
        "live_view_stream_closed",
        "live_view_stream_unconfirmed",
        "live_view_stream_failed",
        "live_view_stream_unconfirmed",
    ];
    assert_eq!(managed.log.codes(), said);
    managed.clock.advance(SHORT_RETRY_MS);
    managed.status(&again);
    managed.becomes(DisplayStreamForTest::Failed);
    assert_eq!(managed.displays.closes(), 3, "tried again");
    assert_eq!(managed.log.codes(), said, "and not said again");
    managed.clock.advance(SHORT_RETRY_MS);
    managed.status(&again);
    managed.live(&again);
    assert_eq!(
        managed.log.codes()[said.len()..],
        ["live_view_stream_opened"]
    );
    managed.host.close().expect("close host");
}

#[test]
fn s6_h25_a_list_entry_that_does_nothing_is_a_warning_at_the_start_and_when_the_list_is_set() {
    const GONE: &str = "node.gone";
    let managed = Managed::start(4_647, json!({"instances": [GONE, ALIAS]}));
    let warning = |alias: &str, problem: &str| {
        json!({
            "config_key": "live_view.display_stream.instances",
            "alias": alias,
            "config_value_problem": problem,
        })
    };
    let told = || {
        let lines = managed.log.lines();
        for line in &lines {
            assert_eq!(
                line.code().as_str(),
                "config_live_view_stream_instance_unusable"
            );
            assert_eq!(line.category(), Category::Warning);
        }
        lines.iter().map(values).collect::<Vec<_>>()
    };
    let mut expected = vec![warning(GONE, "instance_unknown")];
    assert_eq!(told(), expected, "the start says the entry no one has");

    // The application moved to a handset: an instruction that sets the list says both, in order.
    managed
        .host
        .set_emulator_for_test(
            ALIAS,
            Some(ResolvedInstanceEndpoint::Bound(
                endpoint().with_handset(HandsetEndpoint::Unbound),
            )),
            ON,
        )
        .expect("the application on a handset");
    managed.set("retry_ms", json!(RETRY_MS));
    assert_eq!(told(), expected, "another key says nothing");
    managed.set("instances", json!([ALIAS, GONE]));
    expected.extend([
        warning(ALIAS, "emulator_required"),
        warning(GONE, "instance_unknown"),
    ]);
    assert_eq!(told(), expected);

    // Back on its emulator: the list says nothing, and the application has its stream.
    managed.read_as(ALIAS, ON);
    managed.set("instances", json!([ALIAS]));
    assert_eq!(told(), expected);
    let view = managed.open();
    managed.live(&view);
    managed.host.close().expect("close host");
}

#[test]
fn s6_h26_another_emulator_from_the_file_closes_the_stream_of_the_one_before_first() {
    let managed = Managed::start_two(4_643, false);
    let view = managed.open();
    managed.live(&view);
    let owner = connection(4_652);
    let window = managed.window(owner);
    let reader = reader_of(&window);
    let status = || status_of(&managed.host, &managed.ids, owner, window.view_id);
    assert_eq!(status().state, LiveViewState::Live);
    managed.change_alias(4_644, RENUMBERED_ALIAS);
    managed.status(&view);
    managed.live(&view);
    assert_eq!(status().end, Some(LiveViewEnd::InstanceRemoved));
    assert_eq!(
        ended_header_of(&reader).status.state,
        SurfaceState::Ended {
            end: EndWord::InstanceRemoved
        }
    );
    assert!(all_of(&latest_frame(&reader), 10));
    assert!(
        matches!(
            managed.displays.steps().as_slice(),
            [
                Step::Opened(_),
                Step::Closed,
                Step::Replaced,
                Step::Opened(_)
            ]
        ),
        "{:?}",
        managed.displays.steps()
    );
    assert!(managed.host.fatal_error().expect("health").is_none());
    managed.host.close().expect("close host");
    let events = closed_ledger_events(managed.root.path());
    assert_eq!(
        opened_then_ended(&events, window.view_id).end(),
        LiveViewEnd::InstanceRemoved
    );

    // Same index and name, new port. The watch leaves a paused binding alone. Exercise both
    // sources of a reading with a live stream and with a retry due on the old port.
    for (watch, retry) in [(true, false), (false, false), (true, true), (false, true)] {
        let root = TempDir::new().expect("tempdir");
        let clock = manual_clock();
        let state = configured_state();
        state.emulator_control.store(true, Ordering::Release);
        state.observed_open.store(true, Ordering::Release);
        let displays = FakeDisplays::default();
        displays.script().failing = usize::from(retry);
        *state.display_streams.lock().expect("streams") = Some(Arc::new(displays.clone()));
        let shifted = FAKE_EMULATOR_ADB_PORT + 1;
        let provider = FakeProvider::one(ALIAS, instance_id(), Arc::clone(&state)).with_discovery(
            ProviderInstanceDiscovery {
                provider_version: "fake.provider.1".to_owned(),
                instances: vec![ProviderDiscoveredInstance {
                    instance_index: FAKE_EMULATOR_INDEX,
                    instance_name: emulator_controller::FAKE_EMULATOR_NAME.to_owned(),
                    adb_host: Some("127.0.0.1".to_owned()),
                    adb_port: Some(shifted),
                    running: true,
                    denied_although_started: false,
                    android_version: None,
                }],
            },
        );
        let host = RuntimeHost::start(
            config(&root)
                .with_runtime_clock(clock.clone())
                .with_config_manifest(manifest(named())),
            Arc::new(provider),
        )
        .expect("host with a discovery binding");
        let paused = pause(&host, instance_scope(ALIAS), 4_654);
        assert_eq!(paused.state(), RuntimeReceiptState::Completed, "{paused:?}");
        let pauses = host
            .scheduling_pauses_for_test()
            .expect("the original pause");
        assert!(pauses.1.contains_key(ALIAS));
        if watch {
            host.start_emulator_watch().expect("start the watch");
            // Open just before the default poll, within both views' leases.
            clock.advance(60_000 - 1);
        }
        let ids = IdentifierIssuer::new().expect("issuer");
        let owner = connection(4_655);
        let request = window_request(&host);
        state
            .emulator
            .script_read(emulator_controller::running_state(FAKE_EMULATOR_ADB_PORT));
        let window = open_of(&host, &ids, owner, ALIAS, request);
        let status = |id| status_of(&host, &ids, owner, id);
        let becomes = |phase| {
            assert!(
                host.display_stream_becomes_for_test(ALIAS, phase)
                    .expect("stream"),
                "{phase:?}, watch={watch}, retry={retry}: {:?}",
                displays.steps()
            );
        };
        becomes(if retry {
            DisplayStreamForTest::Failed
        } else {
            DisplayStreamForTest::Open
        });
        writer_served(&clock, window.view_id);
        if retry {
            assert_eq!(
                status(window.view_id).pause,
                Some(LiveViewPause::CaptureFailed)
            );
        } else {
            assert_eq!(status(window.view_id).state, LiveViewState::Live);
        }
        let preview = open_of(&host, &ids, connection(4_656), ALIAS, longest_lease());
        status(preview.view_id);
        if watch {
            state
                .emulator
                .script_read(emulator_controller::running_state(shifted));
            clock.advance(1);
            host.await_emulator_watch_polls_for_test(1, GATE_WAIT)
                .expect("poll");
        } else {
            let found = send(
                &host,
                &ids,
                connection(4_657),
                RuntimeOperation::DiscoverInstances,
            );
            assert_eq!(found.state(), RuntimeReceiptState::Completed, "{found:?}");
        }
        assert_eq!(
            status(window.view_id).end,
            Some(LiveViewEnd::InstanceRemoved)
        );
        if !retry {
            becomes(DisplayStreamForTest::Closed);
        }
        let refused = send(
            &host,
            &ids,
            owner,
            RuntimeOperation::OpenLiveView {
                instance_alias: ALIAS.to_owned(),
                request,
            },
        );
        assert_refused(&refused, "live_view_unsupported");
        clock.advance(RETRY_MS);
        writer_served(&clock, preview.view_id);
        assert_off(&status(preview.view_id));
        assert_eq!(state.emulator.bound_port(), Some(FAKE_EMULATOR_ADB_PORT));
        assert_eq!(host.scheduling_pauses_for_test().expect("pause"), pauses);
        if retry {
            assert_eq!(displays.steps(), [Step::Refused]);
        } else {
            assert!(matches!(
                displays.steps().as_slice(),
                [Step::Opened(_), Step::Closed]
            ));
        }

        // Only the normal self-check binds the new port. No resume is needed or requested.
        state
            .emulator
            .script_read(emulator_controller::running_state(shifted));
        let checked = send(
            &host,
            &ids,
            connection(4_658),
            RuntimeOperation::SelfCheckInstance {
                instance_alias: ALIAS.to_owned(),
                accept_name: None,
            },
        );
        let Some(RuntimeResult::InstanceSelfChecked { selfcheck, .. }) = checked.result() else {
            panic!("self-check: {checked:?}");
        };
        assert_eq!(selfcheck.failure_code, None);
        assert_eq!(state.emulator.bound_port(), Some(shifted));
        assert_eq!(host.scheduling_pauses_for_test().expect("pause"), pauses);
        state
            .emulator
            .script_read(emulator_controller::running_state(shifted));
        let next = open_of(&host, &ids, owner, ALIAS, request);
        becomes(DisplayStreamForTest::Open);
        // A preview may have opened first. The borrowing window then has its own async check.
        wait_until_or(
            "the new window's first checked picture",
            || status(next.view_id).frames_delivered > 0,
            || format!("{:?}", status(next.view_id)),
        );
        assert_eq!(status(next.view_id).state, LiveViewState::Live);
        assert_eq!(
            status(window.view_id).end,
            Some(LiveViewEnd::InstanceRemoved)
        );
        assert_eq!(displays.opens(), if retry { 1 } else { 2 });
        host.close().expect("close host");
    }

    // Same number and port, but a different emulator, on a first attempt or on reopening.
    let running = || emulator_controller::running_state(FAKE_EMULATOR_ADB_PORT);
    let other = || crate::InstanceState {
        instance_name: Some("replacement".to_owned()),
        ..running()
    };
    let ended_without_picture = |managed: &Managed, view: &LiveViewOpened, expected| {
        wait_until_or(
            "the window's target verdict",
            || managed.status(view).end.is_some(),
            || format!("{:?}", managed.status(view)),
        );
        let status = managed.status(view);
        assert_eq!(status.end, Some(expected));
        assert_eq!(status.frames_delivered, 0);
    };
    for retry in [false, true] {
        let managed = Managed::start(4_659, named());
        managed.on_controlled_emulator();
        if retry {
            managed.state.emulator.script_read(running());
            managed.displays.script().failing = 1;
        }
        managed.state.emulator.script_read(other());
        managed.state.emulator.script_read(other());
        let window = managed.window(managed.console);
        if retry {
            managed.becomes(DisplayStreamForTest::Failed);
            managed.clock.advance(RETRY_MS);
        }
        ended_without_picture(&managed, &window, LiveViewEnd::InstanceRemoved);
        assert_eq!(
            managed.displays.steps(),
            vec![Step::Refused; usize::from(retry)]
        );
        assert_eq!(
            managed.state.emulator.bound_port(),
            Some(FAKE_EMULATOR_ADB_PORT)
        );
        managed.host.close().expect("close host");
    }

    // The preview needs no Manager call. An uncertain result blocks only the borrower, and
    // the next window gets a fresh check rather than inheriting the previous answer.
    let managed = Managed::start(4_660, named());
    managed.on_controlled_emulator();
    let preview = managed.open();
    managed.live(&preview);
    managed.state.emulator.script_read(crate::InstanceState {
        instance_name: None,
        ..running()
    });
    let refused = managed.window(connection(4_661));
    ended_without_picture(&managed, &refused, LiveViewEnd::StreamFailed);
    assert_eq!(managed.status(&preview).state, LiveViewState::Live);
    assert_eq!(managed.displays.closes(), 0);
    // A contrary name requires a second reading. Only that answer's port is used.
    managed.state.emulator.script_read(crate::InstanceState {
        adb_port: Some(FAKE_EMULATOR_ADB_PORT + 1),
        ..other()
    });
    managed.state.emulator.script_read(running());
    let accepted = managed.window(connection(4_662));
    wait_until_or(
        "the checked shared picture",
        || managed.status(&accepted).frames_delivered > 0,
        || format!("{:?}", managed.status(&accepted)),
    );
    managed.displays.stream().publish(FRAME, 43);
    managed.clock.advance(INTERVAL_AT_60);
    managed.served(&accepted);
    assert_eq!(managed.status(&accepted).state, LiveViewState::Live);
    assert!(all_of(&latest_frame(&reader_of(&accepted)), 43));
    assert_eq!(
        managed
            .state
            .emulator
            .calls()
            .iter()
            .filter(|call| matches!(call, emulator_controller::EmulatorCall::ReadState))
            .count(),
        3,
        "one read and one confirmed name, not a read per picture"
    );
    managed.host.close().expect("close host");

    // A session's stream is borrowed too. The window sees no picture from the replacement,
    // and never closes the session.
    let managed = Managed::start(4_663, named());
    managed.on_controlled_emulator();
    let session = FakeStream::handed_by(&managed.state, FRAME, 72);
    observe(&managed.host, &managed.ids, managed.console, ALIAS);
    managed.state.emulator.script_read(other());
    managed.state.emulator.script_read(other());
    let refused = managed.window(managed.console);
    ended_without_picture(&managed, &refused, LiveViewEnd::InstanceRemoved);
    assert!(!session.has_ended());
    assert!(managed.displays.steps().is_empty());
    managed.host.close().expect("close host");

    // A later window observes a stop that the periodic watch missed. Even while paused, an
    // actual fresh read can prove the same emulator is running on its registered port again.
    // Exercise each observation both directly and as the whole replacement for an alien name.
    for confirming in [false, true] {
        let managed = Managed::start(4_664, named());
        managed.on_controlled_emulator();
        let paused = pause(&managed.host, instance_scope(ALIAS), 4_665);
        assert_eq!(paused.state(), RuntimeReceiptState::Completed, "{paused:?}");
        let pauses = managed.host.scheduling_pauses_for_test().expect("pause");
        let emulator = &managed.state.emulator;
        emulator.script_read(running());
        let old = managed.window(managed.console);
        managed.live(&old);
        if confirming {
            emulator.script_read(other());
        }
        emulator.script_read(emulator_controller::stopped_state());
        let stopped = managed.window(connection(4_666));
        ended_without_picture(&managed, &stopped, LiveViewEnd::InstanceRemoved);
        assert_eq!(managed.status(&old).end, Some(LiveViewEnd::InstanceRemoved));
        managed.becomes(DisplayStreamForTest::Closed);

        emulator.script_read(running());
        let fresh = managed.window(connection(4_667));
        managed.live(&fresh);
        assert_eq!(managed.displays.opens(), 2);
        assert_eq!(managed.status(&old).end, Some(LiveViewEnd::InstanceRemoved));
        if confirming {
            emulator.script_read(other());
        }
        emulator.script_read(crate::InstanceState {
            instance_name: None,
            adb_port: Some(FAKE_EMULATOR_ADB_PORT + 1),
            ..running()
        });
        let shifted = managed.window(connection(4_668));
        ended_without_picture(&managed, &shifted, LiveViewEnd::InstanceRemoved);
        assert_eq!(
            managed.status(&fresh).end,
            Some(LiveViewEnd::InstanceRemoved)
        );
        managed.becomes(DisplayStreamForTest::Closed);
        assert_eq!(managed.displays.opens(), 2);
        assert_eq!(
            managed.host.scheduling_pauses_for_test().expect("pause"),
            pauses
        );
        managed.host.close().expect("close host");
    }
}

// Since 0.12.205 (`contracts/emulator-control.md`, "A status that contradicts itself"): the tool denies an
// emulator that came up after it had given its launch up. A window asks ADB nothing itself: before
// anything settled that status it gets no picture; after a self-check, whose one probe ADB answered, it
// opens. Goes red when a window trusts the tool's finished start alone, or never opens on such an emulator.
#[test]
fn s6_h27_a_window_goes_by_adbs_last_answer_for_a_status_that_contradicts_itself() {
    let denied = || emulator_controller::denied_state(FAKE_EMULATOR_ADB_PORT);
    let managed = Managed::start(4_680, named());
    managed.on_controlled_emulator();
    let preview = managed.open();
    managed.live(&preview);
    managed.state.emulator.script_read(denied());
    let refused = managed.window(connection(4_681));
    wait_until_or(
        "the window's target verdict",
        || managed.status(&refused).end.is_some(),
        || format!("{:?}", managed.status(&refused)),
    );
    assert_eq!(
        managed.status(&refused).end,
        Some(LiveViewEnd::StreamFailed)
    );
    assert!(managed.state.emulator.reported_probes().is_empty());
    managed.host.close().expect("close host");

    let managed = Managed::start(4_682, named());
    managed.on_controlled_emulator();
    managed.state.emulator.script_read(denied());
    let checked = send(
        &managed.host,
        &managed.ids,
        connection(4_683),
        RuntimeOperation::SelfCheckInstance {
            instance_alias: ALIAS.to_owned(),
            accept_name: None,
        },
    );
    assert_eq!(
        checked.state(),
        RuntimeReceiptState::Completed,
        "{checked:?}"
    );
    managed.state.emulator.script_read(denied());
    let window = managed.window(managed.console);
    managed.live(&window);
    assert_eq!(
        managed.state.emulator.reported_probes(),
        [FAKE_EMULATOR_ADB_PORT],
        "the self-check's alone"
    );
    managed.host.close().expect("close host");
}

/// A tool's hold of `ALIAS` by `reason` that ends at `due_unix_ms`.
fn hold_until(managed: &Managed, reason: &str, due_unix_ms: u64) -> SchedulingPauseReason {
    let reason = SchedulingPauseReason::new(reason).expect("a pause reason");
    let held = send(
        &managed.host,
        &managed.ids,
        connection(4_690),
        RuntimeOperation::PauseScheduling {
            scope: instance_scope(ALIAS),
            pause_reason: reason.clone(),
            drain_timeout_ms: 5_000,
            pause_mode: SchedulingPauseMode::QuietOrLift,
            expires_at_unix_ms: Some(due_unix_ms),
        },
    );
    assert_eq!(held.state(), RuntimeReceiptState::Completed, "{held:?}");
    reason
}

/// The pause of `ALIAS` as the status shows it, with its deadline.
fn pause_shown(managed: &Managed) -> Option<InstancePauseState> {
    let read = send(
        &managed.host,
        &managed.ids,
        connection(4_691),
        RuntimeOperation::status(),
    );
    let Some(RuntimeResult::Status { status }) = read.result() else {
        panic!("a status: {read:?}");
    };
    status
        .instances()
        .iter()
        .find(|instance| instance.instance_alias() == ALIAS)
        .and_then(|instance| instance.pause().cloned())
}

/// The lease of `view_id` renewed on the console's connection.
fn keep_view(managed: &Managed, view_id: u64) {
    keep_view_on(managed, managed.console, view_id);
}

/// `ms` pass, and the console keeps its window `view_id` open all the while.
fn pass(managed: &Managed, view_id: u64, ms: u64) {
    pass_with(managed, &[(managed.console, view_id)], ms);
}

/// `ms` pass, and each owner keeps its window open all the while.
fn pass_with(managed: &Managed, windows: &[(ConnectionId, u64)], ms: u64) {
    let step = longest_lease().ttl_ms / 2;
    let mut left = ms;
    while left > 0 {
        let now = left.min(step);
        managed.clock.advance(now);
        for (owner, view_id) in windows {
            keep_view_on(managed, *owner, *view_id);
        }
        left -= now;
    }
}

fn keep_view_on(managed: &Managed, owner: ConnectionId, view_id: u64) {
    let renewed = send(
        &managed.host,
        &managed.ids,
        owner,
        RuntimeOperation::RenewLiveView { view_id },
    );
    assert_eq!(
        renewed.state(),
        RuntimeReceiptState::Completed,
        "{renewed:?}"
    );
}

/// The gestures the fake phone was given, each once per try, without the resets a close or a
/// preparation sends.
fn gestures(managed: &Managed) -> Vec<InputAction> {
    managed
        .state
        .input_actions
        .lock()
        .expect("the phone's inputs")
        .iter()
        .filter(|input| {
            matches!(
                input,
                InputAction::Tap { .. } | InputAction::LongTap { .. } | InputAction::Swipe { .. }
            )
        })
        .cloned()
        .collect()
}

#[test]
fn s6_h27_a_window_controls_the_device_beside_a_battle_that_runs_out_which_goes_on_after_it() {
    /// The shipped `scheduling.realtime.look_interval_ms`.
    const LOOK_MS: u64 = 20_000;
    /// When the pause ends, a minute and a second from its start.
    const DUE_MS: u64 = 61_000;

    // Any other pause with a deadline is somebody's hold: refused as before.
    let managed = Managed::start_on(4_692, json!({}), true);
    hold_until(&managed, "other.hold", POLICY_NOW_UNIX_MS + DUE_MS);
    let window = managed.window(managed.console);
    assert_refused(
        &managed.command(window.view_id, Control::TakeOver {}),
        "live_view_control_unavailable",
    );
    assert_eq!(managed.claims(), (None, vec![]));
    managed.host.close().expect("close host");

    // The Runtime's own pause of a battle handed over, and the battle's row the looks go by. No
    // package is there to judge by, so a look that comes only moves the next one on.
    let managed = Managed::start_on(4_693, json!({}), true);
    let host = &managed.host;
    let reason = hold_until(
        &managed,
        TAKEOVER_RUNNING_OUT_PAUSE_REASON,
        POLICY_NOW_UNIX_MS + DUE_MS,
    );
    host.write_realtime_takeover_for_test(ALIAS, &reason, true)
        .expect("the battle's row");
    let tick = || host.run_out_look_tick_for_test().expect("a tick");
    tick();
    // When the next look is due, and whether one is queued or runs.
    let looks = || {
        let (_, _, in_flight) = host
            .run_out_watch_for_test(ALIAS)
            .expect("the watch")
            .expect("a battle that runs out");
        let next = host.run_out_next_look_for_test(ALIAS).expect("the watch");
        (next, in_flight)
    };
    let looked = |next: u64| {
        wait_until_or(
            "the look at the battle",
            || looks() == (Some(next), false),
            || format!("{:?}, claims: {:?}", looks(), managed.claims()),
        );
    };
    let before = pause_shown(&managed).expect("the pause");
    assert_eq!(
        (
            before.pause_reason.as_str(),
            before.stage,
            before.expires_at_unix_ms
        ),
        (
            TAKEOVER_RUNNING_OUT_PAUSE_REASON,
            InstancePauseStage::Released,
            Some(POLICY_NOW_UNIX_MS + DUE_MS)
        )
    );
    assert_eq!(looks(), (Some(LOOK_MS), false));
    managed.clock.advance(LOOK_MS - 1_000);
    let window = managed.window(managed.console);
    let call = |action| managed.command(window.view_id, action);
    let control_id = held(&call(Control::TakeOver {}));
    let frame = answer(&call(Control::Refresh { control_id }));
    let input = call(on_frame(frame, Gesture::Tap { x: 1, y: 1 }));
    assert!(
        matches!(input.result(), Some(RuntimeResult::InputCommitted { .. })),
        "{input:?}"
    );
    assert_eq!(pause_shown(&managed).as_ref(), Some(&before));
    // A look comes due while the window has the device: it waits, and stays due.
    managed.clock.advance(1_000);
    tick();
    assert_eq!(looks(), (Some(LOOK_MS), false));
    assert_eq!(managed.claims(), (Some(ClaimKind::ClientLease), vec![]));
    // Handed back by closing the window, the pause is as it was and the look comes.
    managed.close(&window);
    looked(2 * LOOK_MS);
    assert_eq!(pause_shown(&managed).as_ref(), Some(&before));

    // The pause's own deadline passes under another window: it ends once the device is back.
    managed.clock.advance(DUE_MS - LOOK_MS - 1_000);
    looked(DUE_MS - 1_000 + LOOK_MS);
    let window = managed.window(managed.console);
    let call = |action| managed.command(window.view_id, action);
    let control_id = held(&call(Control::TakeOver {}));
    managed.clock.advance(1_000);
    host.pause_expiry_tick_for_test().expect("a tick");
    assert_eq!(pause_shown(&managed).as_ref(), Some(&before));
    assert_eq!(held(&call(Control::Poll { control_id })), control_id);
    assert!(matches!(
        answer(&call(Control::Release { control_id })),
        Answer::Released { .. }
    ));
    wait_until_or(
        "the pause to end at its deadline",
        || pause_shown(&managed).is_none() && managed.claims() == (None, vec![]),
        || format!("{:?}, {:?}", pause_shown(&managed), managed.claims()),
    );
    assert_eq!(gestures(&managed), [InputAction::Tap { x: 1, y: 1 }]);
    managed.host.close().expect("close host");
}

#[test]
fn s6_h28_a_window_waits_as_long_as_the_run_ahead_can_keep_the_device_and_sends_nothing_then() {
    /// The shipped `host_claims.run_end_grace_ms`.
    const RUN_END_GRACE_MS: u64 = 120_000;

    let managed = Managed::start_on(4_694, json!({}), true);
    let host = &managed.host;
    let window = managed.window(managed.console);
    let call = |action| managed.command(window.view_id, action);
    // A picture of an earlier control of this window, for the gestures tried below.
    let earlier = held(&call(Control::TakeOver {}));
    let frame = answer(&call(Control::Refresh {
        control_id: earlier,
    }));
    let gesture = on_frame(frame, Gesture::Tap { x: 1, y: 1 });
    assert!(matches!(
        answer(&call(Control::Release {
            control_id: earlier
        })),
        Answer::Released { .. }
    ));

    let run = host
        .request_host_claim_for_test(ALIAS, ClaimKind::DirectTaskRun)
        .expect("a run");
    let key = run.granted.as_ref().expect("the run has the device");
    let waits = |receipt: &RuntimeReceipt| {
        let Answer::Waiting {
            control_id,
            expires_at_unix_ms,
            ..
        } = answer(receipt)
        else {
            panic!("the window waits behind the run: {receipt:?}");
        };
        (control_id, expires_at_unix_ms - POLICY_NOW_UNIX_MS)
    };
    let (control_id, until) = waits(&call(Control::TakeOver {}));
    assert_eq!(until, key.expires_at_monotonic_ms() + RUN_END_GRACE_MS);
    let later = |ms| {
        managed.clock.advance(ms);
        keep_view(&managed, window.view_id);
    };
    later(25_000);
    later(25_000);
    // The run goes on for longer than its lease said at first, and the wait with it.
    let renewed = host
        .renew_host_claim_for_test(&run, key, 120_000)
        .expect("the run's renewal");
    let followed = waits(&call(Control::Poll { control_id }));
    assert_eq!(
        followed,
        (
            control_id,
            renewed.expires_at_monotonic_ms() + RUN_END_GRACE_MS
        )
    );
    // Well past the minute a client's own request may wait.
    later(25_000);
    later(25_000);
    assert_eq!(waits(&call(Control::Poll { control_id })), followed);
    assert_eq!(
        managed.claims(),
        (Some(ClaimKind::DirectTaskRun), vec![ClaimKind::ClientLease])
    );

    // The run has the lease: whatever the window names, nothing of it reaches the device.
    assert_refused(&call(gesture), "live_view_control_invalid");
    let mut renamed = gesture;
    if let Control::Input {
        control_id: named, ..
    } = &mut renamed
    {
        *named = control_id;
    }
    assert_refused(&call(renamed), "live_view_control_busy");
    assert_refused(
        &call(Control::Refresh { control_id }),
        "live_view_control_busy",
    );
    assert_eq!(
        host.active_lease_end_for_test(ALIAS).expect("the lease"),
        Some(renewed.expires_at_monotonic_ms()),
        "the run's lease is the run's alone"
    );
    assert!(gestures(&managed).is_empty());

    host.release_host_claim_for_test(&run, &renewed)
        .expect("the run ends");
    // Granted from the queue, for the window's own hold time as a grant at once is.
    assert_eq!(held(&call(Control::Poll { control_id })), control_id);
    assert_eq!(managed.claims(), (Some(ClaimKind::ClientLease), vec![]));
    assert_eq!(
        host.active_lease_end_for_test(ALIAS).expect("the lease"),
        Some(managed.clock.monotonic_ms() + GRANT_MS)
    );
    managed.host.close().expect("close host");
}

#[test]
fn s6_h29_only_a_persons_act_renews_the_grant_and_an_unattended_one_ends_on_time() {
    /// How old the picture is as the gesture comes: still current.
    const AGE_MS: u64 = PICTURE_MS - 400;

    let managed = Managed::start_on(4_695, json!({}), true);
    let host = &managed.host;
    let window = managed.window(managed.console);
    let call = |action| managed.command(window.view_id, action);
    let end = || host.active_lease_end_for_test(ALIAS).expect("the lease");
    let leases = |wanted: EventType| {
        host.query_persisted_events_for_test(EventQuery::default())
            .expect("the ledger")
            .iter()
            .filter(|record| record.event_type() == wanted)
            .map(|record| record.links().lease_id().copied())
            .collect::<Vec<_>>()
    };
    let control_id = held(&call(Control::TakeOver {}));
    let granted = *leases(EventType::LeaseGranted).last().expect("the grant");
    assert!(granted.is_some());
    let renewals = || {
        leases(EventType::LeaseRenewed)
            .into_iter()
            .filter(|lease| *lease == granted)
            .count()
    };
    let polled = || {
        let reply = call(Control::Poll { control_id });
        let Answer::Held {
            expires_at_unix_ms, ..
        } = answer(&reply)
        else {
            panic!("the window holds the device: {reply:?}");
        };
        expires_at_unix_ms - POLICY_NOW_UNIX_MS
    };
    let refresh = || answer(&call(Control::Refresh { control_id }));
    let tap = Gesture::Tap { x: 1, y: 1 };

    let pass = |ms| pass(&managed, window.view_id, ms);

    // With half of the grant left an act writes no renewal yet.
    pass(GRANT_MS / 2);
    refresh();
    assert_eq!((end(), renewals()), (Some(GRANT_MS), 0));
    // With less, neither a poll nor the view's own renewal is a person's act. A refresh is.
    managed.clock.advance(500);
    assert_eq!(polled(), GRANT_MS);
    keep_view(&managed, window.view_id);
    assert_eq!((end(), renewals()), (Some(GRANT_MS), 0));
    refresh();
    let first = managed.clock.monotonic_ms() + GRANT_MS;
    assert_eq!((end(), renewals()), (Some(first), 1));
    assert_eq!(polled(), first);
    // So is a gesture on a current picture, which is sent under the renewed grant.
    pass(GRANT_MS / 2 - 1);
    let frame = refresh();
    assert_eq!((end(), renewals()), (Some(first), 1), "more than half left");
    managed.clock.advance(AGE_MS);
    let gesture = on_frame(frame, tap);
    let input = call(gesture);
    assert!(
        matches!(input.result(), Some(RuntimeResult::InputCommitted { .. })),
        "{input:?}"
    );
    let last = managed.clock.monotonic_ms() + GRANT_MS;
    assert_eq!((end(), renewals()), (Some(last), 2));
    // One on a picture already used is not: it can act on nothing.
    pass(GRANT_MS / 2 + 1);
    assert_refused(&call(gesture), "live_view_control_frame_stale");
    assert_eq!((end(), renewals()), (Some(last), 2));
    // Nobody acts any more: a hold time after the last act the device is given back.
    pass(GRANT_MS / 2 - 1);
    assert_refused(
        &call(Control::Poll { control_id }),
        "live_view_control_expired",
    );
    assert_eq!(managed.claims(), (None, vec![]));

    // Somebody else has the lease now: the window can neither renew it nor press under it.
    let other = send(
        host,
        &managed.ids,
        connection(4_696),
        RuntimeOperation::acquire_lease(ALIAS, managed.ids.mint_holder_id().expect("holder")),
    );
    assert!(
        matches!(other.result(), Some(RuntimeResult::LeaseGranted { .. })),
        "{other:?}"
    );
    let theirs = end();
    assert_eq!(
        theirs,
        Some(managed.clock.monotonic_ms() + LEASE_MS),
        "the window's hold time is its own"
    );
    managed.clock.advance(LEASE_MS / 2 + 1);
    for action in [Control::Refresh { control_id }, gesture] {
        assert_refused(&call(action), "live_view_control_invalid");
    }
    assert_refused(&call(Control::TakeOver {}), "live_view_control_busy");
    assert_eq!((end(), renewals()), (theirs, 2));
    assert_eq!(gestures(&managed), [InputAction::Tap { x: 1, y: 1 }]);
    managed.host.close().expect("close host");
}

#[test]
fn s6_h30_refreshes_alone_keep_the_grant_for_five_minutes_and_a_gesture_counts_them_anew() {
    /// How long refreshes alone renew a grant: the shipped `live_view.control.refreshes_alone_ms`.
    const ALONE_MS: u64 = 300_000;
    /// Between two refreshes: less than half of the grant is left at each.
    const STEP_MS: u64 = 50_000;
    /// When the gesture comes, after the second grant.
    const GESTURE_MS: u64 = 100_000;

    let managed = Managed::start_on(4_697, json!({}), true);
    let host = &managed.host;
    let window = managed.window(managed.console);
    let call = |action| managed.command(window.view_id, action);
    let end = || host.active_lease_end_for_test(ALIAS).expect("the lease");
    let ms = || managed.clock.monotonic_ms();
    // The next refresh of a console that sends them on a timer, with the picture it answers.
    let refreshed = |control_id: RequestId| {
        pass(&managed, window.view_id, STEP_MS);
        answer(&call(Control::Refresh { control_id }))
    };
    // Refreshes until `until`, each renewing the grant; the last one's picture.
    let renewed_until = |control_id: RequestId, until: u64| {
        let mut frame = None;
        while ms() < until {
            frame = Some(refreshed(control_id));
            assert_eq!(end(), Some(ms() + GRANT_MS), "the refresh at {} ms", ms());
        }
        frame.expect("a refresh")
    };
    // The next one gives its picture and renews nothing: the grant ends at the deadline it has.
    let runs_out = |control_id: RequestId| {
        let last = end();
        refreshed(control_id);
        assert_eq!(end(), last, "the refresh at {} ms", ms());
        pass(&managed, window.view_id, GRANT_MS - STEP_MS);
        assert_refused(
            &call(Control::Poll { control_id }),
            "live_view_control_expired",
        );
        // The sweep may be the one that ends the lease.
        wait_until_or(
            "the device to be given back",
            || managed.claims() == (None, vec![]),
            || format!("{:?}", managed.claims()),
        );
    };

    // No gesture at all: five minutes from the grant.
    let control_id = held(&call(Control::TakeOver {}));
    let granted = ms();
    renewed_until(control_id, granted + ALONE_MS - STEP_MS);
    runs_out(control_id);
    assert_eq!(ms(), granted + ALONE_MS + GRANT_MS - STEP_MS);

    // Counted from the next grant, then from the gesture: past five minutes from that grant the
    // refreshes still renew it, and five minutes from the gesture they no longer do.
    let control_id = held(&call(Control::TakeOver {}));
    let gesture_at = ms() + GESTURE_MS;
    let frame = renewed_until(control_id, gesture_at);
    let input = call(on_frame(frame, Gesture::Tap { x: 1, y: 1 }));
    assert!(
        matches!(input.result(), Some(RuntimeResult::InputCommitted { .. })),
        "{input:?}"
    );
    renewed_until(control_id, gesture_at + ALONE_MS - STEP_MS);
    runs_out(control_id);
    assert_eq!(gestures(&managed), [InputAction::Tap { x: 1, y: 1 }]);
    managed.host.close().expect("close host");
}

#[test]
fn s6_h31_a_renewal_that_finds_the_lease_gone_ends_the_control_and_sends_nothing() {
    /// How old the picture is as the gesture comes.
    const AGE_MS: u64 = PICTURE_MS - 1_000;

    let managed = Managed::start_on(4_698, json!({}), true);
    let host = &managed.host;
    let window = managed.window(managed.console);
    let call = |action| managed.command(window.view_id, action);
    let refusal = host
        .renewal_refusal_for_test()
        .expect("the renewal's refusal");
    let captures = || managed.state.capture_count.load(Ordering::Acquire);
    for press in [false, true] {
        let control_id = held(&call(Control::TakeOver {}));
        let refresh = Control::Refresh { control_id };
        pass(&managed, window.view_id, GRANT_MS / 2 + 1 - AGE_MS);
        let gesture = on_frame(answer(&call(refresh)), Gesture::Tap { x: 1, y: 1 });
        // Less than half of the grant is left and the picture is still current: either act renews.
        managed.clock.advance(AGE_MS);
        let taken = captures();
        // The check before the renewal finds the lease; the scheduler, asked to renew it, does not.
        *refusal.lock().expect("the renewal's refusal") = Some(SchedulerError::LeaseMissing);
        let refused = call(if press { gesture } else { refresh });
        assert!(
            refusal.lock().expect("the renewal's refusal").is_none(),
            "the renewal was asked for: {refused:?}"
        );
        assert_refused(&refused, "live_view_control_lost");
        assert_eq!(captures(), taken, "no picture was taken: {refused:?}");
        assert!(
            of_request(host, refused.request_id())
                .iter()
                .all(|record| !matches!(record.payload(), EventPayload::Input(_))),
            "no press was even intended"
        );
        // The window has the device no more, and neither act finds its control again.
        assert_eq!(managed.claims(), (None, vec![]));
        for action in [refresh, gesture] {
            assert_refused(&call(action), "live_view_control_invalid");
        }
    }
    assert!(gestures(&managed).is_empty());
    assert!(host.fatal_error().expect("health").is_none());
    managed.host.close().expect("close host");
}
