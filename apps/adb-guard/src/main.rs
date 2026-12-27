// SPDX-License-Identifier: AGPL-3.0-only

//! `actingcommand-adb-guard` (since 0.12.194; `contracts/linear-steps.md`, "External steps", "The adb
//! guard"): what the Runtime hands an external program wherever it hands an adb. It takes adb's
//! command line, runs the instance's real adb for the commands on its list (`allow.rs`) and refuses
//! every other: nothing is run, one line on standard error, the exit code 1, and one line in the
//! file the Runtime named, by which the Runtime tells what was refused.
//!
//! An allowed command runs with the guard's own standard streams and its exit code is the guard's;
//! of the two lists that name every device only the lent one's rows are handed on. The real adb runs
//! in a job that ends with the guard (`job.rs`): a program that ends the adb it started ends the
//! real one too, and the guard never leaves an adb server behind. For the same reason it starts
//! none: adb's client starts a server where it finds none, and that one would end with the guard and
//! drop every device that came back through it, so a command that asks the server is refused while
//! none listens. The look comes right before the command; a server that ends between the two is not
//! seen.
//!
//! A port forward is removed only by the step that made it: the guard notes each one it makes in
//! the step's file, beside its refusals.
//!
//! What it reads from its environment is the Runtime's
//! (`actingcommand_contract::external_adb`); without it the guard refuses everything.
//!
//! It is no sandbox: a program that brings its own adb, or speaks to the adb server itself, does not
//! go through it.

mod allow;
mod job;

#[cfg(test)]
mod gate_adb_guard;

use crate::allow::{Allowed, Lent, held, judge, made, made_end, made_line, own_rows, subcommand};
use actingcommand_contract::external_adb::{
    ADB_GUARD_ADB_ENV, ADB_GUARD_DEVICE_ENV, ADB_GUARD_REFUSALS_ENV, ADB_GUARD_SERVER_PORT_ENV,
    AdbRefusal, RefusedAdbCommand,
};
use actingcommand_device::{AdbServerSystem, SystemAdbServer};
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The exit code of a refused command and of one that could not run, adb's own for a failure.
const FAILED: i32 = 1;

/// adb's variables that choose a device or a server: the real adb gets none of the program's.
const ADB_CHOICES: [&str; 4] = [
    "ANDROID_SERIAL",
    "ADB_SERVER_SOCKET",
    "ANDROID_ADB_SERVER_ADDRESS",
    ADB_SERVER_PORT,
];
/// The one of them the guard sets itself, to the Runtime's server.
const ADB_SERVER_PORT: &str = "ANDROID_ADB_SERVER_PORT";

/// What the Runtime gave the guard through the program's environment.
struct Settings {
    adb: OsString,
    device: String,
    server_port: u16,
    refusals: PathBuf,
}

impl Settings {
    fn read() -> Option<Self> {
        let text = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
        Some(Self {
            adb: std::env::var_os(ADB_GUARD_ADB_ENV).filter(|path| !path.is_empty())?,
            device: text(ADB_GUARD_DEVICE_ENV)?,
            server_port: text(ADB_GUARD_SERVER_PORT_ENV)?.parse().ok()?,
            refusals: PathBuf::from(text(ADB_GUARD_REFUSALS_ENV)?),
        })
    }

    /// The real adb with `arguments`, on the Runtime's server and with no window of its own.
    fn adb<I>(&self, arguments: I) -> Command
    where
        I: IntoIterator<Item = OsString>,
    {
        let mut command = Command::new(&self.adb);
        command.args(arguments);
        for name in ADB_CHOICES {
            command.env_remove(name);
        }
        command.env(ADB_SERVER_PORT, self.server_port.to_string());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            /// `CREATE_NO_WINDOW`.
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        command
    }
}

fn main() {
    let arguments = std::env::args_os().skip(1).collect::<Vec<_>>();
    std::process::exit(run(&arguments));
}

