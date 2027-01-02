// SPDX-License-Identifier: AGPL-3.0-only

//! Since 0.12.206 (`contracts/device-binding.md`, "A press on a named screen"): the device registry's
//! part of a window's press with no frame. The registry hands the kernel each input wrapped in
//! `DeviceRegistryInputDiagnosticBackend`, whose trait would answer both new methods with a refusal of
//! its own; the screen read and the press reach the wrapped input, and its answers come back.
//! Nothing here opens a backend, sleeps or reads a clock.

use super::*;
use actingcommand_contract::{CaptureRotation, InputAction};
use actingcommand_device::{
    DeviceCloseAuthority, DeviceResourceCloseOutcome, InputCheckPhase, InputExecutionContext,
    InputOperationCheck, InputScreen, InputScreenChange, InputScreenPart, InputScreenState,
};

/// What the press's check answers is left of its deadline; the wrapped input reports it back.
const REMAINING: Duration = Duration::from_millis(4_630);

struct Window;

impl InputOperationCheck for Window {
    fn check(&self, _phase: InputCheckPhase) -> DeviceResult<Duration> {
        Ok(REMAINING)
    }
}

const SCREEN: InputScreen = InputScreen {
    width: 400,
    height: 300,
    rotation: Some(CaptureRotation::R90),
};

const ANSWERED: InputScreenState = InputScreenState {
    width: 400,
    height: 300,
    rotation: Some(CaptureRotation::R90),
    display_id: Some(0),
    main_display: true,
};

/// One press the wrapped input was handed: its action, its screen and what its check answered.
type Press = (InputAction, InputScreen, Duration);

/// The wrapped input: on `now`, or unable to read it, it records each press it is handed.
struct ScreenInput {
    now: Option<InputScreenState>,
    presses: Arc<Mutex<Vec<Press>>>,
}

fn not_sent() -> DeviceError {
    DeviceError::fatal("this test presses on a named screen alone")
}

impl InputBackend for ScreenInput {
    fn read_screen(&mut self) -> DeviceResult<InputScreenState> {
        self.now
            .ok_or_else(|| DeviceError::transient("no screen answered"))
    }

    fn press_on_screen(
        &mut self,
        _witness: &FencedWrite,
        action: &InputAction,
        screen: InputScreen,
        context: &InputExecutionContext,
    ) -> DeviceResult<()> {
        let now = self.read_screen()?;
        if let Some(change) = screen.changed(now) {
            return Err(DeviceError::transient("another screen").with_input_screen_change(change));
        }
        let remaining = context.check.check(InputCheckPhase::Continue)?;
        self.presses
            .lock()
            .expect("presses")
            .push((action.clone(), screen, remaining));
        Ok(())
    }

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
        Err(not_sent())
    }
}

/// A scheduler-shaped step witness for driving the press directly.
#[cfg(test)]
fn step_witness() -> FencedWrite {
    let issuer = actingcommand_contract::IdentifierIssuer::new().expect("ids");
    actingcommand_contract::issue_fenced_write(
        actingcommand_contract::LeaseToken::new(
            *issuer.mint_owner_epoch().expect("epoch").transport(),
            *issuer.mint_lease_id().expect("lease").transport(),
            *issuer.mint_instance_id().expect("instance").transport(),
            *issuer.mint_holder_id().expect("holder").transport(),
            100,
        )
        .expect("test step token"),
        1,
        std::num::NonZeroU64::new(1).expect("step"),
        actingcommand_contract::FencedWritePurpose::Business,
    )
}

/// The registry's input around one that is on `now`, and the presses the inner one is handed.
fn registry_input(
    now: Option<InputScreenState>,
) -> (DeviceRegistryInputDiagnosticBackend, Arc<Mutex<Vec<Press>>>) {
    let presses = Arc::new(Mutex::new(Vec::new()));
    let input = DeviceRegistryInputDiagnosticBackend::new(
        Box::new(ScreenInput {
            now,
            presses: Arc::clone(&presses),
        }),
        TouchBackendChoice::Acipb,
    );
    (input, presses)
}

fn press(backend: &mut dyn InputBackend, action: &InputAction) -> DeviceResult<()> {
    let context = InputExecutionContext {
        geometry: None,
        check: Arc::new(Window),
    };
    backend.press_on_screen(&step_witness(), action, SCREEN, &context)
}

// The read answers the wrapped input's screen, and a press reaches it with its action, the screen it is
// for and its window's check.
#[test]
fn screen_press_h1_the_registry_input_hands_the_read_and_the_press_on() {
    let (mut input, presses) = registry_input(Some(ANSWERED));
    let backend: &mut dyn InputBackend = &mut input;
    assert_eq!(backend.read_screen().expect("the screen"), ANSWERED);
    let action = InputAction::LongTap {
        x: 10,
        y: 20,
        duration_ms: 30,
    };
    press(backend, &action).expect("the press");
    assert_eq!(
        *presses.lock().expect("presses"),
        [(action, SCREEN, REMAINING)]
    );
}

// A refused press comes back with the part that differs, the screen as it was read and its mark as a
// refusal that holds nothing; a failed read is none. Each names the operation it was.
#[test]
fn screen_press_h2_a_refusal_keeps_what_was_read_through_the_registry_input() {
    let turned = InputScreenState {
        rotation: Some(CaptureRotation::R270),
        ..ANSWERED
    };
    let (mut input, presses) = registry_input(Some(turned));
    let error =
        press(&mut input, &InputAction::Tap { x: 10, y: 20 }).expect_err("turned by half a turn");
    assert_eq!(
        error.input_screen_change(),
        Some(InputScreenChange {
            part: InputScreenPart::Rotation,
            now: turned,
        })
    );
    assert!(error.input_unsupported());
    assert!(presses.lock().expect("presses").is_empty());
    let operation = |error: &DeviceError| {
        error
            .diagnostic_context()
            .expect("the operation")
            .operation()
            .as_str()
    };
    assert_eq!(operation(&error), "input_tap");

    let (mut input, _) = registry_input(None);
    let error = input.read_screen().expect_err("no screen");
    assert_eq!(operation(&error), "input_screen");
    assert!(!error.input_unsupported());
    assert_eq!(error.input_screen_change(), None);
}
