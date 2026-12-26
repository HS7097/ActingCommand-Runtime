// SPDX-License-Identifier: AGPL-3.0-only

//! The keys and the texts of the Nemu input (Workflow #463 KB-1's file; rewritten for 0.12.190, when
//! the library's own key calls gave way to the instance's adb).
//!
//! The view is the paired session's own input, its session already closed, so that a touch, which
//! goes through the session, answers that it is; its adb is a recorder that answers what a test
//! gives it. Nothing here loads the vendor library, starts a process, sleeps or reads a clock.
//!
//! - A key and a text are one `adb shell input` command each, to the instance's target, once the
//!   device answers: the back key as `adb_shell_input` sends it, another key by its code, a text
//!   quoted for the device's shell. A touch asks nothing of adb.
//! - A key of another spelling and a text `input text` cannot type as it is are the input
//!   capability's refusal, adb asked nothing.
//! - The step's check is asked before the device and again before the command: one that stops the
//!   input sends nothing, and the failure is the stop's.
//! - A command that fails is the input's failure, its text without the key or the text it carried.

use super::gate_hs4::{HEIGHT, WIDTH, input_config};
use super::typing::TypingAdb;
use super::*;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

/// The adb argument of the default target.
const TARGET: &str = "127.0.0.1:16384";

/// What the instance's adb was asked, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Asked {
    /// The device's state, and whether one connect was allowed.
    Device(String, bool),
    /// A command with an effect.
    Command(Vec<String>),
}

/// An adb that records what it is asked. `failing` answers each command as a failed adb command
/// does: with an error that names its arguments.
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
        _witness: &FencedWrite,
        args: &[&str],
        _timeout: Duration,
    ) -> DeviceResult<()> {
        self.asked.borrow_mut().push(Asked::Command(
            args.iter().map(|arg| (*arg).to_owned()).collect(),
        ));
        if self.failing {
            return Err(DeviceError::fatal(format!(
                "adb {} failed with exit code: 1",
                args.join(" ")
            )));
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

/// The input of a paired session that is closed, its keys and texts through `adb`.
fn view(adb: &Recorder) -> NemuInputView {
    let config = input_config();
    NemuInputView {
        typing: NemuTyping::through(&config, Box::new(adb.clone())),
        owner: Arc::new(NemuIpcSession {
            backend: Mutex::new(NemuIpcBackend {
                worker: None,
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

/// A scheduler-shaped step witness for driving a write method directly.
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

/// The device asked for, then one `input` command of `word` with `argument`.
fn sent(word: &str, argument: &str) -> [Asked; 2] {
    [
        Asked::Device(TARGET.to_owned(), true),
        Asked::Command(
            ["-s", TARGET, "shell", "input", word, argument]
                .map(str::to_owned)
                .to_vec(),
        ),
    ]
}

// A key and a text go out as one `adb shell input` command each, to the instance's target. The back
// key by each of its spellings is the command `adb_shell_input` sends it by.
#[test]
fn nemu_typing_a_key_and_a_text_are_one_adb_shell_input_command_each() {
    let witness = step_witness();
    for (key, argument) in [
        ("back", "KEYCODE_BACK"),
        ("4", "KEYCODE_BACK"),
        ("KEYCODE_BACK", "KEYCODE_BACK"),
        ("66", "66"),
        ("7", "7"),
    ] {
        let adb = Recorder::default();
        view(&adb)
            .key_in_frame(&witness, key, &step([]))
            .unwrap_or_else(|error| panic!("{key}: {error:?}"));
        assert_eq!(*adb.asked.borrow(), sent("keyevent", argument), "{key}");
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
        let adb = Recorder::default();
        view(&adb)
            .text_with_check(&witness, text, &step([]))
            .unwrap_or_else(|error| panic!("{text}: {error:?}"));
        assert_eq!(*adb.asked.borrow(), sent("text", argument), "{text}");
    }
}

// The touches keep the session's own channel: with that session closed each fails there, and adb is
// asked nothing. The back key still names its step's frame; a key by its code and a text need none.
#[test]
fn nemu_typing_a_touch_asks_nothing_of_adb() {
    let witness = step_witness();
    let adb = Recorder::default();
    let mut input = view(&adb);
    let context = step([]);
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
        "-3",
        "+3",
        "3 4",
        "4;id",
    ] {
        assert_eq!(
            NemuInputSupport::of(&key_action(key)),
            NemuInputSupport::Unsupported,
            "{key}"
        );
        let adb = Recorder::default();
        let error = view(&adb)
            .key_in_frame(&witness, key, &step([]))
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
        let adb = Recorder::default();
        let error = view(&adb)
            .text_with_check(&witness, text, &step([]))
            .expect_err("a text that cannot be typed as it is");
        assert!(error.input_unsupported(), "{text:?}: {error:?}");
        assert!(adb.asked.borrow().is_empty(), "{text:?}");
    }
}

// The step's check stops the input: before the device is asked nothing is asked of adb, and between
// the device's answer and the command nothing is sent. The failure is the stop's own.
#[test]
fn nemu_typing_a_step_that_ended_sends_nothing() {
    let witness = step_witness();
    let stopped = |stop| {
        Err(DeviceError::input_check_stopped(
            stop,
            "the step of this input ended",
        ))
    };
    let adb = Recorder::default();
    let error = view(&adb)
        .text_with_check(&witness, "neutral", &step([stopped(InputCheckStop::Lease)]))
        .expect_err("the lease ended");
    assert_eq!(error.input_check_stop(), Some(InputCheckStop::Lease));
    assert!(adb.asked.borrow().is_empty());

    let adb = Recorder::default();
    let error = view(&adb)
        .key_in_frame(
            &witness,
            "66",
            &step([
                Ok(Duration::from_millis(5_000)),
                stopped(InputCheckStop::Cancelled),
            ]),
        )
        .expect_err("the run was cancelled");
    assert_eq!(error.input_check_stop(), Some(InputCheckStop::Cancelled));
    assert_eq!(
        *adb.asked.borrow(),
        [Asked::Device(TARGET.to_owned(), true)],
        "no command"
    );
}

// A failed adb command names its arguments; the input's failure does not, as no record of an input
// holds its key or its text.
#[test]
fn nemu_typing_a_failed_command_does_not_name_what_was_typed() {
    let witness = step_witness();
    let adb = Recorder {
        failing: true,
        ..Recorder::default()
    };
    let mut input = view(&adb);
    let text = input
        .text_with_check(&witness, "Secret 17", &step([]))
        .expect_err("the command failed");
    assert_eq!(
        text.message(),
        format!("adb -s {TARGET} shell input text [redacted] failed with exit code: 1")
    );
    let key = input
        .key_in_frame(&witness, "66", &step([]))
        .expect_err("the command failed");
    assert_eq!(
        key.message(),
        format!("adb -s {TARGET} shell input keyevent [redacted] failed with exit code: 1")
    );
    for error in [text, key] {
        assert!(!error.input_unsupported(), "a failure, not a refusal");
    }
}
