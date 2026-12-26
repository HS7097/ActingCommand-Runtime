// SPDX-License-Identifier: AGPL-3.0-only

//! The keys and the texts of an instance whose touch is `nemu_ipc` (since 0.12.190). The emulator
//! library sends the touches; a key and a text go out through the instance's adb, the one its
//! application commands run on, as one `adb shell input` command each: a key as the `input
//! keyevent` that `adb_shell_input` sends its back key by, a text as an `input text`. Nothing is
//! kept open between two of them.
//!
//! Each command names the display the paired session addresses (`input -d`), the one its captures
//! and its touches go to: without one Android sends a key to the display that holds the focus,
//! which the application's need not be. Nemu's number of a display is taken for Android's.
//!
//! What `input` cannot send as it was given is refused before anything is sent ([`Typed`]): it
//! would type another text, or none, and still answer success.

use super::{InputCheckPhase, InputExecutionContext, NemuInputConfig};
use crate::adb::{Adb, AdbConfig, input_args};
use crate::{DeviceError, DeviceKey, DeviceResult};
use actingcommand_contract::FencedWrite;
use std::time::Duration;

/// A key or a text in the form its `adb shell input` command takes it.
pub(super) enum Typed {
    /// A key of the key vocabulary (the back key), sent by its Android name.
    Known(DeviceKey),
    /// Another key, by Android's code of it.
    Code(String),
    /// The text, quoted for the device's shell, each space written `%s`.
    Text(String),
}

impl Typed {
    /// The key an input request's `key` names: the back key by each of its spellings
    /// ([`DeviceKey::named`]), or a key by Android's code of it in decimal digits (Enter is `66`),
    /// the spelling actinglab's key words are sent in. A code is read as a number: `04` is the back
    /// key as `4` is. `None` for every other spelling.
    pub(super) fn key(key: &str) -> Option<Self> {
        if let Some(known) = DeviceKey::named(key) {
            return Some(Self::Known(known));
        }
        if !key.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        let code = key.parse::<u32>().ok().filter(|code| *code > 0)?;
        let known = DeviceKey::ALL
            .into_iter()
            .find(|known| known.android_code() == code);
        Some(known.map_or_else(|| Self::Code(code.to_string()), Self::Known))
    }

    /// A text of printable ASCII. `None` for an empty text, for one with any other character, which
    /// `input text` types nothing for, and for one that holds `%s`, which it types as a space.
    pub(super) fn text(text: &str) -> Option<Self> {
        let printable = text.bytes().all(|byte| matches!(byte, b' '..=b'~'));
        if text.is_empty() || !printable || text.contains("%s") {
            return None;
        }
        // Inside single quotes the device's shell reads every character as itself but the quote.
        let quoted = text.replace('\'', r"'\''").replace(' ', "%s");
        Some(Self::Text(format!("'{quoted}'")))
    }

    /// Whether it is sent only on the frame its step decided on: the back key, as before it went
    /// through adb.
    pub(super) const fn on_frame(&self) -> bool {
        matches!(self, Self::Known(_))
    }

    /// The word of `adb shell input` it goes out by, and that word's argument.
    fn command(&self) -> (&'static str, &str) {
        match self {
            Self::Known(key) => ("keyevent", key.android_name()),
            Self::Code(code) => ("keyevent", code.as_str()),
            Self::Text(text) => ("text", text.as_str()),
        }
    }

    /// `error`, the failure of this input's command, without what was typed: a failed adb command
    /// names its arguments, and no record of an input holds its key or its text.
    fn redacted_in(&self, error: DeviceError) -> DeviceError {
        let (word, argument) = self.command();
        let message = error
            .message()
            .replace(&format!("{word} {argument}"), &format!("{word} [redacted]"));
        error.with_message(message)
    }
}

/// The adb a key and a text go out through: the instance's ([`InstanceAdb`]), or a test's.
pub(super) trait TypingAdb {
    /// The device `serial` answers as `device`, after one `adb connect` where `connect` allows it
    /// and it did not (`Adb::ensure_device`), each command bounded by `timeout`.
    fn ensure_device(&mut self, serial: &str, connect: bool, timeout: Duration)
    -> DeviceResult<()>;
    /// One command with an effect on the device, bounded by `timeout`.
    fn write(
        &mut self,
        witness: &FencedWrite,
        args: &[&str],
        timeout: Duration,
    ) -> DeviceResult<()>;
}

/// The instance's adb.
pub(super) struct InstanceAdb(pub(super) AdbConfig);

impl InstanceAdb {
    /// The adb, each of its commands bounded by its own timeout and by `timeout`.
    fn within(&self, timeout: Duration) -> Adb {
        let mut config = self.0.clone();
        config.command_timeout = config.command_timeout.min(timeout);
        Adb::new(config)
    }
}

impl TypingAdb for InstanceAdb {
    fn ensure_device(
        &mut self,
        serial: &str,
        connect: bool,
        timeout: Duration,
    ) -> DeviceResult<()> {
        self.within(timeout)
            .ensure_device(serial, connect)
            .map(|_| ())
    }

    fn write(
        &mut self,
        witness: &FencedWrite,
        args: &[&str],
        timeout: Duration,
    ) -> DeviceResult<()> {
        self.within(timeout).run_write(witness, args).map(|_| ())
    }
}

/// What sends the keys and the texts of one Nemu input.
pub(super) struct NemuTyping {
    /// The adb argument of the instance's target, so the type has no `Debug` (Workflow #398
    /// RD-1a).
    serial: String,
    connect: bool,
    adb: Box<dyn TypingAdb>,
}

impl NemuTyping {
    pub(super) fn new(input: &NemuInputConfig) -> Self {
        Self::through(input, Box::new(InstanceAdb(input.adb.clone())))
    }

    /// The typing of `input`'s target through `adb`.
    pub(super) fn through(input: &NemuInputConfig, adb: Box<dyn TypingAdb>) -> Self {
        Self {
            serial: input.target.adb_arg(),
            connect: input.target.connect,
            adb,
        }
    }

    /// Sends `typed` as one command, once the device answers as it does for the instance's
    /// application commands, to the display `display` names. That is asked last, right before the
    /// command, so that what it holds the input to (the back key to its frame) is as it is then; no
    /// display, no command. The step's check (its lease, its deadline, its cancellation) is asked
    /// before the device is and again just before the command; one that stops the input sends
    /// nothing.
    pub(super) fn send(
        &mut self,
        witness: &FencedWrite,
        typed: &Typed,
        context: &InputExecutionContext,
        display: impl FnOnce() -> DeviceResult<i32>,
    ) -> DeviceResult<()> {
        let left = context.check.check(InputCheckPhase::Continue)?;
        self.adb.ensure_device(&self.serial, self.connect, left)?;
        let display = display()?.to_string();
        let left = context.check.check(InputCheckPhase::Continue)?;
        let (word, argument) = typed.command();
        let args = input_args(&self.serial, Some(display.as_str()), word, argument);
        self.adb
            .write(witness, &args, left)
            .map_err(|error| typed.redacted_in(error))
    }
}
