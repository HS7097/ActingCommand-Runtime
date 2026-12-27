// SPDX-License-Identifier: AGPL-3.0-only

//! The closed command set (the coordinator's rulings of 12-06, 2): the only commands the Runtime
//! sends an Android handset's InputBridge module. Each is one adb child: `adb -s <serial> shell -T
//! '<command>; echo ac_inputbridge_rc=$?'`, or, for the frame, `adb -s <serial> exec-out
//! '<command> 2>/dev/null'` with its arguments fixed. No other InputBridge command line can be
//! built: the runner and the session take a command of this set and nothing else.
//!
//! Workflow #515 ACIPB-T4: `exec-out` gives the command's standard error on the same output as its
//! standard output (a driver's line before the frame, the module's summary after it), so the frame's
//! command is one string whose redirection the phone's shell carries out: what comes back is the
//! command's standard output alone.
//!
//! Workflow #515 S2c (the coordinator's rulings of 12-20 on the kept session, 4): the seventh
//! command is the frame's without its one frame: a stream of them, five a second, that ends by
//! itself after its count, so that whatever happens to the Runtime or its adb none is left running
//! on the phone for long. It goes the frame's way, its standard error dropped on the phone.
//!
//! Never sent: a change of the policy, adb-root other than its status, the root wrapper, `touch
//! reset-quarantine`, `touch release` (it lifts every software contact, another party's too),
//! `blackout`, `--capture-secure`, the installation of a module, and the touch commands of
//! `inputbridge-ctl` (a gesture goes through the session).

use super::frame::InputBridgeFrameFormat;
use crate::DeviceSerial;

/// The prefix of the line a shell command of the set ends with: the device command's own exit
/// status, echoed after it and read back from the output, so that it never depends on adb passing
/// it on (the foreground query's own marker is the precedent).
pub const INPUTBRIDGE_EXIT_MARKER: &str = "ac_inputbridge_rc=";
/// Workflow #515 ACIPB-T4: what follows the frame's command in its one string: the phone's shell
/// drops its standard error.
pub const INPUTBRIDGE_DROP_ERRORS: &str = "2>/dev/null";

/// How adb carries a command of the set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputBridgeWay {
    /// `shell -T` (no terminal), the command followed by its exit marker.
    Shell,
    /// `exec-out`: the command and [`INPUTBRIDGE_DROP_ERRORS`] in one string, so that the output
    /// is the command's own standard output; no exit status comes back.
    ExecOut,
}

/// Workflow #515 S2c: how many frames a stream gives before it ends by itself, as its command says:
/// some ten minutes of them. A constant of this build.
pub const INPUTBRIDGE_STREAM_FRAMES: u64 = 3_000;

/// The seven commands of the closed set (six before Workflow #515 S2c).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputBridgeCommand {
    /// `/system/bin/inputbridge`: the JSONL session, one request line and one answer line at a
    /// time.
    Session,
    /// `/system/bin/inputbridge-policy status`.
    PolicyStatus,
    /// `/system/bin/inputbridge-ctl adb-root status`.
    AdbRootStatus,
    /// `/system/bin/inputbridge-ctl touch status`.
    TouchStatus,
    /// `/system/bin/inputbridge-ctl display-stream --status`.
    DisplayStatus,
    /// `/system/bin/inputbridge-ctl display-stream --stream --frames 1 --format png`: one frame,
    /// its standard error dropped on the phone.
    OneFrame,
    /// Workflow #515 S2c: `/system/bin/inputbridge-ctl display-stream --stream --frames 3000 --fps 5
    /// --format <format>`: a stream of frames, its standard error dropped on the phone.
    Stream { format: InputBridgeFrameFormat },
}

impl InputBridgeCommand {
    /// Every command of the set, in declaration order.
    pub const ALL: [Self; 7] = [
        Self::Session,
        Self::PolicyStatus,
        Self::AdbRootStatus,
        Self::TouchStatus,
        Self::DisplayStatus,
        Self::OneFrame,
        Self::Stream {
            format: InputBridgeFrameFormat::Png,
        },
    ];

    /// How adb carries it.
    pub const fn way(self) -> InputBridgeWay {
        match self {
            Self::Session
            | Self::PolicyStatus
            | Self::AdbRootStatus
            | Self::TouchStatus
            | Self::DisplayStatus => InputBridgeWay::Shell,
            Self::OneFrame | Self::Stream { .. } => InputBridgeWay::ExecOut,
        }
    }

    /// Whether its child takes requests on its standard input: the session's alone.
    pub const fn takes_requests(self) -> bool {
        matches!(self, Self::Session)
    }

    /// The device's command, word by word.
    pub const fn device_words(self) -> &'static [&'static str] {
        match self {
            Self::Session => &["/system/bin/inputbridge"],
            Self::PolicyStatus => &["/system/bin/inputbridge-policy", "status"],
            Self::AdbRootStatus => &["/system/bin/inputbridge-ctl", "adb-root", "status"],
            Self::TouchStatus => &["/system/bin/inputbridge-ctl", "touch", "status"],
            Self::DisplayStatus => &["/system/bin/inputbridge-ctl", "display-stream", "--status"],
            Self::OneFrame => &[
                "/system/bin/inputbridge-ctl",
                "display-stream",
                "--stream",
                "--frames",
                "1",
                "--format",
                "png",
            ],
            Self::Stream {
                format: InputBridgeFrameFormat::Png,
            } => &[
                "/system/bin/inputbridge-ctl",
                "display-stream",
                "--stream",
                "--frames",
                "3000",
                "--fps",
                "5",
                "--format",
                "png",
            ],
        }
    }

    /// The arguments adb is given for it on the phone `serial`: the serial in its one place, after
    /// `-s`, then the way and the command in one string.
    pub fn adb_arguments(self, serial: &DeviceSerial) -> Vec<String> {
        let mut arguments = vec!["-s".to_owned(), serial.adb_arg().to_owned()];
        let command = self.device_words().join(" ");
        match self.way() {
            InputBridgeWay::Shell => {
                arguments.extend([
                    "shell".to_owned(),
                    "-T".to_owned(),
                    format!("{command}; echo {INPUTBRIDGE_EXIT_MARKER}$?"),
                ]);
            }
            InputBridgeWay::ExecOut => {
                arguments.extend([
                    "exec-out".to_owned(),
                    format!("{command} {INPUTBRIDGE_DROP_ERRORS}"),
                ]);
            }
        }
        arguments
    }
}
