// SPDX-License-Identifier: AGPL-3.0-only

//! The adb guard of an external step (since 0.12.194; `contracts/linear-steps.md`, "External
//! steps", "The adb guard"; the owner's ruling of 12-27: an external program does not touch adb).
//! Every device of a machine is reached through one adb server, so a program that stops or
//! restarts it drops every instance's connection. Wherever the Runtime hands an external program
//! an adb, it hands the guard instead: a program of the Tools (`apps/adb-guard`) that runs the real
//! adb for a closed list of commands, on the one device the step lends, and refuses the rest.
//!
//! This module is what the host and the guard share: where the guard is, the variables the host
//! gives an external step's program (which the guard, started by it, inherits), the words a refused
//! command is recorded by, and the line the guard leaves for each refusal in the file the host
//! named. The guard's list itself is the guard's.
//!
//! The guard is no sandbox: a program that brings an adb of its own, or speaks to the adb server's
//! port itself, does not go through it. It stops what such programs do on their own when they start,
//! lose their device or end.
//!
//! Pure: no I/O. Not re-exported at the crate root.

use std::path::{Path, PathBuf};

/// The guard's file name, in the install root's `tools\`.
pub const ADB_GUARD_FILE: &str = "actingcommand-adb-guard.exe";

/// The adb the guard runs an allowed command with: the instance's own.
pub const ADB_GUARD_ADB_ENV: &str = "ACTINGCOMMAND_ADB_GUARD_ADB";
/// The one device the step lends, as adb names it (`-s`): an emulator's `HOST:PORT`, which is the
/// address `connect` takes too, or a handset's serial.
pub const ADB_GUARD_DEVICE_ENV: &str = "ACTINGCOMMAND_ADB_GUARD_DEVICE";
/// The port of the adb server the Runtime's own adb commands use.
pub const ADB_GUARD_SERVER_PORT_ENV: &str = "ACTINGCOMMAND_ADB_GUARD_SERVER_PORT";
/// The file the guard appends one line to for each command it refuses. Beside them it keeps there,
/// for itself, one line for each port forward it made, which is no refusal and which the host does
/// not read ([`RefusedAdbCommand::of_line`]).
pub const ADB_GUARD_REFUSALS_ENV: &str = "ACTINGCOMMAND_ADB_GUARD_REFUSALS";

/// Where the guard is: `<install root>\tools\actingcommand-adb-guard.exe`, the one place; no
/// configuration member names another and none turns it off.
pub fn adb_guard_path(install_root: &Path) -> PathBuf {
    install_root.join("tools").join(ADB_GUARD_FILE)
}

crate::outcome_vocabulary! {
    /// Why the adb guard refused a command, and since 0.12.198 the adb gate a request of such a
    /// program's that did not come through the guard (vocabulary `adb_refusal`; `crate::adb_lent`).
    #[derive(serde::Serialize, serde::Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum AdbRefusal: "adb_refusal" {
        /// The subcommand is not on the guard's list, whatever device it is for.
        CommandNotAllowed => "command_not_allowed",
        /// A global option that is not on the list, or one that points at another adb server.
        OptionNotAllowed => "option_not_allowed",
        /// The subcommand is on the list, in a form that is not.
        FormNotAllowed => "form_not_allowed",
        /// A command for a device, without `-s`.
        DeviceNotNamed => "device_not_named",
        /// It names another device than the lent one, or a port forward another device holds (or
        /// whose holder could not be read), or the removal of one the step's own program did not
        /// make on the lent device.
        DeviceNotLent => "device_not_lent",
        /// The command is on the list, and no adb server listens on the Runtime's port (or the
        /// system did not say): adb would have started one, which ends with the guard.
        ServerNotFound => "server_not_found",
    }
}

/// What a subcommand outside [`ADB_WORDS`] is recorded as: the text itself is the program's and
/// is not kept.
pub const OTHER_ADB_WORD: &str = "other";

/// The words a refused subcommand is recorded by: adb's own, so that no text of a program's reaches
/// a record.
pub const ADB_WORDS: &[&str] = &[
    "attach",
    "backup",
    "bugreport",
    "connect",
    "detach",
    "devices",
    "disable-verity",
    "disconnect",
    "emu",
    "enable-verity",
    "exec-in",
    "exec-out",
    "features",
    "fork-server",
    "forward",
    "get-devpath",
    "get-serialno",
    "get-state",
    "help",
    "host-features",
    "install",
    "install-multi-package",
    "install-multiple",
    "jdwp",
    "keygen",
    "kill-server",
    "logcat",
    "mdns",
    "nodaemon",
    "pair",
    "pull",
    "push",
    "reboot",
    "reconnect",
    "remount",
    "restore",
    "reverse",
    "root",
    "server",
    "server-status",
    "shell",
    "sideload",
    "start-server",
    "sync",
    "tcpip",
    "track-devices",
    "uninstall",
    "unroot",
    "usb",
    "version",
    "wait-for-device",
];

/// The word `written` is recorded by: itself when it is one of [`ADB_WORDS`], else
/// [`OTHER_ADB_WORD`].
pub fn adb_word(written: &str) -> &'static str {
    ADB_WORDS
        .iter()
        .copied()
        .find(|word| *word == written)
        .unwrap_or(OTHER_ADB_WORD)
}

/// One refused command, as the guard leaves it for the host: the subcommand's word and the class
/// of the refusal, nothing of its arguments.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct RefusedAdbCommand {
    /// One of [`ADB_WORDS`], or [`OTHER_ADB_WORD`].
    pub word: &'static str,
    pub refusal: AdbRefusal,
}

impl RefusedAdbCommand {
    /// The line of the refusals' file, its line feed included.
    pub fn line(self) -> String {
        format!("{} {}\n", self.word, self.refusal)
    }

    /// The refusal `line` (without its line feed) says; `None` for a line that is none of the
    /// guard's.
    pub fn of_line(line: &str) -> Option<Self> {
        let (word, refusal) = line.trim_end().split_once(' ')?;
        let refusal = AdbRefusal::ALL
            .iter()
            .copied()
            .find(|known| known.as_str() == refusal)?;
        let known = adb_word(word);
        (known == word).then_some(Self {
            word: known,
            refusal,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{ADB_WORDS, AdbRefusal, OTHER_ADB_WORD, RefusedAdbCommand, adb_word};

    // Every refusal the guard can leave reads back as itself; a line of anything else is none, and
    // a subcommand adb does not have is kept as `other`, never by its text.
    #[test]
    fn a_refusal_reads_back_from_its_line_and_nothing_else_does() {
        for word in ADB_WORDS.iter().copied().chain([OTHER_ADB_WORD]) {
            for refusal in AdbRefusal::ALL.iter().copied() {
                let refused = RefusedAdbCommand { word, refusal };
                let line = refused.line();
                assert_eq!(
                    RefusedAdbCommand::of_line(line.trim_end_matches('\n')),
                    Some(refused)
                );
            }
        }
        for line in [
            "",
            "shell",
            "shell refused",
            "secret-text command_not_allowed",
        ] {
            assert_eq!(RefusedAdbCommand::of_line(line), None, "{line:?}");
        }
        assert_eq!(adb_word("secret-text"), OTHER_ADB_WORD);
        assert_eq!(adb_word("kill-server"), "kill-server");
    }
}
