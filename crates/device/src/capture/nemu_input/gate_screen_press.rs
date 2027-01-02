// SPDX-License-Identifier: AGPL-3.0-only

//! Since 0.12.206 (`contracts/device-binding.md`, "A press on a named screen"): the Nemu input's
//! gestures on the screen their caller names, with no frame, and its read of that screen, on HS-4's
//! fake device (`super::gate_hs4`), by the functions alone and through a paired session's view and
//! worker. Nothing here loads the vendor library (the last test's worker is given one of the
//! system's), sleeps or reads a clock.

use super::gate_hs4::{
    Call, DISPLAY, FakeDevice, HEIGHT, MAIN_DISPLAY, WIDTH, context, input_config, running,
};
use super::*;
use crate::{InputScreenChange, InputScreenPart};

/// The fake device's main display, as a window's video shows it.
const SCREEN: InputScreen = InputScreen {
    width: WIDTH,
    height: HEIGHT,
    rotation: None,
};

/// How long the presses here hold.
const HOLD_MS: u64 = 800;

/// A device whose application shows on the main display.
fn on_the_main_display() -> FakeDevice {
    let mut device = FakeDevice::new();
    device.package_display = MAIN_DISPLAY;
    device
}

/// What the device answers while it is `width` x `height` on its display `display`.
fn answered(width: u32, height: u32, display: i32) -> InputScreenState {
    InputScreenState {
        width,
        height,
        rotation: None,
        display_id: u32::try_from(display).ok(),
        main_display: display == MAIN_DISPLAY,
    }
}

/// A long tap at (120, 80) on `screen`, with no frame.
fn press(device: &mut FakeDevice, screen: InputScreen) -> DeviceResult<()> {
    perform_on_screen(
        device,
        &long_tap_events((120, 80), HOLD_MS),
        screen,
        &context(None),
        &running(),
    )
}

const PRESSED: [Call; 3] = [Call::Down(120, 80), Call::Wait(HOLD_MS), Call::Up];

/// The press on `SCREEN` while the device's screen is another: refused for `change`, nothing called
/// on the device, its contact never started, and nothing held, so the session goes on.
fn assert_refused(device: &mut FakeDevice, screen: InputScreen, change: InputScreenChange) {
    let error = press(device, screen).expect_err("another screen");
    assert_eq!(error.input_screen_change(), Some(change));
    assert!(error.input_unsupported(), "{change:?}");
    assert_eq!(error.resource_quiescence(), None, "{change:?}");
    assert!(device.calls.is_empty(), "{change:?}: {:?}", device.calls);
    assert_eq!(device.input().contact, Contact::NotStarted, "{change:?}");
}

// A tap, a long tap and a swipe need no frame: each is the one contact it is on a frame, on the
// display the video shows, the tap held as long as the pair's tap. Without an application (no
// display of its own) the main display is that one too. Every other input is refused before
// anything is sent.
#[test]
fn screen_press_nemu_1_a_gesture_without_a_frame_presses_on_the_screen_it_names() {
    let hold = Duration::from_millis(87);
    let events = |action: InputAction| screen_events(&action, hold).expect("a gesture");
    let tap = events(InputAction::Tap { x: 120, y: 80 });
    assert_eq!(
        tap,
        [
            SegmentedSwipeEvent::Down((120, 80)),
            SegmentedSwipeEvent::Hold(87),
            SegmentedSwipeEvent::Up,
        ]
    );
    let long_tap = events(InputAction::LongTap {
        x: 120,
        y: 80,
        duration_ms: HOLD_MS,
    });
    assert_eq!(long_tap, long_tap_events((120, 80), HOLD_MS));
    let swipe = events(InputAction::Swipe {
        x1: 40,
        y1: 200,
        x2: 340,
        y2: 120,
        duration_ms: 300,
    });
    assert_eq!(
        swipe,
        crate::input::linear_swipe_events((40, 200), (340, 120), 300)
    );
    for package_display in [MAIN_DISPLAY, -1] {
        for events in [&tap, &long_tap, &swipe] {
            let mut device = on_the_main_display();
            device.package_display = package_display;
            perform_on_screen(&mut device, events, SCREEN, &context(None), &running())
                .expect("the gesture");
            assert!(matches!(device.calls.first(), Some(Call::Down(..))));
            assert_eq!(device.calls.last(), Some(&Call::Up));
            assert!(
                device
                    .touched_displays
                    .iter()
                    .all(|display| *display == MAIN_DISPLAY)
            );
            assert_eq!(device.input().contact, Contact::Released);
        }
    }
    for action in [
        InputAction::Key {
            key: "back".to_owned(),
        },
        InputAction::Text {
            text: "neutral".to_owned(),
        },
        InputAction::Reset,
    ] {
        let error = screen_events(&action, hold).expect_err("no gesture");
        assert!(error.input_unsupported(), "{action:?}");
        assert_eq!(error.input_screen_change(), None, "{action:?}");
    }
}

