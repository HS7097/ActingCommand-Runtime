// SPDX-License-Identifier: AGPL-3.0-only

//! `actingcommand-adb-gate` (since 0.12.195; `contracts/runtime-config.md`, "The adb gate"): the
//! program that stands on the port every adb of the machine looks for its server on, while the real
//! adb server listens on a port of its own. Whoever connects is told first (`peer.rs`), each request
//! is judged (`judge.rs`), and an allowed one goes to the real server byte for byte, as its answer
//! comes back (`connection.rs`). A refused one is answered in adb's own form of a failure, before
//! anything reaches the server.
//!
//! It judges which program asks, never what the program does on a device: whoever uses the one
//! protected adb passes, whatever started it, and only what touches the server every device is
//! reached through is refused to everyone.
//!
//! Its start names everything (`arguments.rs`); it reads no configuration, writes no file, starts and
//! ends no process, and runs no adb. What it judged it counts in memory (`record.rs`). The Runtime's
//! own adb goes to the real server directly and does not depend on it.
//!
//! It is no sandbox: a program that looks for the real server's port, or reaches a device without
//! an adb server, does not go through it.

mod arguments;
mod connection;
mod judge;
mod listen;
mod peer;
mod record;

#[cfg(test)]
mod gate_adb_gate;

use crate::arguments::Settings;
use crate::judge::Gate;
use crate::peer::SystemMachine;
use crate::record::FirstRefusal;
use std::io::{self, Write};
use std::net::TcpListener;
use std::process::ExitCode;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The exit code of a start whose arguments are none.
const USAGE: u8 = 2;

/// How long the gate waits after the system gave it no connection, before it asks again.
const ACCEPT_PAUSE: Duration = Duration::from_millis(100);

fn main() -> ExitCode {
    let settings = match arguments::read(std::env::args_os().skip(1)) {
        Ok(settings) => settings,
        Err(error) => {
            say(&error.to_string());
            return ExitCode::from(USAGE);
        }
    };
    let port = settings.port;
    match run(settings) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            say(&format!("cannot listen on 127.0.0.1:{port}: {error}"));
            ExitCode::FAILURE
        }
    }
}

/// Listens and serves until the process is ended; the error is that of the listening socket.
fn run(settings: Settings) -> io::Result<()> {
    let listener = listen::alone_on(settings.port)?;
    let port = listener.local_addr()?.port();
    let started = format!(
        "actingcommand-adb-gate: listening on 127.0.0.1:{port}, the adb server on 127.0.0.1:{}, mode {}",
        settings.server_port, settings.mode
    );
    let gate = Arc::new(Gate::new(
        settings,
        port,
        Box::new(SystemMachine::default()),
        Box::new(unix_ms),
        Box::new(|refused: &FirstRefusal| say(&refused.to_string())),
    ));
    // The gate stands all the same: with it the port is no other adb's. Nobody passes as the
    // protected adb until its file is the expected one, and each refusal says so.
    if !gate.protected_adb_is_there() {
        say("the protected adb is not there or is not the expected file; nobody passes as it");
    }
    let mut output = io::stdout();
    if let Err(error) = writeln!(output, "{started}").and_then(|()| output.flush()) {
        say(&format!(
            "could not say on standard output: {started}: {error}"
        ));
    }
    serve(&listener, &gate)
}

/// Takes one connection after the other, each on a thread of its own, so that a slow or silent one
/// holds up no other.
fn serve(listener: &TcpListener, gate: &Arc<Gate>) -> ! {
    let mut failing = false;
    loop {
        match listener.accept() {
            Ok((client, address)) => {
                failing = false;
                let accepted_at = peer::now();
                let gate = Arc::clone(gate);
                let started = thread::Builder::new()
                    .name("adb-gate-client".to_owned())
                    .spawn(move || connection::serve(&gate, &client, address, accepted_at));
                if let Err(error) = started {
                    say(&format!("closed a connection, no thread for it: {error}"));
                }
            }
            Err(error) => {
                // Once for a row of them; a connection that ended before it was taken is one too.
                if !failing {
                    say(&format!("the system gave no connection: {error}"));
                }
                failing = true;
                thread::sleep(ACCEPT_PAUSE);
            }
        }
    }
}

/// One line on standard error. Nobody may be reading it; the gate goes on, since what it says is
/// counted or answered too.
fn say(text: &str) {
    let _ = writeln!(io::stderr(), "actingcommand-adb-gate: {text}");
}

/// Now, in milliseconds of the Unix time; 0 for a clock before it.
fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}