fn run(arguments: &[OsString]) -> i32 {
    // Judged as text; a word that is none keeps a mark no word of the list holds, and an allowed
    // line is run with the words as they came.
    let words = arguments
        .iter()
        .map(|word| word.to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    let Some(settings) = Settings::read() else {
        say("refused by the ActingCommand adb guard: no external step started it");
        return FAILED;
    };
    let lent = Lent {
        device: &settings.device,
        server_port: settings.server_port,
    };
    let allowed = match judge(&words, &lent) {
        Err(refused) => return refuse(&settings.refusals, refused),
        Ok(allowed) => allowed,
    };
    let refused = |refusal| {
        refuse(
            &settings.refusals,
            RefusedAdbCommand {
                word: subcommand(&words, &lent),
                refusal,
            },
        )
    };
    if allowed != Allowed::WithoutServer && !server_there(settings.server_port) {
        return refused(AdbRefusal::ServerNotFound);
    }
    let ran = match allowed {
        Allowed::Forwarded | Allowed::WithoutServer => forward(&settings, arguments),
        Allowed::DeviceList | Allowed::ForwardList => list(&settings, arguments),
        Allowed::ForwardMade { local } => match held_elsewhere(&settings, &words[local]) {
            Ok(false) => make_forward(&settings, arguments, &words[local]),
            Ok(true) => return refused(AdbRefusal::DeviceNotLent),
            Err(error) => Err(error),
        },
        Allowed::ForwardRemoved { local } => match made_by_the_step(&settings, &words[local]) {
            Ok(true) => forward(&settings, arguments),
            Ok(false) => return refused(AdbRefusal::DeviceNotLent),
            Err(error) => Err(error),
        },
    };
    ran.unwrap_or_else(|error| {
        say(&format!(
            "the ActingCommand adb guard could not run adb: {error}"
        ));
        FAILED
    })
}

/// One line on standard error. A program that does not take it changes nothing: the exit code says
/// the same.
fn say(text: &str) {
    let _ = writeln!(io::stderr(), "adb: {text}");
}

/// Refuses: the line for the Runtime, then the line on standard error. A refusal that could not be
/// written down is said too, and is one all the same.
fn refuse(refusals: &Path, refused: RefusedAdbCommand) -> i32 {
    let recorded = note(refusals, &refused.line());
    say(&format!(
        "refused by the ActingCommand adb guard: {} {}",
        refused.word, refused.refusal
    ));
    if let Err(error) = recorded {
        say(&format!(
            "the ActingCommand adb guard could not record it: {error}"
        ));
    }
    FAILED
}

/// Puts `line` at the end of the step's file: one write of the whole line, so that two guards at
/// once keep both.
fn note(file: &Path, line: &str) -> io::Result<()> {
    OpenOptions::new()
        .append(true)
        .create(true)
        .open(file)
        .and_then(|mut file| file.write_all(line.as_bytes()))
}

/// Whether an adb server listens on `port` of this machine now, read as the Runtime reads it (the
/// system's table of listening sockets): no adb runs and no socket is opened. A read the system
/// refuses counts as none, since nothing then says there is one.
fn server_there(port: u16) -> bool {
    matches!(SystemAdbServer.listening(port), Ok(Some(_)))
}

/// Runs the line as it came, with the guard's own streams.
fn forward(settings: &Settings, arguments: &[OsString]) -> io::Result<i32> {
    let (_job, mut child) = job::start(&mut settings.adb(arguments.iter().cloned()))?;
    Ok(child.wait()?.code().unwrap_or(FAILED))
}

/// Runs a list and hands on the lent device's rows of it.
fn list(settings: &Settings, arguments: &[OsString]) -> io::Result<i32> {
    let (code, output) = captured(settings, arguments.iter().cloned())?;
    let mut standard_output = io::stdout().lock();
    standard_output.write_all(&own_rows(&output, &settings.device))?;
    standard_output.flush()?;
    Ok(code)
}

/// adb's list of port forwards; `None` when it does not come.
fn forwards(settings: &Settings) -> io::Result<Option<Vec<u8>>> {
    let (code, forwards) = captured(settings, ["forward", "--list"].map(OsString::from))?;
    Ok((code == 0).then_some(forwards))
}

/// Whether another device holds the local end `local` of a port forward; a list that does not come
/// counts as one, since nothing then says whose it is.
fn held_elsewhere(settings: &Settings, local: &str) -> io::Result<bool> {
    Ok(forwards(settings)?
        .is_none_or(|list| held(&list, local, |holder| holder != settings.device)))
}

/// Makes a port forward whose local end is `local`, hands on what adb printed (the port it bound)
/// and notes the forward as the step's. One that could not be noted is made all the same, and is
/// said: no later guard removes it.
fn make_forward(settings: &Settings, arguments: &[OsString], local: &str) -> io::Result<i32> {
    let (code, printed) = captured(settings, arguments.iter().cloned())?;
    if code == 0
        && let Err(error) = note(&settings.refusals, &made_line(&made_end(local, &printed)))
    {
        say(&format!(
            "the ActingCommand adb guard could not note the forward it made: {error}"
        ));
    }
    let mut standard_output = io::stdout().lock();
    standard_output.write_all(&printed)?;
    standard_output.flush()?;
    Ok(code)
}

/// Whether the port forward whose local end is `local` is one this step made and the lent device
/// alone holds it now; a list that does not come says neither.
fn made_by_the_step(settings: &Settings, local: &str) -> io::Result<bool> {
    let notes = match fs::read(&settings.refusals) {
        Ok(notes) => notes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    };
    if !made(&String::from_utf8_lossy(&notes), local) {
        return Ok(false);
    }
    Ok(forwards(settings)?.is_some_and(|list| {
        held(&list, local, |holder| holder == settings.device)
            && !held(&list, local, |holder| holder != settings.device)
    }))
}

/// The exit code and the standard output of the real adb with `arguments`, its standard error the
/// guard's.
fn captured<I>(settings: &Settings, arguments: I) -> io::Result<(i32, Vec<u8>)>
where
    I: IntoIterator<Item = OsString>,
{
    let mut command = settings.adb(arguments);
    command.stdin(Stdio::null()).stdout(Stdio::piped());
    let (_job, child) = job::start(&mut command)?;
    let output = child.wait_with_output()?;
    Ok((output.status.code().unwrap_or(FAILED), output.stdout))
}
