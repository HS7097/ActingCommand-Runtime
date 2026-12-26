// SPDX-License-Identifier: AGPL-3.0-only

//! The keys and the texts of the Nemu input (Workflow #463 KB-1's file; rewritten for 0.12.190, when
//! the library's own key calls gave way to the instance's adb).
//!
//! The view is the paired session's own input. Its session's worker answers for HS-4's fake device,
//! by the worker's own [`typing_display`]; its adb is a recorder that answers what a test gives it.
//! Nothing here loads the vendor library, starts a program, sleeps or reads a clock.
//!
//! - A key and a text are one `adb shell input` command each, to the instance's target, once the
//!   device answers: the back key as `adb_shell_input` sends it, another key by its code, a text
//!   quoted for the device's shell. A touch asks nothing of adb.
//! - Each command names the display the session addresses, and follows it when it changes; without
//!   one no command is sent.
//! - The back key, by any spelling of its code, is held to its step's frame as a touch is.
//! - A key of another spelling and a text `input text` cannot type as it is are the input
//!   capability's refusal, adb asked nothing.
//! - The step's check is asked before the device and again before the command: one that stops the
//!   input sends nothing, and the failure is the stop's.
//! - A command that fails is the input's failure, its text without the key or the text it carried.

use super::gate_hs4::{DISPLAY, FakeDevice, HEIGHT, MAIN_DISPLAY, WIDTH, input_config};
use super::typing::{InstanceAdb, TypingAdb};
use super::*;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

/// The adb argument of the default target.
const TARGET: &str = "127.0.0.1:16384";
/// What Nemu answers for a package that has no display.
const NO_DISPLAY: i32 = -1;

/// What the instance's adb was asked, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Asked {
    /// The device's state, and whether one connect was allowed.
    Device(String, bool),
    /// A command with an effect.
    Command(Vec<String>),
}

/// An adb that records what it is asked. `failing` answers each command as the instance's adb does
/// where the adb program is not there: with its own error, which names the command's arguments.
#[derive(Clone, Default)]
struct Recorder {
    asked: Rc<RefCell<Vec<Asked>>>,
    failing: bool,
}

impl TypingAdb for Recorder {
    fn ensure_device(
        &mut self,
        serial: &str,
        connect: bool,
        _timeout: Duration,
    ) -> DeviceResult<()> {
        self.asked
            .borrow_mut()
            .push(Asked::Device(serial.to_owned(), connect));
        Ok(())
    }

    fn write(
        &mut self,
        witness: &FencedWrite,
        args: &[&str],
        timeout: Duration,
    ) -> DeviceResult<()> {
        self.asked.borrow_mut().push(Asked::Command(
            args.iter().map(|arg| (*arg).to_owned()).collect(),
        ));
        if self.failing {
            let mut missing = InstanceAdb(AdbConfig {
                adb_path: "neutral-adb-that-is-not-there".to_owned(),
                ..AdbConfig::default()
            });
            return missing.write(witness, args, timeout);
        }
        Ok(())
    }
}

/// A step's check that answers one entry at each phase it is asked, then time left.
#[derive(Default)]
struct Answers(Mutex<VecDeque<DeviceResult<Duration>>>);

impl InputOperationCheck for Answers {
    fn check(&self, _phase: InputCheckPhase) -> DeviceResult<Duration> {
        self.0
            .lock()
            .expect("the check's answers")
            .pop_front()
            .unwrap_or(Ok(Duration::from_millis(5_000)))
    }
}

/// The context of a step's input with no frame, whose check gives `answers` first.
fn step(answers: impl IntoIterator<Item = DeviceResult<Duration>>) -> InputExecutionContext {
    InputExecutionContext {
        geometry: None,
        check: Arc::new(Answers(Mutex::new(answers.into_iter().collect()))),
    }
}

/// The device of a paired session, which the session's worker answers for.
type Device = Arc<Mutex<FakeDevice>>;

fn paired_device() -> Device {
    Arc::new(Mutex::new(FakeDevice::new()))
}

/// The context of a step's input on the frame `device` shows now.
fn on_frame(device: &Device) -> InputExecutionContext {
    InputExecutionContext {
        geometry: Some(device.lock().expect("the fake device").frame()),
        ..step([])
    }
}

