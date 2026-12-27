// SPDX-License-Identifier: AGPL-3.0-only

//! Since 0.12.195 (`contracts/runtime-config.md`, "The `adb_gate` section"): the one start of an adb
//! program. Every device of a machine is reached through one adb server, and any adb client starts
//! that server where it finds none, so the server has the environment of whichever client came
//! first. Every adb child of this workspace's programs (the Runtime's, the Lab's, the deploy
//! check's, the adb guard's) is therefore made by [`adb_command`], and by nothing else
//! (`tools/actinglab-architecture/tests/workspace_guards.rs` names every other start of a program).
//!
//! What it gives the child, in the child's environment alone (this process's own is never changed,
//! since every other program it starts could inherit it):
//!
//! - none of adb's variables that choose a device or a server ([`ADB_CHOICE_VARIABLES`]), whatever
//!   this process inherited: each command names its device itself, and the server is the
//!   configuration's;
//! - the server's port ([`ADB_SERVER_PORT_VARIABLE`]): `adb_gate.server_port`;
//! - adb's own switch [`ADB_REJECT_KILL_SERVER_VARIABLE`]: a server that starts with it does not end
//!   when a client asks it to, as an adb of another version does before it starts a server of its
//!   own. A client is not changed by it.
//!
//! Pure: a [`Command`] is made and nothing is started. Not re-exported at the crate root.

use std::ffi::OsStr;
use std::process::Command;

/// The port of adb's server when nothing says otherwise, adb's own default; the default of
/// `adb_gate.server_port` in `actingd.defaults.json` is the same.
pub const DEFAULT_ADB_SERVER_PORT: u16 = 5037;

/// Since 0.12.196 (`contracts/runtime-config.md`, "The adb gate"): the file name of the program that
/// stands on adb's own port once the server is on another, in the install root's `tools\`.
pub const ADB_GATE_FILE: &str = "actingcommand-adb-gate.exe";

/// The variable adb reads its server's port from.
pub const ADB_SERVER_PORT_VARIABLE: &str = "ANDROID_ADB_SERVER_PORT";

/// The variable with which adb's server does not end on a client's `kill-server`.
pub const ADB_REJECT_KILL_SERVER_VARIABLE: &str = "ADB_REJECT_KILL_SERVER";

/// adb's variables that choose a device or a server.
pub const ADB_CHOICE_VARIABLES: [&str; 4] = [
    "ANDROID_SERIAL",
    "ADB_SERVER_SOCKET",
    "ANDROID_ADB_SERVER_ADDRESS",
    ADB_SERVER_PORT_VARIABLE,
];

/// Whether `name` is one of the variables [`adb_command`] sets or clears, whatever its case, as
/// Windows compares names. An external program is given none of them.
pub fn is_adb_variable(name: &str) -> bool {
    ADB_CHOICE_VARIABLES
        .iter()
        .chain([&ADB_REJECT_KILL_SERVER_VARIABLE])
        .any(|variable| variable.eq_ignore_ascii_case(name))
}

/// A start of the adb at `program` whose server listens on `server_port` of this machine: its
/// environment as the module says, no argument yet.
pub fn adb_command(program: impl AsRef<OsStr>, server_port: u16) -> Command {
    let mut command = Command::new(program);
    for name in ADB_CHOICE_VARIABLES {
        command.env_remove(name);
    }
    command
        .env(ADB_SERVER_PORT_VARIABLE, server_port.to_string())
        .env(ADB_REJECT_KILL_SERVER_VARIABLE, "1");
    command
}

#[cfg(test)]
mod tests {
    use super::{
        ADB_CHOICE_VARIABLES, ADB_REJECT_KILL_SERVER_VARIABLE, ADB_SERVER_PORT_VARIABLE,
        adb_command, is_adb_variable,
    };
    use std::collections::BTreeMap;

    // What a start changes of the environment it inherits: the port and the switch are set, every
    // other of adb's choices is taken out, and nothing else is touched.
    #[test]
    fn an_adb_start_sets_the_port_and_the_switch_and_clears_adbs_other_choices() {
        for port in [5037_u16, 25037] {
            let command = adb_command("neutral-adb", port);
            let changed = command
                .get_envs()
                .map(|(name, value)| {
                    (
                        name.to_string_lossy().into_owned(),
                        value.map(|value| value.to_string_lossy().into_owned()),
                    )
                })
                .collect::<BTreeMap<_, _>>();
            let expected = ADB_CHOICE_VARIABLES
                .iter()
                .map(|name| ((*name).to_owned(), None))
                .chain([
                    (ADB_SERVER_PORT_VARIABLE.to_owned(), Some(port.to_string())),
                    (
                        ADB_REJECT_KILL_SERVER_VARIABLE.to_owned(),
                        Some("1".to_owned()),
                    ),
                ])
                .collect::<BTreeMap<_, _>>();
            assert_eq!(changed, expected);
            assert_eq!(command.get_program(), "neutral-adb");
            assert_eq!(command.get_args().count(), 0);
        }
    }

    #[test]
    fn adbs_variables_are_told_whatever_their_case() {
        for name in ADB_CHOICE_VARIABLES
            .iter()
            .chain([&ADB_REJECT_KILL_SERVER_VARIABLE])
        {
            assert!(is_adb_variable(name), "{name}");
            assert!(is_adb_variable(&name.to_ascii_lowercase()), "{name}");
        }
        for name in ["ANDROID_HOME", "ADB_VENDOR_KEYS", "PATH", ""] {
            assert!(!is_adb_variable(name), "{name}");
        }
    }
}
