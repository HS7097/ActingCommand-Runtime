// SPDX-License-Identifier: AGPL-3.0-only

//! The one way these tests start the gate's own program (since 0.12.198). A gate on adb's own port looks at
//! every process of the machine and ends the adb servers of other programs, and on the machine a test runs on
//! those are somebody's. So no gate of a test has anything to do with that port, and each looks below a
//! temporary folder of the test's alone, whatever port it stands on. No test has to remember either: a gate
//! does not stand without its port, whose option is named here alone, which `tests/post.rs` looks after.
//! The one start that is not made here is the keepers' own (`GateStart::start`, since 0.12.200), which the
//! test helper makes (`start_a_gate` in `src/fake_adb.rs`): it refuses adb's own port as well, and its gate
//! looks at no other process at all, since on another port nobody tells it where.

use std::path::Path;
use std::process::Command;
use tempfile::TempDir;

/// adb's own port, where the machine's own adb server or gate may be.
pub const ADBS_OWN_PORT: u16 = 5037;

/// The gate's own program.
pub fn gate_program() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_actingcommand-adb-gate"))
}

/// The start of the gate `program` on `port`, 0 for one of the system's choice, before the adb server on
/// `server_port`; it looks for other programs' adb servers below `folder` alone. Nothing is started yet, and
/// nothing is to be where one of the two is adb's own port.
pub fn gate_command(program: &Path, (port, server_port): (u16, u16), folder: &TempDir) -> Command {
    for port in [port, server_port] {
        assert_ne!(
            port, ADBS_OWN_PORT,
            "a gate of a test has nothing to do with adb's own port"
        );
    }
    let mut command = Command::new(program);
    command
        .args(["--port", &port.to_string()])
        .args(["--server-port", &server_port.to_string()])
        .arg("--look-below")
        .arg(folder.path());
    command
}