// A screen of another size, turned a quarter among them, and a rotation Nemu cannot confirm: nothing
// is pressed, and the same session presses on the screen as it is now.
#[test]
fn screen_press_nemu_2_a_screen_of_another_size_presses_nothing_and_keeps_the_session() {
    for (width, height) in [(WIDTH, HEIGHT + 1), (HEIGHT, WIDTH)] {
        let mut device = on_the_main_display();
        device.size = (width, height);
        assert_refused(
            &mut device,
            SCREEN,
            InputScreenChange {
                part: InputScreenPart::Size,
                now: answered(width, height, MAIN_DISPLAY),
            },
        );
        let now = InputScreen {
            width,
            height,
            rotation: None,
        };
        press(&mut device, now).expect("on the screen as it is now");
        assert_eq!(device.calls, PRESSED);
    }
    assert_refused(
        &mut on_the_main_display(),
        InputScreen {
            rotation: Some(CaptureRotation::R90),
            ..SCREEN
        },
        InputScreenChange {
            part: InputScreenPart::Rotation,
            now: answered(WIDTH, HEIGHT, MAIN_DISPLAY),
        },
    );
}

// The application shows on a display of its own, which the video does not: nothing is pressed
// there, whatever its size, and once it is back on the main display the same session presses.
#[test]
fn screen_press_nemu_3_an_application_on_another_display_presses_nothing() {
    for size in [(WIDTH, HEIGHT), (WIDTH, HEIGHT + 1)] {
        let mut device = FakeDevice::new();
        device.size = size;
        assert_refused(
            &mut device,
            SCREEN,
            InputScreenChange {
                part: InputScreenPart::Display,
                now: answered(size.0, size.1, DISPLAY),
            },
        );
    }
    let mut device = FakeDevice::new();
    press(&mut device, SCREEN).expect_err("on another display");
    device.package_display = MAIN_DISPLAY;
    press(&mut device, SCREEN).expect("back on the main display");
    assert_eq!(device.calls, PRESSED);
    assert_eq!(device.touched_displays, [MAIN_DISPLAY; 2]);
}

/// A window whose last word, just before the press, is no.
struct Ended;

impl InputOperationCheck for Ended {
    fn check(&self, _phase: InputCheckPhase) -> DeviceResult<Duration> {
        Ok(Duration::from_secs(5))
    }

    fn before_press(&self, planned: Option<Duration>) -> DeviceResult<()> {
        assert_eq!(planned, Some(Duration::from_millis(HOLD_MS)));
        Err(DeviceError::input_check_stopped(
            InputCheckStop::Cancelled,
            "window ended",
        ))
    }
}

// The window has its last word with the plan's own length, as on a frame. A contact that may still
// be down is never told as a changed screen: it is unconfirmed, and the session closes.
#[test]
fn screen_press_nemu_4_the_windows_last_word_and_an_unresolved_contact_stop_it_as_on_a_frame() {
    let mut device = on_the_main_display();
    let ended = InputExecutionContext {
        geometry: None,
        check: Arc::new(Ended),
    };
    let error = perform_on_screen(
        &mut device,
        &long_tap_events((120, 80), HOLD_MS),
        SCREEN,
        &ended,
        &running(),
    )
    .expect_err("the window ended");
    assert_eq!(error.input_check_stop(), Some(InputCheckStop::Cancelled));
    assert!(device.calls.is_empty(), "{:?}", device.calls);

    for contact in [Contact::MayBeDown, Contact::UpAttempted] {
        let mut device = FakeDevice::new();
        device.input.as_mut().expect("the paired input").contact = contact;
        let error = press(&mut device, SCREEN).expect_err("an unresolved contact");
        assert_eq!(
            error.resource_quiescence(),
            Some(DeviceResourceQuiescence::Unconfirmed),
            "{contact:?}"
        );
        assert_eq!(error.input_screen_change(), None, "{contact:?}");
        assert!(device.calls.is_empty(), "{contact:?}: {:?}", device.calls);
    }
}

