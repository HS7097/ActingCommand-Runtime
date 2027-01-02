// SPDX-License-Identifier: AGPL-3.0-only

//! The two read-only looks a person's window takes at an iOS handset (since 0.12.205;
//! `contracts/live-view.md`, "An iPhone's window"). No watch follows an iPhone's connection as the
//! adb watch follows an Android handset's, so the phone is looked for right before each action.
//!
//! - **The cable** ([`observe_acib_cable`]): one `acib devices --key-salt-env <NAME>`, the phones
//!   Apple's device service lists now. It builds no tunnel and asks the phone nothing. The phone is
//!   plugged in when it is listed over USB, under the number that service gave this connection: one
//!   unplugged and plugged in again has another number. A phone listed over the network alone is
//!   not plugged in.
//! - **Its screen stream** ([`observe_acib_screen_stream`]): one `acib hid-probe --usb-only`
//!   (`apps/acib/README.md`, "USB-only observations"), which reads whether the phone streams its
//!   screen now and starts and stops nothing. Every gesture of the Runtime streams the screen for
//!   as long as it lasts, and its end stops every stream there is. So only a caller that knows no
//!   work of the Runtime is on the phone can tell that a stream is somebody else's, or what a run
//!   of the Runtime that was killed left behind.
//!
//! What kept a look from its answer is its cause, a word of [`IosFrontProblem`]. A child whose end
//! cannot be confirmed is the one error: its resources are unconfirmed (the host fences the
//! instance).

use super::front::{IosFrontUnknown, ask, device_problem_of, line_of, run_read};
use super::{ACIB_KEY_SALT_VARIABLE, AcibCaptureSource, AcibCommand, ChildEnded};
use crate::{DeviceResult, IosFrontProblem};
use serde::Deserialize;

/// `acib`'s own deadline for one `acib devices`, which asks this host's device service alone.
pub const ACIB_CABLE_DEADLINE_MS: u64 = 3_000;
/// How long the Runtime waits for one `acib devices` to end with its answer.
pub const ACIB_CABLE_WAIT_MS: u64 = 5_000;

const _: () = assert!(ACIB_CABLE_WAIT_MS > ACIB_CABLE_DEADLINE_MS);

const CABLE_VERB: &str = "devices";
const STREAM_VERB: &str = "hid-probe";
/// `acib devices`' word for a phone listed over USB.
const OVER_USB: &str = "usb";

/// Whether an iOS handset is plugged in now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IosCable {
    /// It is listed over USB, this connection under this number.
    Plugged(u32),
    /// It is not listed over USB.
    Unplugged,
    /// The list was not read.
    Unread(IosFrontUnknown),
}

/// Whether an iOS handset streams its screen now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IosScreenStream {
    /// It streams its screen to nobody.
    Idle,
    /// It streams its screen.
    Streamed,
    /// It answered something that is neither.
    Unknown,
    /// It is not listed over USB.
    Unplugged,
    /// The look gave no answer.
    Unread(IosFrontUnknown),
}

/// Whether the iOS handset whose key is `device_key` is plugged in, through the `acib` of `source`.
pub fn observe_acib_cable(source: &AcibCaptureSource, device_key: &str) -> DeviceResult<IosCable> {
    let Some(program) = source.program().filter(|program| program.is_file()) else {
        return Ok(IosCable::Unread(IosFrontUnknown::of(
            IosFrontProblem::AcibMissing,
        )));
    };
    // The list of every phone, each named by its key under the salt: this command takes no key.
    let command = AcibCommand {
        program: program.to_path_buf(),
        arguments: [CABLE_VERB, "--key-salt-env", ACIB_KEY_SALT_VARIABLE]
            .into_iter()
            .map(str::to_owned)
            .collect(),
        environment: vec![(ACIB_KEY_SALT_VARIABLE, source.key_salt.clone())],
    };
    Ok(
        match run_read(
            source,
            CABLE_VERB,
            command,
            ACIB_CABLE_DEADLINE_MS,
            ACIB_CABLE_WAIT_MS,
        )? {
            Ok(ended) => read_cable(ended, device_key),
            Err(problem) => IosCable::Unread(IosFrontUnknown::of(problem)),
        },
    )
}

