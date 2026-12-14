// SPDX-License-Identifier: AGPL-3.0-only

//! The closed command set (the coordinator's rulings of 12-06, 2): the only commands the Runtime
//! sends an Android handset's InputBridge module. Each is one adb child: `adb -s <serial> shell -T
//! '<command>; echo ac_inputbridge_rc=$?'`, or, for the frame, `adb -s <serial> exec-out
//! <command>` with its arguments fixed. No other InputBridge command line can be built: the runner
//! and the session take a command of this set and nothing else.
//!
//! Never sent: a change of the policy, adb-root other than its status, the root wrapper, `touch
//! reset-quarantine`, `touch release` (it lifts every software contact, another party's too),
//! `blackout`, `--capture-secure`, the installation of a module, and the touch commands of
//! `inputbridge-ctl` (a gesture goes through the session).

use crate::DeviceSerial;

/// The prefix of the line a shell command of the set ends with: the device command's own exit
/// status, echoed after it and read back from the output, so that it never depends on adb passing
/// it on (the foreground query's own marker is the precedent).
pub const INPUTBRIDGE_EXIT_MARKER: &str = "ac_inputbridge_rc=";

/// How adb carries a command of the set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputBridgeWay {
    /// `shell -T` (no terminal), the command followed by its exit marker.
    Shell,
    /// `exec-out`: the output is the command's own bytes, and no exit status comes back.
    ExecOut,
}

/// The six commands of the closed set.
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
    /// `/system/bin/inputbridge-ctl display-stream --stream --frames 1 --format png`: one frame.
    OneFrame,
}

impl InputBridgeCommand {
    /// Every command of the set, in declaration order.
    pub const ALL: [Self; 6] = [
        Self::Session,
        Self::PolicyStatus,
        Self::AdbRootStatus,
        Self::TouchStatus,
        Self::DisplayStatus,
        Self::OneFrame,
    ];

    /// How adb carries it.
    pub const fn way(self) -> InputBridgeWay {
        match self {
            Self::Session
            | Self::PolicyStatus
            | Self::AdbRootStatus
            | Self::TouchStatus
            | Self::DisplayStatus => InputBridgeWay::Shell,
            Self::OneFrame => InputBridgeWay::ExecOut,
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
        }
    }

    /// The arguments adb is given for it on the phone `serial`: the serial in its one place, after
    /// `-s`.
    pub fn adb_arguments(self, serial: &DeviceSerial) -> Vec<String> {
        let mut arguments = vec!["-s".to_owned(), serial.adb_arg().to_owned()];
        let words = self.device_words();
        match self.way() {
            InputBridgeWay::Shell => {
                let command = words.join(" ");
                arguments.extend([
                    "shell".to_owned(),
                    "-T".to_owned(),
                    format!("{command}; echo {INPUTBRIDGE_EXIT_MARKER}$?"),
                ]);
            }
            InputBridgeWay::ExecOut => {
                arguments.push("exec-out".to_owned());
                arguments.extend(words.iter().copied().map(str::to_owned));
            }
        }
        arguments
    }
}
