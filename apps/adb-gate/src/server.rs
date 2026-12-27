// SPDX-License-Identifier: AGPL-3.0-only

//! The start of the real adb server: the protected adb's own `start-server`, for the server's port and
//! with the environment every adb of this workspace is given
//! (`actingcommand_contract::adb_child::adb_command`), adb's switch that keeps the server from ending
//! on a client's request among it.
//!
//! The server outlives the gate: it is started outside whatever job the gate is in, holds no handle of
//! the gate's, and is no child of it but of the short command that starts it.

use actingcommand_contract::adb_child::adb_command;
use actingcommand_contract::process_start::process_start_lock;
use std::io::{self, ErrorKind};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Stdio};
use std::thread;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::ERROR_ACCESS_DENIED;

/// How long the command may take; one that takes longer is left to itself.
const START: Duration = Duration::from_secs(30);
const LOOK: Duration = Duration::from_millis(50);

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;

/// Has the adb at `adb` start its server on `port` and waits for that command to end. Whether a
/// server listens then is the caller's to look at, whatever this says.
pub(crate) fn start(adb: &Path, port: u16) -> io::Result<()> {
    let mut command = match spawn(adb, port, CREATE_BREAKAWAY_FROM_JOB) {
        // A job that lets no process leave it: the server ends with that job then, not with the gate.
        Err(error) if error.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) => {
            spawn(adb, port, 0)?
        }
        spawned => spawned?,
    };
    let until = Instant::now() + START;
    while command.try_wait()?.is_none() {
        if Instant::now() >= until {
            return Err(ErrorKind::TimedOut.into());
        }
        thread::sleep(LOOK);
    }
    Ok(())
}

fn spawn(adb: &Path, port: u16, flags: u32) -> io::Result<Child> {
    let mut command = adb_command(adb, port);
    // This adb takes `localhost` here and no address in numbers.
    command
        .args(["-L", &format!("tcp:localhost:{port}"), "start-server"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW | flags);
    let _start = process_start_lock();
    command.spawn()
}
