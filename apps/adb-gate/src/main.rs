// SPDX-License-Identifier: AGPL-3.0-only

//! `actingcommand-adb-gate` (since 0.12.195; `contracts/runtime-config.md`, "The adb gate"): the
//! program that stands on the port every adb of the machine looks for its server on, while the real
//! adb server listens on a port of its own. Whoever connects is told first (`peer.rs`), each request
//! is judged (`judge.rs`), and an allowed one goes to the real server byte for byte, as its answer
//! comes back (`connection.rs`). A refused one is answered in adb's own form of a failure, before
//! anything reaches the server.
//!
//! It judges the program and each request. Only the protected adb may pass as adb. For an unlisted
//! program speaking directly it can ask the Runtime whether it manages the target. An external step's
//! program reaches the device that step lends it and no other (`loans.rs`).
//!
//! The watchdog's tick and the Runtime start it and look whether it runs, over its control channel
//! (`control.rs`); one gate at a time stands on a port, and a later build takes an earlier one's place
//! (`relieve.rs`). It takes and keeps its port and has the real server started where none is, which
//! outlives it (`post.rs`, `server.rs`). Unless its mode is `off` it ends an adb server that stands on its
//! port and is not the real one (`occupant.rs`) and, since 0.12.198, other programs' adb servers on other
//! ports (`elsewhere.rs`), and no other process ever. A person ends the gate with this program too:
//! `--leave 5037`.
//!
//! Its start names everything (`arguments.rs`), and what it judges by can be told anew over the control
//! channel; it reads no configuration and writes no file but the log it may be given (`--log`): what it has
//! to say goes there or to its standard output and standard error, and what it judged and did it keeps in
//! memory (`record.rs`), where the Runtime asks for it to record it. The Runtime's own adb goes to the real
//! server directly and does not depend on it.
//!
//! It is no sandbox: a program that looks for the real server's port, or reaches a device without
//! an adb server, does not go through it. It runs on Windows alone.

mod arguments;
mod connection;
mod connections;
mod control;
mod elsewhere;
mod judge;
mod listen;
mod loans;
mod occupant;
mod peer;
mod post;
mod record;
mod relieve;
mod server;

#[cfg(test)]
mod gate_adb_gate;
#[cfg(test)]
mod gate_adb_gate_elsewhere;

use crate::arguments::{Settings, Told};
use crate::elsewhere::{Elsewhere, Range};
use crate::judge::{Gate, Mode};
use crate::peer::{Machine, SystemMachine};
use crate::post::Post;
use crate::record::Said;
use crate::relieve::{Relieved, Unrelieved, dismiss, relieve};
use actingcommand_adb_gate_link::{Channel, GateStart, News, Place};
use std::fmt;
use std::fs::{File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::panic;
use std::path::Path;
use std::process::ExitCode;
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The exit code of a start whose arguments are none.
const USAGE: u8 = 2;

/// How long the control channel of a gate that ended is waited for.
const CHANNEL: Duration = Duration::from_secs(5);
const LOOK: Duration = Duration::from_millis(10);

/// Why the gate ended.
enum Fault {
    /// The system gave it no port of its choice.
    Port(io::Error),
    /// Its own file could not be read.
    OwnFile(io::Error),
    /// It came past this moment, up to which it was to stand.
    Late(u64),
    Channel(io::Error),
    Unrelieved(Unrelieved),
    /// The gate that was to leave is still there.
    Undismissed(Unrelieved),
    Thread(io::Error),
}

impl fmt::Display for Fault {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Port(error) => write!(formatter, "cannot listen on 127.0.0.1: {error}"),
            Self::OwnFile(error) => write!(formatter, "cannot read its own file: {error}"),
            Self::Late(not_after) => write!(
                formatter,
                "comes too late and does not stand: it was to by {not_after} ms"
            ),
            Self::Channel(error) => write!(formatter, "cannot take its control channel: {error}"),
            Self::Unrelieved(why) => write!(formatter, "leaves the gate that stands: {why}"),
            Self::Undismissed(why) => write!(formatter, "no gate was ended: {why}"),
            Self::Thread(error) => write!(formatter, "has no thread for its channel: {error}"),
        }
    }
}

fn main() -> ExitCode {
    let arguments = std::env::args_os().skip(1).collect::<Vec<_>>();
    // Whoever starts it with a log opened that one a moment before. Without it the gate does not stand,
    // as none is started where its starter cannot open the log.
    if let Some(file) = arguments::log(&arguments)
        && let Err(error) = write_to(&file)
    {
        say(&format!("cannot open its log {}: {error}", file.display()));
        return ExitCode::FAILURE;
    }
    // The adb server it starts outlives it and is given none of what it writes to.
    for refusal in actingcommand_host_metrics::standard_handles::clear_all_own_inheritance() {
        say(&refusal.to_string());
    }
    let done = match arguments::read(arguments.into_iter()) {
        Ok(Told::Stand(settings)) => run(settings),
        Ok(Told::Leave(port)) => leave(port),
        Err(error) => {
            say(&error.to_string());
            return ExitCode::from(USAGE);
        }
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(fault) => {
            say(&fault.to_string());
            ExitCode::FAILURE
        }
    }
}

