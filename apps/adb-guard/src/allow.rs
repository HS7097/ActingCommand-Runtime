// SPDX-License-Identifier: AGPL-3.0-only

//! The guard's list (`contracts/linear-steps.md`, "External steps", "The adb guard"): which adb
//! command lines run and which are refused. A closed list: what it does not name is refused, and so
//! is what it cannot tell. Pure: the words in, the judgment out.
//!
//! adb reads its global options up to the first word that is none, which is the subcommand; only
//! `wait-for-device` may be followed by another subcommand, which adb runs once the device is
//! there, so that one is judged too.

use actingcommand_contract::external_adb::{
    AdbRefusal, OTHER_ADB_WORD, RefusedAdbCommand, adb_word,
};

/// What the step lends.
pub(crate) struct Lent<'a> {
    /// The one device, as adb names it. An emulator's name on adb is its `HOST:PORT`, so it is the
    /// address `connect` takes too.
    pub(crate) device: &'a str,
    /// The port of the one adb server.
    pub(crate) server_port: u16,
}

/// How an allowed command runs. Every one but [`Self::WithoutServer`] asks the adb server, and runs
/// only while there is one: adb's client starts a server where it finds none, and that one would
/// end with the guard's job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Allowed {
    /// With the guard's own streams; its exit code is the guard's.
    Forwarded,
    /// As [`Self::Forwarded`]; adb answers it by itself (`version`).
    WithoutServer,
    /// The device list: of its output the heading and the lent device's row are handed on.
    DeviceList,
    /// The list of port forwards: of its output the lent device's rows are handed on.
    ForwardList,
    /// A port forward made whose local end is the word at `local`: only when no other device holds
    /// that end (adb's server gives it away whoever holds it).
    ForwardMade { local: usize },
    /// A port forward removed whose local end is the word at `local`: only one this step's program
    /// made on the lent device (adb's server takes away whatever has that name).
    ForwardRemoved { local: usize },
}

/// The global options before the subcommand.
struct Globals {
    /// The place of the subcommand.
    command: usize,
    /// `-s` names the lent device.
    named: bool,
    /// The first of them that is refused.
    refusal: Option<AdbRefusal>,
}

fn read_globals(words: &[String], lent: &Lent<'_>) -> Globals {
    let mut globals = Globals {
        command: 0,
        named: false,
        refusal: None,
    };
    let port = lent.server_port.to_string();
    while let Some(word) = words.get(globals.command) {
        if !word.starts_with('-') {
            break;
        }
        let value = words.get(globals.command + 1).map(String::as_str);
        let refusal = match (word.as_str(), value) {
            ("-s", Some(device)) if device == lent.device => {
                globals.named = true;
                None
            }
            ("-s", Some(_)) => Some(AdbRefusal::DeviceNotLent),
            // The server every command goes to anyway, spelled out.
            ("-H", Some("localhost" | "127.0.0.1")) => None,
            ("-P", Some(written)) if written == port => None,
            ("-L", Some(written))
                if written.strip_prefix("tcp:").is_some_and(|place| {
                    let place = place
                        .strip_prefix("localhost:")
                        .or_else(|| place.strip_prefix("127.0.0.1:"))
                        .unwrap_or(place);
                    place == port
                }) =>
            {
                None
            }
            _ => Some(AdbRefusal::OptionNotAllowed),
        };
        globals.refusal = globals.refusal.or(refusal);
        // The options that take a value take the next word, whatever became of them.
        globals.command += match word.as_str() {
            "-s" | "-t" | "-H" | "-P" | "-L" => 2,
            _ => 1,
        };
    }
    globals
}

/// Whether the command line `words` (without the program) runs, and how; else its refusal: the
/// subcommand's word and the class. A subcommand that is not on the list is told as that, whatever
/// else is wrong with the line.
pub(crate) fn judge(words: &[String], lent: &Lent<'_>) -> Result<Allowed, RefusedAdbCommand> {
    let globals = read_globals(words, lent);
    if globals.command >= words.len() {
        return Err(RefusedAdbCommand {
            word: OTHER_ADB_WORD,
            refusal: globals.refusal.unwrap_or(AdbRefusal::CommandNotAllowed),
        });
    }
    judge_command(words, globals.command, &globals, lent, false)
}

