// SPDX-License-Identifier: AGPL-3.0-only

//! Since 0.12.206 (`contracts/device-binding.md`, "A press on a named screen"): the kernel's half of
//! a window's press with no frame: the input backend opened alone and its screen read, and a press
//! on the screen that read named, through the exact session that read it. The input is scripted and
//! holds the screen it is told against the one it is on by the device layer's own rule
//! (`InputScreen::changed`); how a Nemu pair and ACIPB read theirs is the device layer's gates of
//! the same name. Nothing here opens a device, sleeps or reads a clock.

use super::*;
use crate::{CaptureGeometrySessionRef, ExecutionKernel};
use actingcommand_contract::{BackendOpenEntry, CaptureRotation, IdentifierIssuer, InstanceId};
use actingcommand_device::{
    DeviceResourceCloseOutcome, FrameMemoryBudget, InputCheckPhase, InputScreenChange,
    InputScreenPart, OpenedBackend,
};

const ALIAS: &str = "node.a";

const TAP: InputAction = InputAction::Tap { x: 10, y: 20 };

/// The plan's length the scripted input tells its check.
const PLANNED: Duration = Duration::from_millis(50);

/// The screen the instance starts on, as its input reads it.
const ON: InputScreenState = InputScreenState {
    width: 400,
    height: 300,
    rotation: Some(CaptureRotation::R90),
    display_id: Some(0),
    main_display: true,
};

/// The press' own screen, the one read.
const SCREEN: InputScreen = InputScreen {
    width: 400,
    height: 300,
    rotation: Some(CaptureRotation::R90),
};

/// What the scripted input is on and how it answers, and what it was asked.
struct Script {
    screen: InputScreenState,
    /// The input reads no screen and presses on none: it answers the trait's own way.
    plain: bool,
    /// The next read of the screen fails.
    read_fails: bool,
    opened: Vec<BackendOpenEntry>,
    pressed: Vec<InputAction>,
    closed: u32,
}

struct ScriptedInput {
    script: Arc<Mutex<Script>>,
}

impl ScriptedInput {
    fn script(&self) -> MutexGuard<'_, Script> {
        self.script.lock().expect("script")
    }
}

fn not_sent() -> DeviceError {
    DeviceError::fatal("this gate presses on a named screen alone")
}

/// What a backend that knows no named screen answers: the trait's own methods.
struct PlainInput;

impl InputBackend for PlainInput {
    fn tap(&mut self, _witness: &FencedWrite, _x: i32, _y: i32) -> DeviceResult<()> {
        Err(not_sent())
    }

    fn long_tap(
        &mut self,
        _witness: &FencedWrite,
        _x: i32,
        _y: i32,
        _duration_ms: u64,
    ) -> DeviceResult<()> {
        Err(not_sent())
    }

    fn swipe(
        &mut self,
        _witness: &FencedWrite,
        _x1: i32,
        _y1: i32,
        _x2: i32,
        _y2: i32,
        _duration_ms: u64,
    ) -> DeviceResult<()> {
        Err(not_sent())
    }

    fn key(&mut self, _witness: &FencedWrite, _key: &str) -> DeviceResult<()> {
        Err(not_sent())
    }

    fn text(&mut self, _witness: &FencedWrite, _text: &str) -> DeviceResult<()> {
        Err(not_sent())
    }

    fn reset(&mut self, _witness: &FencedWrite) -> DeviceResult<()> {
        Err(not_sent())
    }

    fn close_once(
        &mut self,
        _authority: DeviceCloseAuthority,
    ) -> DeviceResult<DeviceResourceCloseOutcome> {
        Ok(DeviceResourceCloseOutcome::confirmed(0))
    }
}

impl InputBackend for ScriptedInput {
    fn rest_on(&mut self, frame: Option<actingcommand_device::InputFrameShape>) {
        assert_eq!(frame, None, "the press rests on no frame");
    }

    fn read_screen(&mut self) -> DeviceResult<InputScreenState> {
        let mut script = self.script();
        if script.plain {
            return PlainInput.read_screen();
        }
        if std::mem::take(&mut script.read_fails) {
            return Err(DeviceError::transient("the scripted screen is not read"));
        }
        Ok(script.screen)
    }

