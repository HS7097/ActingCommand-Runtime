// SPDX-License-Identifier: AGPL-3.0-only

//! What the gate's start names, each option with its value behind it:
//!
//! - `--port`: the port it stands on, 0 for one the system chooses;
//! - `--server-port`: the port the real adb server listens on;
//! - `--protected-adb` and `--protected-sha256`: the one adb that passes, its full path and the
//!   SHA-256 its file is expected to have;
//! - `--mode`: `enforce`, `observe` or `off`; without it the mode of the gate whose place this one
//!   takes, else `enforce`;
//! - `--check-device-registration`: `true` (the default) or `false`;
//! - `--allow <sha256>=<path>`, as often as needed: a program that speaks to the adb server itself
//!   and passes too. An adb is none: only the protected one passes;
//! - `--look-below` (since 0.12.198): the folder below which alone the gate looks for other programs' adb
//!   servers on other ports (`elsewhere.rs`). Without it the gate on adb's own port looks on the whole
//!   machine, and one on any other port nowhere. Nobody but a test, whose gate is on another port, gives it;
//! - `--log` (since 0.12.200): the file the gate writes what it has to say to, behind what is in it. Without
//!   it that goes to the standard output and error it was started with, which whoever starts it leads to the
//!   same log; WMI can give it none (`crates/adb-gate-link/src/wmi.rs`);
//! - `--not-after` (since 0.12.205): the moment past which the gate does not stand any more, in milliseconds
//!   of the Unix time. Whoever has WMI start it waits for no longer and takes it for not started then, and a
//!   gate that came later would end what stands on its port all the same. Without it the gate stands
//!   whenever it comes, as one a person starts does.
//!
//! Or, alone, `--leave` with the port of a gate that stands: that one ends and starts no adb server any
//! more, and this program stands nowhere.

use crate::peer::{Digest, Known, NamedProgram, is_adb};
use actingcommand_adb_gate_link::Mode;
use std::ffi::OsString;
use std::fmt;
use std::path::PathBuf;

/// What the program was started for.
#[derive(Debug)]
pub(crate) enum Told {
    Stand(Settings),
    /// Have the gate on this port leave.
    Leave(u16),
}

/// What the gate works with.
#[derive(Debug)]
pub(crate) struct Settings {
    pub(crate) port: u16,
    pub(crate) server_port: u16,
    pub(crate) mode: Option<Mode>,
    pub(crate) check_device_registration: bool,
    pub(crate) known: Known,
    pub(crate) look_below: Option<PathBuf>,
    /// In milliseconds of the Unix time.
    pub(crate) not_after: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Problem {
    Unknown,
    Twice,
    WithoutValue,
    BadValue,
    Missing,
    ServerOnTheGatesPort,
    AdbOnTheList,
    NotAlone,
}

/// Why the arguments are none of a start: the option and what is wrong with it.
#[derive(Debug)]
pub(crate) struct ArgumentError {
    option: String,
    problem: Problem,
}

impl fmt::Display for ArgumentError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let told = match self.problem {
            Problem::Unknown => "is no option of the gate",
            Problem::Twice => "is given twice",
            Problem::WithoutValue => "has no value",
            Problem::BadValue => "has a value it cannot have",
            Problem::Missing => "is missing",
            Problem::ServerOnTheGatesPort => "is the port the gate stands on",
            Problem::AdbOnTheList => "names an adb; only the protected one passes",
            Problem::NotAlone => "has more behind it than its port",
        };
        write!(formatter, "{} {told}", self.option)
    }
}

const LEAVE: &str = "--leave";
const LOG: &str = "--log";

const OPTIONS: [&str; 10] = [
    "--port",
    "--server-port",
    "--protected-adb",
    "--protected-sha256",
    "--mode",
    "--check-device-registration",
    "--look-below",
    LOG,
    "--not-after",
    "--allow",
];

/// The file behind `--log`. It is looked for before the rest is read, so that what is wrong with that is
/// said there too.
pub(crate) fn log(arguments: &[OsString]) -> Option<PathBuf> {
    let [_, file] = arguments
        .as_chunks::<2>()
        .0
        .iter()
        .find(|option| option[0] == LOG)?;
    full_path(file.to_str()?)
}