// The read answers the display the session addresses now: its size, no rotation, and whether the
// video shows it.
#[test]
fn screen_press_nemu_5_the_read_says_which_display_and_what_size() {
    for (package_display, display) in [
        (DISPLAY, DISPLAY),
        (MAIN_DISPLAY, MAIN_DISPLAY),
        (-1, MAIN_DISPLAY),
    ] {
        let mut device = FakeDevice::new();
        device.package_display = package_display;
        assert_eq!(
            read_display(&mut device).expect("the screen"),
            answered(WIDTH, HEIGHT, display)
        );
        assert!(device.calls.is_empty());
    }
}

// Beside it the way on a frame is as it was: it presses on the application's own display, needs its
// frame, and a changed size is its own refusal, without the new words.
#[test]
fn screen_press_nemu_6_the_way_on_a_frame_is_as_it_was() {
    let events = long_tap_events((120, 80), HOLD_MS);
    let mut device = FakeDevice::new();
    let frame = device.frame();
    perform_events(&mut device, &events, &context(Some(frame)), &running()).expect("on its frame");
    assert_eq!(device.calls, PRESSED);
    assert_eq!(device.touched_displays, [DISPLAY; 2]);

    let mut unframed = FakeDevice::new();
    let error = perform_events(&mut unframed, &events, &context(None), &running())
        .expect_err("it needs its frame");
    assert_eq!(
        error.message(),
        "Nemu input requires the committed source frame"
    );

    let mut device = FakeDevice::new();
    let frame = device.frame();
    device.size = (WIDTH, HEIGHT + 1);
    let error = perform_events(&mut device, &events, &context(Some(frame)), &running())
        .expect_err("another size");
    assert_eq!(
        error.message(),
        "Nemu input frame target or geometry changed"
    );
    assert_eq!(error.input_screen_change(), None);
    assert!(!error.input_unsupported());
    assert!(device.calls.is_empty(), "{:?}", device.calls);
}

/// A scheduler-shaped step witness, test-only like the device crate's other gates' own.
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

/// The input view of a paired session with `worker`, or of a closed one. `closed`: as far as the
/// session knows it is closed already, so that nothing waits for its worker at the end.
fn view_of(worker: Option<NemuIpcWorker>, closed: bool) -> NemuInputView {
    let config = input_config();
    NemuInputView {
        typing: NemuTyping::new(&config),
        owner: Arc::new(NemuIpcSession {
            backend: Mutex::new(NemuIpcBackend {
                worker,
                frame_width: WIDTH,
                frame_height: HEIGHT,
                vendor_stdio: Vec::new(),
                close_result: closed.then(|| Ok(DeviceResourceCloseOutcome::confirmed(0))),
            }),
            input_config: config,
            resources: Arc::new(crate::DeviceCloseOccurrence::default()),
        }),
        serial: "neutral".to_owned(),
        detached: false,
    }
}

/// A session's worker on `device`: it answers a read of the screen and a gesture on a named one by
/// the functions the worker on the vendor library runs for them, and nothing else, and ends with
/// the session.
fn worker(device: &Arc<Mutex<FakeDevice>>) -> NemuIpcWorker {
    let (tx, rx) = mpsc::channel();
    let poisoned = Arc::new(AtomicBool::new(false));
    let (device, stopped) = (Arc::clone(device), Arc::clone(&poisoned));
    let handle = thread::spawn(move || {
        while let Ok(command) = rx.recv() {
            let mut device = device.lock().expect("the fake device");
            match command {
                NemuIpcCommand::ReadScreen(response) => response
                    .send(read_display(&mut *device))
                    .expect("the view waits for the screen"),
                NemuIpcCommand::InputOnScreen {
                    events,
                    screen,
                    context,
                    response,
                } => response
                    .send(perform_on_screen(
                        &mut *device,
                        &events,
                        screen,
                        &context,
                        &stopped,
                    ))
                    .expect("the view waits for the gesture"),
                _ => panic!("a press on a named screen asks the session for nothing else"),
            }
        }
        Ok(())
    });
    NemuIpcWorker {
        tx,
        handle: Some(handle),
        timeout: Duration::from_millis(5_000),
        poisoned,
        close_result: Some(Ok(DeviceResourceCloseOutcome::confirmed(0))),
        resources: Arc::default(),
    }
}