    fn press_on_screen(
        &mut self,
        witness: &FencedWrite,
        action: &InputAction,
        screen: InputScreen,
        context: &InputExecutionContext,
    ) -> DeviceResult<()> {
        assert!(context.geometry.is_none(), "no frame behind it");
        let mut script = self.script();
        if script.plain {
            return PlainInput.press_on_screen(witness, action, screen, context);
        }
        if let Some(change) = screen.changed(script.screen) {
            return Err(DeviceError::transient("another screen").with_input_screen_change(change));
        }
        context.check.before_press(Some(PLANNED))?;
        script.pressed.push(action.clone());
        Ok(())
    }

    fn tap(&mut self, witness: &FencedWrite, x: i32, y: i32) -> DeviceResult<()> {
        PlainInput.tap(witness, x, y)
    }

    fn long_tap(
        &mut self,
        witness: &FencedWrite,
        x: i32,
        y: i32,
        duration_ms: u64,
    ) -> DeviceResult<()> {
        PlainInput.long_tap(witness, x, y, duration_ms)
    }

    fn swipe(
        &mut self,
        witness: &FencedWrite,
        x1: i32,
        y1: i32,
        x2: i32,
        y2: i32,
        duration_ms: u64,
    ) -> DeviceResult<()> {
        PlainInput.swipe(witness, x1, y1, x2, y2, duration_ms)
    }

    fn key(&mut self, witness: &FencedWrite, key: &str) -> DeviceResult<()> {
        PlainInput.key(witness, key)
    }

    fn text(&mut self, witness: &FencedWrite, text: &str) -> DeviceResult<()> {
        PlainInput.text(witness, text)
    }

    fn reset(&mut self, witness: &FencedWrite) -> DeviceResult<()> {
        PlainInput.reset(witness)
    }

    fn close_once(
        &mut self,
        _authority: DeviceCloseAuthority,
    ) -> DeviceResult<DeviceResourceCloseOutcome> {
        self.script().closed += 1;
        Ok(DeviceResourceCloseOutcome::confirmed(1))
    }
}

struct ScriptedProvider {
    instance: ResolvedExecutionInstance,
    script: Arc<Mutex<Script>>,
}

impl ExecutionBackendProvider for ScriptedProvider {
    fn instance_aliases(&self) -> Vec<String> {
        vec![ALIAS.to_owned()]
    }

    fn resolve(&self, instance_alias: &str) -> Option<ResolvedExecutionInstance> {
        (instance_alias == ALIAS).then(|| self.instance.clone())
    }

    fn open_input(
        &self,
        _instance_alias: &str,
    ) -> DeviceResult<OpenedBackend<Box<dyn InputBackend>>> {
        self.script
            .lock()
            .expect("script")
            .opened
            .push(BackendOpenEntry::Input);
        let backend: Box<dyn InputBackend> = Box::new(ScriptedInput {
            script: Arc::clone(&self.script),
        });
        Ok(OpenedBackend::unobserved(backend, BackendOpenEntry::Input))
    }

    fn open_capture(
        &self,
        _instance_alias: &str,
        _memory: Option<&FrameMemoryBudget>,
    ) -> DeviceResult<OpenedBackend<Box<dyn CaptureBackend>>> {
        self.script
            .lock()
            .expect("script")
            .opened
            .push(BackendOpenEntry::Capture);
        Err(DeviceError::fatal("no press here takes a frame"))
    }

    fn control_application(
        &self,
        _witness: &FencedWrite,
        _instance_alias: &str,
        _action: ApplicationLifecycleAction,
    ) -> DeviceResult<()> {
        Err(DeviceError::fatal("no test here controls an application"))
    }
}

/// The window's check: it lets every press go and keeps the plans it was asked about, `None` once
/// the input backend is there and the plan's length just before the press.
#[derive(Default)]
struct Window(Mutex<Vec<Option<Duration>>>);