/// The word a refusal of the command line `words` that comes after its judgment is recorded by.
pub(crate) fn subcommand(words: &[String], lent: &Lent<'_>) -> &'static str {
    words
        .get(read_globals(words, lent).command)
        .map_or(OTHER_ADB_WORD, |command| adb_word(command))
}

/// The subcommand at `at`; `waited` for one behind `wait-for-device`.
fn judge_command(
    words: &[String],
    at: usize,
    globals: &Globals,
    lent: &Lent<'_>,
    waited: bool,
) -> Result<Allowed, RefusedAdbCommand> {
    let command = words[at].as_str();
    let first = at + 1;
    let rest = words[first..]
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>();
    let refuse = |refusal| {
        Err(RefusedAdbCommand {
            word: adb_word(command),
            refusal,
        })
    };
    let (form, for_a_device) = match command {
        // What `shell` and `exec-out` run on the device is the program's: a narrower look at that
        // text (the power key, the system's settings, an uninstall) would have its place here.
        "shell" | "exec-out" | "push" | "pull" | "get-state" => (Some(Allowed::Forwarded), true),
        "wait-for-device" if waited => (None, true),
        "wait-for-device" if rest.is_empty() => (Some(Allowed::Forwarded), true),
        "wait-for-device" => {
            let then = match judge_command(words, first, globals, lent, true)? {
                // The wait itself asks the server.
                Allowed::WithoutServer => Allowed::Forwarded,
                then => then,
            };
            (Some(then), true)
        }
        "forward" => (forward_form(&rest, first, lent.server_port), true),
        "reverse" => (reverse_form(&rest, lent.server_port), true),
        "devices" => (
            matches!(rest.as_slice(), [] | ["-l"]).then_some(Allowed::DeviceList),
            false,
        ),
        "version" => (rest.is_empty().then_some(Allowed::WithoutServer), false),
        "connect" => match rest.as_slice() {
            [address] if *address == lent.device => (Some(Allowed::Forwarded), false),
            [_] => return refuse(AdbRefusal::DeviceNotLent),
            _ => (None, false),
        },
        _ => return refuse(AdbRefusal::CommandNotAllowed),
    };
    if let Some(refusal) = globals.refusal {
        return refuse(refusal);
    }
    let Some(allowed) = form else {
        return refuse(AdbRefusal::FormNotAllowed);
    };
    if for_a_device && !globals.named {
        return refuse(AdbRefusal::DeviceNotNamed);
    }
    Ok(allowed)
}

/// The forms of `forward`: its list, one forward removed, one made; never `--remove-all`, which
/// takes every device's, nor one with an end that is not the step's to name ([`end_allowed`]).
fn forward_form(rest: &[&str], first: usize, server_port: u16) -> Option<Allowed> {
    let allowed = |end: &str| end_allowed(end, server_port);
    match rest {
        ["--list"] => Some(Allowed::ForwardList),
        ["--remove", local] if allowed(local) => Some(Allowed::ForwardRemoved { local: first + 1 }),
        ["--no-rebind", local, remote] if allowed(local) && allowed(remote) => {
            Some(Allowed::ForwardMade { local: first + 1 })
        }
        [local, remote] if allowed(local) && allowed(remote) => {
            Some(Allowed::ForwardMade { local: first })
        }
        _ => None,
    }
}

/// The forms of `reverse`, whose list and ends are the lent device's own: as [`forward_form`]'s.
fn reverse_form(rest: &[&str], server_port: u16) -> Option<Allowed> {
    let allowed = |end: &str| end_allowed(end, server_port);
    match rest {
        ["--list"] => Some(Allowed::Forwarded),
        ["--remove", place] if allowed(place) => Some(Allowed::Forwarded),
        ["--no-rebind", place, host] if allowed(place) && allowed(host) => Some(Allowed::Forwarded),
        [place, host] if allowed(place) && allowed(host) => Some(Allowed::Forwarded),
        _ => None,
    }
}

/// Whether `end` may be an end of a port forward or a reverse, on either side. The adb server's own
/// port `server_port` may not. adb keeps the server's listener in the list of the forwards, under
/// the name `tcp:<port>`: `forward --remove` of that name takes it away, which stops the server for
/// everyone, `forward --list` never shows it, and a `reverse` to it hands every device to the lent
/// one. The port is compared as the number adb reads (`tcp:05037`, `tcp:localhost:5037`), and a TCP
/// end whose last part is no plain decimal number, with a host before it or without one, or whose
/// parts before it are no host, may be it to adb, so it is refused too. Neither may an end that
/// begins as an option, or one with white space (adb's list parts its columns by it) or a `;` (adb
/// parts its own request by it).
fn end_allowed(end: &str, server_port: u16) -> bool {
    if end.is_empty()
        || end.starts_with('-')
        || end.contains(|c: char| c == ';' || c.is_whitespace() || c.is_control())
    {
        return false;
    }
    // Wherever it stands: a word of adb's own request (`norebind:`) may come before it.
    let spelled = end.to_ascii_lowercase();
    let Some((_, place)) = spelled.split_once("tcp:") else {
        return true;
    };
    // The port is the last part, with a host before it or without one: decimal digits alone, since
    // adb reads a number and leaves what follows it (`tcp:localhost:5037x`).
    let port = place.rsplit(':').next().unwrap_or_default();
    port.bytes().all(|byte| byte.is_ascii_digit())
        && place.split(':').all(|part| match part.parse::<u16>() {
            Ok(port) => port != server_port,
            Err(_) => is_host(part),
        })
}

/// Whether `part`, in lowercase, reads as a host's name or address and as no number.
fn is_host(part: &str) -> bool {
    !part.starts_with("0x")
        && part.contains(|c: char| c == '.' || c.is_ascii_alphabetic())
        && part
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

/// The first word of a row, the device it is about.
fn row_device(line: &[u8]) -> &[u8] {
    line.split(u8::is_ascii_whitespace)
        .next()
        .unwrap_or_default()
}

/// Of the output of a list the heading, the empty lines and the rows of `device`, each byte as adb
/// wrote it: programs read the list by its form (`<serial>\tdevice`).
pub(crate) fn own_rows(output: &[u8], device: &str) -> Vec<u8> {
    output
        .split_inclusive(|byte| *byte == b'\n')
        .filter(|line| {
            line.starts_with(b"List of devices")
                || line.iter().all(u8::is_ascii_whitespace)
                || row_device(line) == device.as_bytes()
        })
        .flatten()
        .copied()
        .collect()
}

/// Whether, in adb's list of port forwards (`<serial> <local> <remote>` a row), a device that `by`
/// takes holds the local end `local`.
pub(crate) fn held(list: &[u8], local: &str, by: impl Fn(&str) -> bool) -> bool {
    String::from_utf8_lossy(list).lines().any(|line| {
        let mut parts = line.split_whitespace();
        parts.next().is_some_and(&by) && parts.next() == Some(local)
    })
}

/// What a line of the step's file begins with that notes a port forward the guard made, so that a
/// later guard of the same step knows it for the step's own.
const MADE: &str = "forward_made ";

/// The local end adb gave a port forward made with the end `local`, `printed` its standard output:
/// adb names a TCP end by the port it bound, which it prints (the one `tcp:0` left to the system
/// too), and any other by its own word.
pub(crate) fn made_end(local: &str, printed: &[u8]) -> String {
    match String::from_utf8_lossy(printed).trim().parse::<u16>() {
        Ok(port) => format!("tcp:{port}"),
        Err(_) => local.to_owned(),
    }
}

/// The line that notes the port forward whose local end is `local`.
pub(crate) fn made_line(local: &str) -> String {
    format!("{MADE}{local}\n")
}

/// Whether `notes`, the text of the step's file, says the step made the forward `local`.
pub(crate) fn made(notes: &str, local: &str) -> bool {
    notes
        .lines()
        .any(|line| line.strip_prefix(MADE) == Some(local))
}