pub(crate) fn read(mut arguments: impl Iterator<Item = OsString>) -> Result<Told, ArgumentError> {
    let (mut port, mut server_port, mut mode) = (None, None, None);
    let mut check_device_registration = None;
    let (mut adb, mut digest, mut listed) = (None, None, Vec::new());
    let (mut look_below, mut log, mut not_after) = (None, None, None);
    let mut first = true;
    while let Some(option) = arguments.next() {
        let option = option.to_string_lossy().into_owned();
        if std::mem::take(&mut first) && option == LEAVE {
            return leaving(arguments).map_err(|problem| ArgumentError { option, problem });
        }
        let wrong = |problem| ArgumentError {
            option: option.clone(),
            problem,
        };
        if !OPTIONS.contains(&option.as_str()) {
            return Err(wrong(Problem::Unknown));
        }
        let value = arguments
            .next()
            .ok_or_else(|| wrong(Problem::WithoutValue))?
            .into_string()
            .map_err(|_| wrong(Problem::BadValue))?;
        match option.as_str() {
            "--port" => take(&mut port, value.parse::<u16>().ok()),
            "--server-port" => take(
                &mut server_port,
                value.parse::<u16>().ok().filter(|port| *port != 0),
            ),
            "--protected-adb" => take(&mut adb, full_path(&value)),
            "--protected-sha256" => take(&mut digest, Digest::read(&value)),
            "--mode" => take(&mut mode, Mode::named(&value)),
            "--check-device-registration" => {
                take(&mut check_device_registration, value.parse().ok())
            }
            "--look-below" => take(&mut look_below, full_path(&value)),
            // It is open already ([`log`]).
            LOG => take(&mut log, full_path(&value)),
            "--not-after" => take(&mut not_after, value.parse().ok()),
            _ => listed_program(&value).map(|program| listed.push(program)),
        }
        .map_err(wrong)?;
    }
    let missing = |option: &str| ArgumentError {
        option: option.to_owned(),
        problem: Problem::Missing,
    };
    let port = port.ok_or_else(|| missing("--port"))?;
    let server_port = server_port.ok_or_else(|| missing("--server-port"))?;
    if port == server_port {
        return Err(ArgumentError {
            option: "--server-port".to_owned(),
            problem: Problem::ServerOnTheGatesPort,
        });
    }
    Ok(Told::Stand(Settings {
        port,
        server_port,
        mode,
        check_device_registration: check_device_registration.unwrap_or(true),
        known: Known::new(
            NamedProgram {
                path: adb.ok_or_else(|| missing("--protected-adb"))?,
                digest: digest.ok_or_else(|| missing("--protected-sha256"))?,
            },
            listed,
        ),
        look_below,
        not_after,
    }))
}

/// The port behind `--leave`, with nothing behind it.
fn leaving(mut arguments: impl Iterator<Item = OsString>) -> Result<Told, Problem> {
    let port = arguments.next().ok_or(Problem::WithoutValue)?;
    let port = port.to_str().and_then(|port| port.parse::<u16>().ok());
    let port = port.filter(|port| *port != 0).ok_or(Problem::BadValue)?;
    if arguments.next().is_some() {
        return Err(Problem::NotAlone);
    }
    Ok(Told::Leave(port))
}

/// Puts `value` in its empty place; `None` is a value the option cannot have.
fn take<T>(place: &mut Option<T>, value: Option<T>) -> Result<(), Problem> {
    if place.is_some() {
        return Err(Problem::Twice);
    }
    *place = Some(value.ok_or(Problem::BadValue)?);
    Ok(())
}

fn full_path(value: &str) -> Option<PathBuf> {
    Some(PathBuf::from(value)).filter(|path| path.is_absolute())
}

/// One program of the list, `<sha256>=<path>`.
fn listed_program(value: &str) -> Result<NamedProgram, Problem> {
    let (digest, path) = value.split_once('=').ok_or(Problem::BadValue)?;
    let program = NamedProgram {
        path: full_path(path).ok_or(Problem::BadValue)?,
        digest: Digest::read(digest).ok_or(Problem::BadValue)?,
    };
    if is_adb(&program.path) {
        return Err(Problem::AdbOnTheList);
    }
    Ok(program)
}