impl InputOperationCheck for Window {
    fn check(&self, _phase: InputCheckPhase) -> DeviceResult<Duration> {
        Ok(Duration::from_secs(5))
    }

    fn before_press(&self, planned: Option<Duration>) -> DeviceResult<()> {
        self.0.lock().expect("plans").push(planned);
        Ok(())
    }
}

/// A scheduler-shaped step witness of `instance`'s lease.
#[cfg(test)]
fn step_witness(instance: InstanceId) -> Arc<FencedWrite> {
    let issuer = IdentifierIssuer::new().expect("ids");
    Arc::new(actingcommand_contract::issue_fenced_write(
        actingcommand_contract::LeaseToken::new(
            *issuer.mint_owner_epoch().expect("epoch").transport(),
            *issuer.mint_lease_id().expect("lease").transport(),
            instance,
            *issuer.mint_holder_id().expect("holder").transport(),
            100,
        )
        .expect("test step token"),
        1,
        std::num::NonZeroU64::new(1).expect("step"),
        actingcommand_contract::FencedWritePurpose::Business,
    ))
}

struct Bench {
    kernel: ExecutionKernel,
    script: Arc<Mutex<Script>>,
    instance: InstanceId,
}

impl Bench {
    /// The instance on `ON`, nothing opened yet.
    fn new() -> Self {
        let instance = *IdentifierIssuer::new()
            .expect("issuer")
            .mint_instance_id()
            .expect("instance")
            .transport();
        let script = Arc::new(Mutex::new(Script {
            screen: ON,
            plain: false,
            read_fails: false,
            opened: Vec::new(),
            pressed: Vec::new(),
            closed: 0,
        }));
        Self {
            kernel: ExecutionKernel::new(Arc::new(ScriptedProvider {
                instance: ResolvedExecutionInstance::new(instance, "scripted"),
                script: Arc::clone(&script),
            })),
            script,
            instance,
        }
    }

    /// Never held across a call of the kernel, whose input takes it on the session's thread.
    fn script(&self) -> MutexGuard<'_, Script> {
        self.script.lock().expect("script")
    }

    fn read(&self) -> ExecutionKernelResult<(InputScreenRead, CaptureGeometrySessionRef)> {
        self.kernel.read_input_screen(ALIAS, ())
    }

    fn press(
        &self,
        reader: &CaptureGeometrySessionRef,
        action: InputAction,
        window: &Arc<Window>,
    ) -> ExecutionKernelResult<ExecutionInputOutcome> {
        let action = self.kernel.prepare_input(action).expect("the plan");
        self.kernel.input_on_screen(
            reader,
            action,
            SCREEN,
            Arc::clone(window) as Arc<dyn InputOperationCheck>,
            step_witness(self.instance),
            (),
        )
    }

    /// The session goes on: it is there, not to be closed, and its input was never closed.
    fn assert_session_kept(&self) {
        assert!(self.kernel.has_session(self.instance).expect("sessions"));
        assert!(
            !self
                .kernel
                .session_needs_close(self.instance)
                .expect("sessions")
        );
        assert_eq!(self.script().closed, 0);
    }
}