/// Whether the iOS handset whose key is `device_key` streams its screen, through the `acib` of
/// `source`.
pub fn observe_acib_screen_stream(
    source: &AcibCaptureSource,
    device_key: &str,
) -> DeviceResult<IosScreenStream> {
    Ok(
        match ask(source, device_key, STREAM_VERB, &["--usb-only"])? {
            Ok(ended) => read_screen_stream(ended),
            Err(problem) => IosScreenStream::Unread(IosFrontUnknown::of(problem)),
        },
    )
}

/// The members of `acib devices`' line the Runtime reads; every other member is left unread.
#[derive(Deserialize)]
struct AcibDevicesLine {
    problem: Option<String>,
    devices: Option<Vec<AcibListedDevice>>,
}

#[derive(Deserialize)]
struct AcibListedDevice {
    device: u32,
    connection: String,
    device_key: Option<String>,
}

/// The members of `acib hid-probe --usb-only`'s line the Runtime reads.
#[derive(Deserialize)]
struct AcibUsbProbeLine {
    problem: Option<String>,
    stream_status: Option<AcibUsbStreamStatus>,
}

#[derive(Deserialize)]
struct AcibUsbStreamStatus {
    occupancy: Option<String>,
}

/// What the cause of a word `acib` answered for the whole command is; one of none of its words is
/// an answer the Runtime does not read.
fn unread_word(word: &str) -> IosFrontUnknown {
    device_problem_of(word)
        .unwrap_or_else(|| IosFrontUnknown::of(IosFrontProblem::AcibAnswerUnreadable))
}

fn read_cable(ended: ChildEnded, device_key: &str) -> IosCable {
    let unread = |problem| IosCable::Unread(IosFrontUnknown::of(problem));
    let ChildEnded { output, success } = ended;
    let line = match line_of(&output) {
        Ok(line) => line,
        Err(problem) => return unread(problem),
    };
    let Ok(line) = serde_json::from_slice::<AcibDevicesLine>(line) else {
        return unread(IosFrontProblem::AcibAnswerUnreadable);
    };
    if let Some(word) = line.problem.as_deref() {
        return IosCable::Unread(unread_word(word));
    }
    if !success {
        // It ended otherwise than with its answer (ended by another party).
        return unread(IosFrontProblem::AcibAnswerIncomplete);
    }
    let Some(devices) = line.devices else {
        return unread(IosFrontProblem::AcibAnswerUnreadable);
    };
    let mut plugged = devices.iter().filter(|listed| {
        listed.connection == OVER_USB && listed.device_key.as_deref() == Some(device_key)
    });
    match (plugged.next(), plugged.next()) {
        (None, _) => IosCable::Unplugged,
        (Some(one), None) => IosCable::Plugged(one.device),
        // One phone under two connections at once: the list does not say which is this one.
        (Some(_), Some(_)) => unread(IosFrontProblem::IosDeviceServiceUnreachable),
    }
}

/// Only a word and an occupancy that agree are an answer. The exit status is not read: the line is
/// whole, and a phone whose touch part did not answer still told whether it streams.
fn read_screen_stream(ended: ChildEnded) -> IosScreenStream {
    let unread = |problem| IosScreenStream::Unread(IosFrontUnknown::of(problem));
    let line = match line_of(&ended.output) {
        Ok(line) => line,
        Err(problem) => return unread(problem),
    };
    let Ok(line) = serde_json::from_slice::<AcibUsbProbeLine>(line) else {
        return unread(IosFrontProblem::AcibAnswerUnreadable);
    };
    let occupancy = line.stream_status.and_then(|status| status.occupancy);
    match (line.problem.as_deref(), occupancy.as_deref()) {
        (None, Some("idle")) => IosScreenStream::Idle,
        (Some("stream_occupied"), Some("occupied")) => IosScreenStream::Streamed,
        (Some("stream_status_unknown"), Some("unknown")) => IosScreenStream::Unknown,
        (Some("usb_device_missing"), _) => IosScreenStream::Unplugged,
        (Some("usb_device_ambiguous"), _) => unread(IosFrontProblem::IosDeviceServiceUnreachable),
        (Some(word), _) => IosScreenStream::Unread(unread_word(word)),
        (None, _) => unread(IosFrontProblem::AcibAnswerUnreadable),
    }
}