/// Stands and serves until the process is ended. It returns when the gate that stands already is this
/// very one, or with what keeps this one from being a gate at all; a port somebody else has does not.
fn run(settings: Settings) -> Result<(), Fault> {
    let machine = SystemMachine::default();
    // Port 0 is a port of the system's choice, so nobody else can have it.
    let mut listener = match settings.port {
        0 => Some(listen::alone_on(0).map_err(Fault::Port)?),
        _ => None,
    };
    let port = match &listener {
        Some(listener) => listener.local_addr().map_err(Fault::Port)?.port(),
        None => settings.port,
    };
    let program = std::env::current_exe().map_err(Fault::OwnFile)?;
    let program_sha256 = machine
        .digest(&program)
        .ok_or_else(|| Fault::OwnFile(ErrorKind::NotFound.into()))?
        .to_string();
    let own = GateStart {
        program,
        program_sha256,
        port,
        server_port: settings.server_port,
        protected_adb: settings.known.protected.path.clone(),
        protected_sha256: settings.known.protected.digest.to_string(),
    };
    // From the channel on it takes the place of whoever stands on its port. Whoever asked for one that
    // comes too late took it for not started and may have gone back to having none.
    if let Some(not_after) = settings.not_after
        && unix_ms() > not_after
    {
        return Err(Fault::Late(not_after));
    }
    let mut before = None;
    let channel = match Channel::take(port) {
        Ok(channel) => channel,
        // Another process has the name: the gate that stands.
        Err(error) if error.kind() == ErrorKind::PermissionDenied => {
            match relieve(&own).map_err(Fault::Unrelieved)? {
                Relieved::TheSame => {
                    note("the same gate stands already");
                    return Ok(());
                }
                Relieved::Ended {
                    listener: taken,
                    mode,
                    process_id,
                } => {
                    listener = taken;
                    before = Some((mode, process_id));
                }
            }
            channel_of_the_ended(port).map_err(Fault::Channel)?
        }
        Err(error) => return Err(Fault::Channel(error)),
    };
    let gate = Arc::new(Gate::new(
        settings.known,
        (port, settings.server_port),
        settings
            .mode
            .or(before.map(|(mode, _)| mode))
            .unwrap_or(Mode::Enforce),
        Box::new(machine),
        Box::new(unix_ms),
        Box::new(|said: &Said| say(&said.to_string())),
    ));
    gate.set_check_device_registration(settings.check_device_registration);
    // The gate stands all the same: with it the port is no other adb's. Nobody passes as the
    // protected adb until its file is the expected one, and each refusal of an adb says so.
    if let Some(refusal) = gate.no_protected_adb() {
        say(&gate.advice(refusal));
    }
    if let Some((_, process_id)) = before {
        gate.note(News::Relieved {
            process_id,
            at_ms: gate.now(),
        });
    }
    // By the port it was told: a gate on one of the system's choice is none of the machine's.
    let elsewhere = Elsewhere::new(Range::of(settings.port, settings.look_below));
    let post = Arc::new(Post::new(gate, own, elsewhere));
    if let Some(listener) = listener {
        post.stand_on(listener);
    }
    let asked = Arc::clone(&post);
    thread::Builder::new()
        .name("adb-gate-channel".to_owned())
        .spawn(move || control::serve(&asked, channel))
        .map_err(Fault::Thread)?;
    post.keep()
}

/// Has the gate on `port` leave and says what is left of it: the adb server, which runs on.
fn leave(port: u16) -> Result<(), Fault> {
    let Some(last) = dismiss(port).map_err(Fault::Undismissed)? else {
        note(&format!("no gate stands on 127.0.0.1:{port}"));
        return Ok(());
    };
    let server_port = last.server_port;
    let server = match last.server {
        Place::Held { process_id } => {
            format!("the adb server on 127.0.0.1:{server_port} is process {process_id} and runs on")
        }
        Place::Trouble(trouble) => {
            format!("of the adb server on 127.0.0.1:{server_port}: {trouble}")
        }
        Place::Pending => format!("no adb server listens on 127.0.0.1:{server_port}"),
    };
    note(&format!(
        "the gate on 127.0.0.1:{port}, process {}, {}, ended; {server}",
        last.process_id,
        last.program.display()
    ));
    Ok(())
}

/// The control channel of a gate that is ending: it is free once that process is gone.
fn channel_of_the_ended(port: u16) -> io::Result<Channel> {
    let until = Instant::now() + CHANNEL;
    loop {
        match Channel::take(port) {
            Err(error) if error.kind() == ErrorKind::PermissionDenied && Instant::now() < until => {
                thread::sleep(LOOK);
            }
            taken => return taken,
        }
    }
}

/// The log the gate was given (`--log`), where all of its lines go then.
static LOG: OnceLock<File> = OnceLock::new();

/// Has the gate write to `file` from here on, also what a thread of it fails with, as it is on standard
/// error else.
fn write_to(file: &Path) -> io::Result<()> {
    let log = OpenOptions::new().create(true).append(true).open(file)?;
    LOG.get_or_init(|| log);
    panic::set_hook(Box::new(|failure| {
        let thread = thread::current();
        let name = thread.name().unwrap_or("<unnamed>");
        put(io::stderr(), &format!("thread '{name}' {failure}\n"));
    }));
    Ok(())
}

/// One line on standard error: what is wrong, or was done to another program.
fn say(text: &str) {
    put(io::stderr(), &line(text));
}

/// One line on standard output: what is as it should be.
fn note(text: &str) {
    put(io::stdout(), &line(text));
}

fn line(text: &str) -> String {
    format!("actingcommand-adb-gate: {text} (at {} ms)\n", unix_ms())
}

/// Writes `line` to the log where the gate was given one, else to `stream`. Nobody may be reading it; the
/// gate goes on, since what it says is counted or answered too.
fn put(mut stream: impl Write, line: &str) {
    let _ = match LOG.get() {
        Some(mut log) => log.write_all(line.as_bytes()),
        None => stream
            .write_all(line.as_bytes())
            .and_then(|()| stream.flush()),
    };
}

/// Now, in milliseconds of the Unix time; 0 for a clock before it.
fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}