// The read opens the input backend alone, tells that open with the session's generation, and answers
// its screen; a second read opens nothing. The capture is never opened.
#[test]
fn screen_press_k1_the_screen_is_read_through_the_input_backend_alone() {
    let bench = Bench::new();
    let (first, _) = bench.read().expect("the screen");
    assert_eq!(first.screen, ON);
    let opens = first
        .backend_open_observations
        .iter()
        .map(|observation| {
            (
                observation.report.entry,
                observation.report.session_generation,
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(opens, [(BackendOpenEntry::Input, 1)]);

    let turned = InputScreenState {
        rotation: Some(CaptureRotation::R270),
        ..ON
    };
    bench.script().screen = turned;
    let (second, _) = bench.read().expect("the screen again");
    assert_eq!(second.screen, turned, "asked anew");
    assert!(second.backend_open_observations.is_empty());
    assert_eq!(bench.script().opened, [BackendOpenEntry::Input]);
    assert!(bench.script().pressed.is_empty());
    bench.assert_session_kept();
    bench.kernel.close().expect("the kernel closes");
}

// A press with no frame goes through the session that read the screen: no capture is opened for it, and
// the window is asked once the backend is there and again with the plan's length.
#[test]
fn screen_press_k2_a_press_needs_no_frame() {
    let bench = Bench::new();
    let (_, reader) = bench.read().expect("the screen");
    let window = Arc::new(Window::default());
    let outcome = bench.press(&reader, TAP, &window).expect("the press");
    assert!(outcome.backend_open_observations.is_empty());
    assert_eq!(bench.script().pressed, [TAP]);
    assert_eq!(bench.script().opened, [BackendOpenEntry::Input]);
    assert_eq!(
        *window.0.lock().expect("plans"),
        [None, Some(PLANNED)],
        "the window's two looks"
    );
    bench.kernel.close().expect("the kernel closes");
}

// Another size, half a turn and another display each press nothing. The failure says which part
// differs, with the screen as it was read; it is a refusal that holds nothing, so the session stays
// open, no close is asked for, and the next press goes through the same session.
#[test]
fn screen_press_k3_another_screen_presses_nothing_and_keeps_the_session() {
    let bench = Bench::new();
    let (_, reader) = bench.read().expect("the screen");
    let window = Arc::new(Window::default());
    for (now, part) in [
        (
            InputScreenState { height: 320, ..ON },
            InputScreenPart::Size,
        ),
        (
            InputScreenState {
                rotation: Some(CaptureRotation::R270),
                ..ON
            },
            InputScreenPart::Rotation,
        ),
        (
            InputScreenState {
                display_id: Some(2),
                main_display: false,
                ..ON
            },
            InputScreenPart::Display,
        ),
    ] {
        bench.script().screen = now;
        let error = bench
            .press(&reader, TAP, &window)
            .expect_err("another screen");
        assert_eq!(
            error.failure_context().input_screen_change(),
            Some(InputScreenChange { part, now })
        );
        assert!(error.input_refused_holding_nothing(), "{part:?}");
        assert_eq!(error.instance_id(), Some(bench.instance), "{part:?}");
        assert!(bench.script().pressed.is_empty(), "{part:?}");
        bench.assert_session_kept();
    }
    bench.script().screen = ON;
    bench
        .press(&reader, TAP, &window)
        .expect("through the same session");
    assert_eq!(bench.script().pressed, [TAP]);
    assert_eq!(bench.script().opened, [BackendOpenEntry::Input]);
    bench.assert_session_kept();
    bench.kernel.close().expect("the kernel closes");
}

// The session that read the screen was closed: nothing is pressed and no backend is opened for the
// press, neither while there is no session nor once another one is there; only a new read names that.
#[test]
fn screen_press_k4_only_the_session_that_read_the_screen_is_pressed_through() {
    let bench = Bench::new();
    let (_, gone) = bench.read().expect("the screen");
    bench
        .kernel
        .close_instance(bench.instance, DeviceCloseAuthority::LocalOnly)
        .expect("the session closes");
    let window = Arc::new(Window::default());
    let refused = || {
        let error = bench
            .press(&gone, TAP, &window)
            .expect_err("its session is gone");
        assert_eq!(
            error.code().as_str(),
            ExecutionKernelCode::ExecutionSessionClosed.as_str()
        );
        assert!(error.input_refused_holding_nothing());
        assert_eq!(error.failure_context().input_screen_change(), None);
        assert!(bench.script().pressed.is_empty());
    };
    refused();
    assert!(!bench.kernel.has_session(bench.instance).expect("sessions"));
    assert_eq!(bench.script().opened, [BackendOpenEntry::Input]);

    let (_, reader) = bench.read().expect("the screen of the next session");
    assert_eq!(bench.script().opened, [BackendOpenEntry::Input; 2]);
    refused();
    bench
        .press(&reader, TAP, &window)
        .expect("through the session that read it");
    assert_eq!(bench.script().pressed, [TAP]);
    bench.kernel.close().expect("the kernel closes");
}

// A backend that knows no named screen refuses the read and the press, and a drag's plan is refused by
// the kernel, each before anything is sent and with the session kept.
#[test]
fn screen_press_k5_what_no_backend_performs_so_is_refused_unsent() {
    let bench = Bench::new();
    let (_, reader) = bench.read().expect("the screen");
    let window = Arc::new(Window::default());
    let drag = InputAction::SingleTouchDragWithPauseAndBrakeV1 {
        x1: 10,
        y1: 20,
        x2: 100,
        y2: 20,
        drag_duration_ms: 200,
        pause_ms: 100,
        x3: 100,
        y3: 20,
        brake_duration_ms: 0,
    };
    let error = bench.press(&reader, drag, &window).expect_err("a drag");
    assert!(error.input_refused_holding_nothing());

    bench.script().plain = true;
    let error = bench.read().map(|_| ()).expect_err("no screen to read");
    assert!(error.input_refused_holding_nothing());
    let error = bench.press(&reader, TAP, &window).expect_err("no press");
    assert!(error.input_refused_holding_nothing());
    assert_eq!(error.failure_context().input_screen_change(), None);
    assert!(bench.script().pressed.is_empty());
    bench.assert_session_kept();
    bench.kernel.close().expect("the kernel closes");
}

// A read that fails keeps the session for its owner's close, as a failed input does: a read that comes
// before that close is refused and takes no backend from the owner, whose close then closes the input.
#[test]
fn screen_press_k6_a_failed_read_leaves_the_session_to_its_owners_close() {
    let bench = Bench::new();
    bench.script().read_fails = true;
    let error = bench.read().map(|_| ()).expect_err("the read fails");
    assert!(!error.input_refused_holding_nothing());
    assert_eq!(
        error.failure_context().backend_open_observations().len(),
        1,
        "the open it took is told"
    );
    assert!(
        bench
            .kernel
            .session_needs_close(bench.instance)
            .expect("sessions")
    );
    let pending = bench.read().map(|_| ()).expect_err("its owner closes it");
    assert_eq!(
        pending.code().as_str(),
        ExecutionKernelCode::ExecutionSessionClosePending.as_str()
    );
    assert_eq!(bench.script().closed, 0);
    bench
        .kernel
        .close_instance(bench.instance, DeviceCloseAuthority::LocalOnly)
        .expect("the owner's close");
    assert_eq!(bench.script().closed, 1);
    bench.kernel.close().expect("the kernel closes");
}

// Whether the session that read the screen can still be pressed through is told from memory, nothing
// opened or asked for it. A refused press leaves it so. Another work's failed capture does not: the
// session is there and holds its input, yet waits for its owner's close. Nor is it once that close
// went through, when another session is there, or when the kernel is closed.
#[test]
fn screen_press_k7_whether_the_reader_can_still_be_pressed_through_is_told() {
    let bench = Bench::new();
    let usable = |reader: &CaptureGeometrySessionRef| {
        bench
            .kernel
            .screen_session_usable(reader)
            .expect("the sessions")
    };
    let (_, reader) = bench.read().expect("the screen");
    assert!(usable(&reader));
    bench.script().screen = InputScreenState { height: 320, ..ON };
    bench
        .press(&reader, TAP, &Arc::new(Window::default()))
        .expect_err("another screen");
    assert!(usable(&reader), "a refused press keeps it");

    bench
        .kernel
        .capture_retained(ALIAS)
        .expect_err("another work's capture fails");
    assert!(
        bench
            .kernel
            .has_owned_resources(bench.instance)
            .expect("the sessions")
    );
    assert!(!usable(&reader), "it waits for its owner's close");
    bench
        .kernel
        .close_instance(bench.instance, DeviceCloseAuthority::LocalOnly)
        .expect("the owner's close");
    assert!(!usable(&reader), "it is gone");

    let (_, next) = bench.read().expect("the screen of the next session");
    assert!(usable(&next));
    assert!(!usable(&reader), "another session is there");
    assert_eq!(
        bench.script().opened,
        [
            BackendOpenEntry::Input,
            BackendOpenEntry::Capture,
            BackendOpenEntry::Input,
        ],
        "the question opened nothing"
    );
    bench.kernel.close().expect("the kernel closes");
    assert!(!usable(&next), "the kernel is closed");
}

/// Closes the instance's session as it is dropped. The kernel drops what its caller holds over the
/// registration once it found the session a press names, and before it gives that one the press.
struct ClosesOnceFound<'a>(&'a Bench);

impl Drop for ClosesOnceFound<'_> {
    fn drop(&mut self) {
        self.0
            .kernel
            .close_instance(self.0.instance, DeviceCloseAuthority::LocalOnly)
            .expect("the session closes");
    }
}

// The session that read the screen is still there as the kernel looks for it and closed as the press
// comes to it: refused as where it was gone before, in the same code and with the same mark, the window
// not asked, the step given back, nothing pressed and no other session opened.
#[test]
fn screen_press_k9_a_session_that_closes_once_it_was_found_presses_nothing() {
    let bench = Bench::new();
    let (_, reader) = bench.read().expect("the screen");
    let window = Arc::new(Window::default());
    let step = step_witness(bench.instance);
    let error = bench
        .kernel
        .input_on_screen(
            &reader,
            bench.kernel.prepare_input(TAP).expect("the plan"),
            SCREEN,
            Arc::clone(&window) as Arc<dyn InputOperationCheck>,
            Arc::clone(&step),
            ClosesOnceFound(&bench),
        )
        .expect_err("it closed just then");
    assert_eq!(
        error.code().as_str(),
        ExecutionKernelCode::ExecutionSessionClosed.as_str()
    );
    assert!(error.input_refused_holding_nothing());
    assert_eq!(error.failure_context().input_screen_change(), None);
    assert_eq!(error.instance_id(), Some(bench.instance));
    assert_eq!(Arc::strong_count(&step), 1, "the step is the caller's");
    assert!(window.0.lock().expect("plans").is_empty());
    assert!(bench.script().pressed.is_empty());
    assert_eq!(bench.script().closed, 1, "by that close alone");
    assert_eq!(bench.script().opened, [BackendOpenEntry::Input]);
    assert!(!bench.kernel.has_session(bench.instance).expect("sessions"));
    bench.kernel.close().expect("the kernel closes");
}

// A press that meets its session waiting for its owner's close is refused and presses nothing, the
// window not asked and the step given back before the answer. No backend is closed for it, however
// often it comes: the owner's close finds the input there and closes it, once.
#[test]
fn screen_press_k8_a_press_on_a_session_waiting_for_its_close_leaves_the_close_to_its_owner() {
    let bench = Bench::new();
    let (_, reader) = bench.read().expect("the screen");
    bench.script().read_fails = true;
    bench.read().map(|_| ()).expect_err("another read fails");

    let window = Arc::new(Window::default());
    let step = step_witness(bench.instance);
    for _ in 0..2 {
        let error = bench
            .kernel
            .input_on_screen(
                &reader,
                bench.kernel.prepare_input(TAP).expect("the plan"),
                SCREEN,
                Arc::clone(&window) as Arc<dyn InputOperationCheck>,
                Arc::clone(&step),
                (),
            )
            .expect_err("its owner closes it");
        assert_eq!(
            error.code().as_str(),
            ExecutionKernelCode::ExecutionSessionClosePending.as_str()
        );
        assert!(error.input_refused_holding_nothing());
        assert_eq!(error.failure_context().input_screen_change(), None);
        assert_eq!(error.instance_id(), Some(bench.instance));
        assert_eq!(Arc::strong_count(&step), 1, "the step is the caller's");
    }
    assert!(window.0.lock().expect("plans").is_empty());
    assert!(bench.script().pressed.is_empty());
    assert_eq!(bench.script().closed, 0, "the input is left to its owner");
    assert!(
        bench
            .kernel
            .session_needs_close(bench.instance)
            .expect("the sessions")
    );
    bench
        .kernel
        .close_instance(bench.instance, DeviceCloseAuthority::LocalOnly)
        .expect("the owner's close");
    assert_eq!(bench.script().closed, 1);
    bench.kernel.close().expect("the kernel closes");
}