// From the view to its session's worker and back. The read answers the display as it is each time. The
// gesture goes as the view planned it, the tap held as long as the pair's, on the screen it is for; its
// refusal comes back with what differs, and the same worker takes the next one. An input no named
// screen takes never reaches the worker, and a closed session's failure is no such refusal.
#[test]
fn screen_press_nemu_7_the_view_reads_and_presses_through_its_sessions_worker() {
    let witness = step_witness();
    let device = Arc::new(Mutex::new(on_the_main_display()));
    let lock = || device.lock().expect("the fake device");
    let mut view = view_of(Some(worker(&device)), true);
    let tap = InputAction::Tap { x: 120, y: 80 };
    assert_eq!(
        view.read_screen().expect("the screen"),
        answered(WIDTH, HEIGHT, MAIN_DISPLAY)
    );

    lock().package_display = DISPLAY;
    let elsewhere = answered(WIDTH, HEIGHT, DISPLAY);
    assert_eq!(view.read_screen().expect("the screen now"), elsewhere);
    let error = view
        .press_on_screen(&witness, &tap, SCREEN, &context(None))
        .expect_err("on another display");
    assert_eq!(
        error.input_screen_change(),
        Some(InputScreenChange {
            part: InputScreenPart::Display,
            now: elsewhere,
        })
    );
    assert!(error.input_unsupported());
    assert_eq!(error.resource_quiescence(), None);
    let error = view
        .press_on_screen(&witness, &InputAction::Reset, SCREEN, &context(None))
        .expect_err("no gesture");
    assert!(error.input_unsupported());
    assert!(lock().calls.is_empty());

    lock().package_display = MAIN_DISPLAY;
    let held = InputAction::LongTap {
        x: 120,
        y: 80,
        duration_ms: HOLD_MS,
    };
    for action in [&tap, &held] {
        view.press_on_screen(&witness, action, SCREEN, &context(None))
            .expect("through the same worker");
    }
    assert_eq!(
        lock().calls,
        [[Call::Down(120, 80), Call::Wait(50), Call::Up], PRESSED].concat()
    );

    let mut closed = view_of(None, true);
    let read = closed.read_screen().map(|_| ());
    let pressed = closed.press_on_screen(&witness, &tap, SCREEN, &context(None));
    for answer in [read, pressed] {
        let error = answer.expect_err("the session is closed");
        assert_eq!(error.message(), "Nemu session is closed");
        assert!(!error.input_unsupported());
    }
}

// The session's own worker, given a library of the system's that has none of the vendor's calls: the
// read and the gesture each reach that library through the worker's own commands, and each fails at the
// first call it lacks. That is no refusal of an input: the session closes, nothing having been connected.
#[cfg(windows)]
#[test]
fn screen_press_nemu_8_the_sessions_own_worker_asks_its_library_for_both() {
    let worker = NemuIpcWorker::spawn(
        PathBuf::from("neutral"),
        PathBuf::from("kernel32.dll"),
        1,
        MAIN_DISPLAY,
        Duration::from_millis(5_000),
        FakeDevice::new().input,
    );
    let mut view = view_of(Some(worker), false);
    let read = view.read_screen().map(|_| ());
    let pressed = view.press_on_screen(
        &step_witness(),
        &InputAction::Tap { x: 120, y: 80 },
        SCREEN,
        &context(None),
    );
    for answer in [read, pressed] {
        let error = answer.expect_err("not the vendor's library");
        assert!(
            error
                .message()
                .starts_with("Nemu IPC DLL is missing symbol nemu_connect"),
            "{error:?}"
        );
        assert!(!error.input_unsupported());
        assert_eq!(error.input_screen_change(), None);
    }
    view.owner
        .close_once(DeviceCloseAuthority::LocalOnly, None)
        .expect("nothing was connected");
}