/// A session's worker on `device`: it answers which display a key or a text goes to, as the worker
/// on the vendor library does, and nothing else, and ends with the session. It is closed as far as
/// the session knows, so that nothing waits for it at the end.
fn worker(device: &Device) -> NemuIpcWorker {
    let (tx, rx) = mpsc::channel();
    let poisoned = Arc::new(AtomicBool::new(false));
    let (device, stopped) = (Arc::clone(device), Arc::clone(&poisoned));
    let handle = thread::spawn(move || {
        while let Ok(command) = rx.recv() {
            let NemuIpcCommand::InputDisplay {
                on_frame,
                context,
                response,
            } = command
            else {
                panic!("a key and a text ask the session for their display alone");
            };
            let mut device = device.lock().expect("the fake device");
            let answer = typing_display(&mut *device, on_frame, &context, &stopped);
            response
                .send(answer)
                .expect("the view waits for the display");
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

/// The input of a paired session with `worker`, or of a closed one, its keys and texts through `adb`.
fn view_of(adb: &Recorder, worker: Option<NemuIpcWorker>) -> NemuInputView {
    let config = input_config();
    NemuInputView {
        typing: NemuTyping::through(&config, Box::new(adb.clone())),
        owner: Arc::new(NemuIpcSession {
            backend: Mutex::new(NemuIpcBackend {
                worker,
                frame_width: WIDTH,
                frame_height: HEIGHT,
                vendor_stdio: Vec::new(),
                close_result: Some(Ok(DeviceResourceCloseOutcome::confirmed(0))),
            }),
            input_config: config,
            resources: Arc::new(crate::DeviceCloseOccurrence::default()),
        }),
        serial: "neutral".to_owned(),
        detached: false,
    }
}

/// The input of a paired session on `device`.
fn view(adb: &Recorder, device: &Device) -> NemuInputView {
    view_of(adb, Some(worker(device)))
}

/// The input of a paired session that is closed.
fn closed_view(adb: &Recorder) -> NemuInputView {
    view_of(adb, None)
}

/// A scheduler-shaped step witness for driving a write method directly, test-only like the device
/// crate's other gates' own.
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

fn key_action(key: &str) -> InputAction {
    InputAction::Key {
        key: key.to_owned(),
    }
}

fn text_action(text: &str) -> InputAction {
    InputAction::Text {
        text: text.to_owned(),
    }
}

/// The device asked for, and no command.
fn no_command() -> [Asked; 1] {
    [Asked::Device(TARGET.to_owned(), true)]
}

/// The device asked for, then one `input` command of `word` with `argument` to `display`.
fn sent(display: i32, word: &str, argument: &str) -> [Asked; 2] {
    let display = display.to_string();
    [
        Asked::Device(TARGET.to_owned(), true),
        Asked::Command(
            [
                "-s",
                TARGET,
                "shell",
                "input",
                "-d",
                display.as_str(),
                word,
                argument,
            ]
            .map(str::to_owned)
            .to_vec(),
        ),
    ]
}

/// The failures of a text and a key by its code, each with no frame, and of the back key on
/// `frame`, none of which may be sent.
fn refused(
    input: &mut NemuInputView,
    witness: &FencedWrite,
    frame: &InputExecutionContext,
) -> [DeviceError; 3] {
    [
        input.text_with_check(witness, "neutral", &step([])),
        input.key_in_frame(witness, "66", &step([])),
        input.key_in_frame(witness, "back", frame),
    ]
    .map(|answer| answer.expect_err("nothing may be sent"))
}

// A key and a text go out as one `adb shell input` command each, to the instance's target and to the
// session's display. The back key by each of its spellings, its code with leading zeros included, is
// the command `adb_shell_input` sends it by but for that display.
#[test]
fn nemu_typing_a_key_and_a_text_are_one_adb_shell_input_command_each() {
    let witness = step_witness();
    for (key, argument) in [
        ("back", "KEYCODE_BACK"),
        ("4", "KEYCODE_BACK"),
        ("04", "KEYCODE_BACK"),
        ("004", "KEYCODE_BACK"),
        ("KEYCODE_BACK", "KEYCODE_BACK"),
        ("66", "66"),
        ("066", "66"),
        ("7", "7"),
    ] {
        let (adb, device) = (Recorder::default(), paired_device());
        view(&adb, &device)
            .key_in_frame(&witness, key, &on_frame(&device))
            .unwrap_or_else(|error| panic!("{key}: {error:?}"));
        assert_eq!(
            *adb.asked.borrow(),
            sent(DISPLAY, "keyevent", argument),
            "{key}"
        );
    }
    for (text, argument) in [
        ("AB12cd34EF", "'AB12cd34EF'"),
        ("a b", "'a%sb'"),
        (
            "it's $HOME; `x` \"y\" \\",
            r#"'it'\''s%s$HOME;%s`x`%s"y"%s\'"#,
        ),
        ("100% ok", "'100%%sok'"),
    ] {
        assert_eq!(
            NemuInputSupport::of(&text_action(text)),
            NemuInputSupport::WithoutFrame,
            "{text}"
        );
        let (adb, device) = (Recorder::default(), paired_device());
        view(&adb, &device)
            .text_with_check(&witness, text, &step([]))
            .unwrap_or_else(|error| panic!("{text}: {error:?}"));
        assert_eq!(
            *adb.asked.borrow(),
            sent(DISPLAY, "text", argument),
            "{text}"
        );
    }
}

// The touches keep the session's own channel: with that session closed each fails there, and adb is
// asked nothing. The back key still names its step's frame; a key by its code and a text need none.
#[test]
fn nemu_typing_a_touch_asks_nothing_of_adb() {
    let witness = step_witness();
    let adb = Recorder::default();
    let mut input = closed_view(&adb);
    let context = step([]);
    let drag = crate::prepare_segmented_swipe(crate::SegmentedSwipeAction {
        points: [(10, 200), (100, 200), (100, 100)],
        horizontal_duration_ms: 200,
        corner_hold_ms: 150,
        brake_distance_px: 100,
        brake_duration_ms: 200,
        slope_in: 2,
        slope_out: 0,
    })
    .expect("a segmented drag");
    for (touch, result) in [
        ("tap", input.tap_in_frame(&witness, 1, 2, &context)),
        (
            "long tap",
            input.long_tap_in_frame(&witness, 1, 2, 500, &context),
        ),
        (
            "swipe",
            input.swipe_in_frame(&witness, (1, 2), (30, 40), 200, &context),
        ),
        (
            "segmented drag",
            input.segmented_swipe_prepared_in_frame(&witness, &drag, &context),
        ),
        ("reset", input.reset_with_check(&witness, &context)),
    ] {
        let error = result.expect_err(touch);
        assert_eq!(error.message(), "Nemu session is closed", "{touch}");
    }
    assert!(adb.asked.borrow().is_empty(), "{:?}", adb.asked.borrow());

    for (action, support) in [
        (InputAction::Tap { x: 1, y: 2 }, NemuInputSupport::InFrame),
        (key_action("back"), NemuInputSupport::InFrame),
        (key_action("66"), NemuInputSupport::WithoutFrame),
        (InputAction::Reset, NemuInputSupport::WithoutFrame),
    ] {
        assert_eq!(NemuInputSupport::of(&action), support, "{action:?}");
    }
}

// Every command names the display the session addresses, the one its captures and its touches go to:
// the package's, whatever its number, and the main display where the package has none. It is looked
// up for each: when the package moves to another display, the next command goes there.
#[test]
fn nemu_typing_goes_to_the_display_the_session_addresses() {
    let witness = step_witness();
    for (package, main, expected) in [
        (DISPLAY, MAIN_DISPLAY, DISPLAY),
        (7, MAIN_DISPLAY, 7),
        (0, 3, 0),
        (NO_DISPLAY, MAIN_DISPLAY, MAIN_DISPLAY),
        (NO_DISPLAY, 3, 3),
    ] {
        let (adb, device) = (Recorder::default(), paired_device());
        {
            let mut device = device.lock().expect("the fake device");
            device.package_display = package;
            device.main_display = main;
            resolve_display(&mut *device, None).expect("the display of the frame");
        }
        let mut input = view(&adb, &device);
        input
            .text_with_check(&witness, "neutral", &step([]))
            .expect("a text");
        input
            .key_in_frame(&witness, "66", &step([]))
            .expect("a key by its code");
        input
            .key_in_frame(&witness, "back", &on_frame(&device))
            .expect("the back key on its frame");
        assert_eq!(
            *adb.asked.borrow(),
            [
                sent(expected, "text", "'neutral'"),
                sent(expected, "keyevent", "66"),
                sent(expected, "keyevent", "KEYCODE_BACK"),
            ]
            .concat(),
            "package {package}, main {main}"
        );
    }

    let (adb, device) = (Recorder::default(), paired_device());
    let mut input = view(&adb, &device);
    input
        .text_with_check(&witness, "a", &step([]))
        .expect("a text");
    device.lock().expect("the fake device").package_display = 5;
    input
        .text_with_check(&witness, "b", &step([]))
        .expect("a text after the package moved");
    assert_eq!(
        *adb.asked.borrow(),
        [sent(DISPLAY, "text", "'a'"), sent(5, "text", "'b'")].concat()
    );
}

// A session that cannot say which display it addresses (the lookup answers none that exists, or the
// session is closed) sends no command, not one without a display: the failure is the session's own,
// as a touch's there, and no refusal of the key or the text.
#[test]
fn nemu_typing_without_a_display_sends_no_command() {
    let witness = step_witness();
    let (adb, device) = (Recorder::default(), paired_device());
    let frame = on_frame(&device);
    {
        let mut device = device.lock().expect("the fake device");
        device.package_display = NO_DISPLAY;
        device.main_display = NO_DISPLAY;
    }
    for (mut input, why) in [
        (
            view(&adb, &device),
            "Nemu IPC main display id -1 is negative",
        ),
        (closed_view(&adb), "Nemu session is closed"),
    ] {
        for error in refused(&mut input, &witness, &frame) {
            assert_eq!(error.message(), why);
            assert!(!error.input_unsupported(), "{error:?}");
        }
        assert_eq!(
            *adb.asked.borrow(),
            [no_command(), no_command(), no_command()].concat(),
            "{why}: no command"
        );
        adb.asked.borrow_mut().clear();
    }
}

/// A change of the device after the frame of a step was taken.
type Change = fn(&mut FakeDevice);

// The back key, by any spelling of its code, is held to the frame its step decided on as a touch is:
// without a frame, on a frame of another display, of another size or of an earlier display
// generation, and while a finger may be down, no command is sent.
#[test]
fn nemu_typing_the_back_key_is_held_to_its_steps_frame() {
    let witness = step_witness();
    let changes: [(&str, Change); 4] = [
        ("another display", |device| device.package_display = 5),
        ("another size", |device| device.size = (WIDTH, HEIGHT + 1)),
        ("a later display generation", |device| {
            device
                .input
                .as_mut()
                .expect("the paired input")
                .invalidate()
                .expect("a new generation");
        }),
        ("a finger that may be down", |device| {
            device.input.as_mut().expect("the paired input").contact = Contact::MayBeDown;
        }),
    ];
    for key in ["back", "4", "04", "004", "KEYCODE_BACK"] {
        assert_eq!(
            NemuInputSupport::of(&key_action(key)),
            NemuInputSupport::InFrame,
            "{key}"
        );
        let (adb, device) = (Recorder::default(), paired_device());
        view(&adb, &device)
            .key_in_frame(&witness, key, &step([]))
            .expect_err("the back key needs its step's frame");
        assert_eq!(*adb.asked.borrow(), no_command(), "{key}, no frame");

        for (what, change) in changes {
            let (adb, device) = (Recorder::default(), paired_device());
            let frame = on_frame(&device);
            change(&mut device.lock().expect("the fake device"));
            let error = view(&adb, &device)
                .key_in_frame(&witness, key, &frame)
                .expect_err(what);
            assert!(!error.input_unsupported(), "{key}, {what}: {error:?}");
            assert_eq!(*adb.asked.borrow(), no_command(), "{key}, {what}");
        }
    }
}

// A key that is neither the back key nor a key code, and a text `input text` would type otherwise
// than it is given, are refused before adb is asked anything, as the input capability's refusal.
#[test]
fn nemu_typing_what_adb_cannot_send_as_it_is_given_is_refused_before_anything_is_sent() {
    let witness = step_witness();
    for key in [
        "home",
        "KEYCODE_HOME",
        "BACK",
        "0",
        "00",
        "-3",
        "+3",
        "3 4",
        "4;id",
        "99999999999",
    ] {
        assert_eq!(
            NemuInputSupport::of(&key_action(key)),
            NemuInputSupport::Unsupported,
            "{key}"
        );
        let (adb, device) = (Recorder::default(), paired_device());
        let error = view(&adb, &device)
            .key_in_frame(&witness, key, &on_frame(&device))
            .expect_err(key);
        assert!(error.input_unsupported(), "{key}: {error:?}");
        assert!(adb.asked.borrow().is_empty(), "{key}");
    }
    for text in ["", "né", "\u{4e2d}", "a\nb", "a\tb", "a%sb"] {
        assert_eq!(
            NemuInputSupport::of(&text_action(text)),
            NemuInputSupport::Unsupported,
            "{text:?}"
        );
        let (adb, device) = (Recorder::default(), paired_device());
        let error = view(&adb, &device)
            .text_with_check(&witness, text, &step([]))
            .expect_err("a text that cannot be typed as it is");
        assert!(error.input_unsupported(), "{text:?}: {error:?}");
        assert!(adb.asked.borrow().is_empty(), "{text:?}");
    }
}

// The step's check stops the input: before the device is asked nothing is asked of adb; between the
// device's answer and the display's, and between that and the command, no command is sent. The
// failure is the stop's own.
#[test]
fn nemu_typing_a_step_that_ended_sends_nothing() {
    let witness = step_witness();
    let left = || Ok(Duration::from_millis(5_000));
    let stopped = |stop| {
        Err(DeviceError::input_check_stopped(
            stop,
            "the step of this input ended",
        ))
    };
    let (adb, device) = (Recorder::default(), paired_device());
    let error = view(&adb, &device)
        .text_with_check(&witness, "neutral", &step([stopped(InputCheckStop::Lease)]))
        .expect_err("the lease ended");
    assert_eq!(error.input_check_stop(), Some(InputCheckStop::Lease));
    assert!(adb.asked.borrow().is_empty());

    // The check is asked before the device, twice for the display (the session's request and the
    // lookup) and before the command.
    for before in [1, 3] {
        let answers = (0..before)
            .map(|_| left())
            .chain([stopped(InputCheckStop::Cancelled)]);
        let (adb, device) = (Recorder::default(), paired_device());
        let error = view(&adb, &device)
            .key_in_frame(&witness, "66", &step(answers))
            .expect_err("the run was cancelled");
        assert_eq!(
            error.input_check_stop(),
            Some(InputCheckStop::Cancelled),
            "after {before}"
        );
        assert_eq!(*adb.asked.borrow(), no_command(), "after {before}");
    }
}

// A failed adb command names its arguments, as the instance's own adb says it; the input's failure
// does not, as no record of an input holds its key or its text.
#[test]
fn nemu_typing_a_failed_command_does_not_name_what_was_typed() {
    let witness = step_witness();
    let device = paired_device();
    let adb = Recorder {
        failing: true,
        ..Recorder::default()
    };
    let mut input = view(&adb, &device);
    let text = input
        .text_with_check(&witness, "Secret 17", &step([]))
        .expect_err("the command failed");
    let key = input
        .key_in_frame(&witness, "66", &step([]))
        .expect_err("the command failed");
    for (word, error) in [("text", text), ("keyevent", key)] {
        assert!(
            error.message().starts_with(&format!(
                "failed to spawn adb -s {TARGET} shell input -d {DISPLAY} {word} [redacted]: "
            )),
            "{word}: {}",
            error.message()
        );
        assert!(!error.message().contains("Secret"), "{word}");
        assert!(!error.input_unsupported(), "a failure, not a refusal");
    }
}
