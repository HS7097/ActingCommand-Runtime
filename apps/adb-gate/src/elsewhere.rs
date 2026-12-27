// SPDX-License-Identifier: AGPL-3.0-only

//! Other programs' adb servers on other ports than adb's own (since 0.12.198; the owner's ruling of
//! 12-27: another program's adb is not to come up). The gate keeps them from adb's own port by standing on
//! it. One that is started on another port takes the phones on USB from the real server all the same, so
//! the gate looks for them for as long as it stands, and ends them.
//!
//! Clients are refused at the gate and never ended. A process that was ended cannot be brought back, so all
//! of this has to be known of it, twice, the second time while it is held (`Machine::end`):
//!
//! - the file it runs goes by adb's own name and is not the protected adb. Whatever that one runs, on
//!   whichever port, is never ended here;
//! - it was started as a server: the words by which an adb becomes one are among the options its command
//!   line begins with ([`starts_a_server`]), which no command for a device has;
//! - it listens on a TCP port, and none of its ports is the real server's. Whoever has that one may be what
//!   the Runtime's own adb speaks to: it is said as the trouble of that port (`post.rs`) and left;
//! - its adb is not the one another installation of this software has (`occupant.rs`);
//! - the mode is not `off`. `observe` is of who connects alone and ends them as `enforce` does.
//!
//! It is ended at every look that finds it, however often something starts it again: it is not to be up. What
//! has a bound is how often that is said (`record.rs`), never how often it is done.
//!
//! What lacks one of these is no such server, and nothing is said of it. Where one of them cannot be told of
//! what may be one by the others, it is left and that is said: an adb whose process, file or command line
//! cannot be read, as another user's, and a program of another name that was started with an adb server's
//! words. So is one the system does not let the gate end, as one that runs with more rights, which is tried
//! again ever less often. One that is gone by itself when it was to be ended is nothing to say.
//!
//! The one process this must never end is the real server. It runs the protected adb and it has the real
//! server's port, and each of the two alone keeps it. Another server of the protected adb, as the one from
//! before the configured port was changed, is left as well, and told: it takes the phones too.

use crate::judge::Mode;
use crate::occupant::{about, of_another_installation, untold};
use crate::peer::{Known, Machine, NotEnded, Ports, RunningProcess, is_adb};
use crate::record::KEPT;
use actingcommand_adb_gate_link::{AdbGateTrouble, LeftServer, ProtectedServer, Trouble};
use actingcommand_contract::adb_child::DEFAULT_ADB_SERVER_PORT;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long a process the system did not let the gate end is left before it is tried again: this long after
/// the first time, and after each further one twice as long as before, up to [`LONGEST_PAUSE`].
const FIRST_PAUSE: Duration = Duration::from_secs(60);
const LONGEST_PAUSE: Duration = Duration::from_secs(60 * 60);
/// How long it is not said again that a program's server was left, for the same reason.
const SAID_FOR: Duration = Duration::from_secs(24 * 60 * 60);

/// Where a gate looks for them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Range {
    /// On the whole machine: the gate on adb's own port, the one gate of the machine.
    Machine,
    /// Among the programs below this folder alone: a gate that was told so, as a test's is.
    Below(PathBuf),
    /// Nowhere: any other gate.
    Nowhere,
}

impl Range {
    /// The range of a gate that was told to stand on `port` and, if it was, to look below `folder` alone.
    pub(crate) fn of(port: u16, folder: Option<PathBuf>) -> Self {
        match folder {
            Some(folder) => Self::Below(folder),
            None if port == DEFAULT_ADB_SERVER_PORT => Self::Machine,
            None => Self::Nowhere,
        }
    }

    /// Whether the program whose file is `file`, as far as that is known, is in it.
    fn has(&self, machine: &dyn Machine, file: Option<&Path>) -> bool {
        match self {
            Self::Machine => true,
            Self::Below(folder) => file
                .zip(machine.resolved(folder))
                .is_some_and(|(file, folder)| file.starts_with(folder)),
            Self::Nowhere => false,
        }
    }
}

/// What a look goes by.
#[derive(Clone, Copy)]
pub(crate) struct Sight<'a> {
    pub(crate) machine: &'a dyn Machine,
    pub(crate) known: &'a Known,
    /// The real server's port.
    pub(crate) server_port: u16,
    /// The gate's mode at the moment it is asked for.
    pub(crate) mode: &'a dyn Fn() -> Mode,
}

/// What a process that listens is to the gate.
#[derive(Debug, PartialEq, Eq)]
enum Listener {
    /// No adb server of another program's.
    NoneOfTheirs,
    /// A server of the protected adb that is not the real one. It is not another program's either.
    Protected,
    /// Another program's adb server.
    Theirs(RunningProcess),
    /// It may be one, and nobody can say: the program it runs, where that is known.
    Untold(Option<PathBuf>),
}

impl Sight<'_> {
    /// The ports the process `id` listens on now; `None` when it listens on none, or nobody can say.
    fn ports_of(&self, id: u32) -> Option<BTreeSet<u16>> {
        let mut listening = self.machine.listening().ok()?;
        listening.remove(&id)
    }

    /// Tells what the process `id` is, which listens on `ports` and, by the system's list of processes, is
    /// `named` as adb is.
    fn judge(&self, range: &Range, id: u32, ports: &BTreeSet<u16>, named: bool) -> Listener {
        if ports.contains(&self.server_port) {
            return Listener::NoneOfTheirs;
        }
        let Some(process) = self.machine.process(id) else {
            // Most of these are the system's own; an adb among them is told by its name alone.
            return if named && range.has(self.machine, None) {
                Listener::Untold(None)
            } else {
                Listener::NoneOfTheirs
            };
        };
        let serves = self
            .machine
            .command_line(id)
            .map(|line| starts_a_server(&line));
        if serves == Some(false) {
            return Listener::NoneOfTheirs;
        }
        let file = self.machine.resolved(&process.image);
        let protected = self.machine.resolved(&self.known.protected.path);
        if !range.has(self.machine, file.as_deref()) {
            return Listener::NoneOfTheirs;
        }
        if file.is_some() && file == protected {
            return if serves == Some(true) {
                Listener::Protected
            } else {
                Listener::NoneOfTheirs
            };
        }
        let untold = Listener::Untold(Some(process.image.clone()));
        let goes_by_adbs_name = is_adb(file.as_deref().unwrap_or(&process.image));
        match (goes_by_adbs_name, serves) {
            (false, None) => Listener::NoneOfTheirs,
            // Without both files nobody can say that the one is not the other.
            (true, Some(true)) if file.is_some() && protected.is_some() => {
                match of_another_installation(self.machine, self.known, &process.image) {
                    Some(false) => Listener::Theirs(process),
                    Some(true) => Listener::NoneOfTheirs,
                    None => untold,
                }
            }
            _ => untold,
        }
    }
}

/// Whether the adb that was started with `line` is a server itself, by what adb makes of its words: those
/// before the first one that is no option of its own say it, `server` with `fork-server`, which an adb
/// starts its server with, or with `nodaemon`, which a person or a program does. `server` alone and
/// `start-server` only start another process. What stands behind a command is the command's.
fn starts_a_server(line: &str) -> bool {
    /// The options whose value is the next word, and those that may have it right behind them.
    const WITH_A_VALUE: [&str; 7] = ["-H", "-L", "-P", "-s", "-t", "--one-device", "--reply-fd"];
    const JOINED: [&str; 4] = ["-H", "-P", "-s", "-t"];
    const WITHOUT: [&str; 4] = ["-a", "-d", "-e", "--exit-on-write-error"];
    // The first word is the program.
    let mut words = words(line).into_iter().skip(1);
    let (mut server, mut stays) = (false, false);
    while let Some(word) = words.next() {
        let word = word.as_str();
        if word == "server" {
            server = true;
        } else if word == "fork-server" || word == "nodaemon" {
            stays = true;
        } else if WITH_A_VALUE.contains(&word) {
            words.next();
        } else if !WITHOUT.contains(&word) && !JOINED.iter().any(|option| word.starts_with(option))
        {
            break;
        }
    }
    server && stays
}

/// The words of a command line: what blanks part, but for those between quotation marks, which are left
/// out. One that is to stand in a word itself is not told from the others; only what a command is given has
/// such, behind every word that is looked for here.
fn words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = None::<String>;
    let mut quoted = false;
    for letter in line.chars() {
        match letter {
            '"' => {
                quoted = !quoted;
                word.get_or_insert_default();
            }
            ' ' | '\t' if !quoted => words.extend(word.take()),
            letter => word.get_or_insert_default().push(letter),
        }
    }
    words.extend(word);
    words
}

/// One thing a look came to.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Found {
    /// Another program's adb server was ended; `port` is the lowest it listened on.
    Ended {
        process_id: u32,
        process: RunningProcess,
        port: u16,
    },
    /// What is one, or may be, was left; `new` where that is to be said.
    Left { server: LeftServer, new: bool },
}

/// A process the system did not let the gate end.
#[derive(Debug)]
struct NotLetGo {
    process: RunningProcess,
    /// The system's number, the last time it was tried.
    refused: u32,
    /// How long it is left after that, and until when.
    pause: Duration,
    until: Duration,
}

/// The ones that still listen, by their ids. It is the process that is left, not its program: another one
/// of the same program is tried at once.
#[derive(Debug, Default)]
struct Withstanding(BTreeMap<u32, NotLetGo>);

impl Withstanding {
    /// The system's number, while the process `id` is not to be tried again yet at `now`.
    fn rests(&self, id: u32, process: &RunningProcess, now: Duration) -> Option<u32> {
        self.0
            .get(&id)
            .filter(|left| left.process == *process && now < left.until)
            .map(|left| left.refused)
    }

    /// The system did not let the process `id` go at `now`, with the number `refused`.
    fn note(&mut self, id: u32, process: &RunningProcess, refused: u32, now: Duration) {
        let pause = self
            .0
            .get(&id)
            .filter(|before| before.process == *process)
            .map_or(FIRST_PAUSE, |before| (before.pause * 2).min(LONGEST_PAUSE));
        let left = NotLetGo {
            process: process.clone(),
            refused,
            pause,
            until: now + pause,
        };
        self.0.insert(id, left);
    }
}

/// When it was last said of a program that its server was left, by why.
#[derive(Debug, Default)]
struct Said(BTreeMap<(Option<PathBuf>, AdbGateTrouble), Duration>);

impl Said {
    /// What was left at the look at `now`, and whether that is to be said.
    fn left(&mut self, trouble: Trouble, port: Option<u16>, now: Duration) -> Found {
        self.0
            .retain(|_, said| now.saturating_sub(*said) < SAID_FOR);
        let about = (trouble.program.clone(), trouble.kind);
        let new = !self.0.contains_key(&about);
        if new {
            // Full of programs that unpack themselves to a new place each time: it starts anew.
            if self.0.len() >= KEPT {
                self.0.clear();
            }
            self.0.insert(about, now);
        }
        Found::Left {
            server: LeftServer { trouble, port },
            new,
        }
    }
}

/// The looks of one gate at the other ports.
#[derive(Debug)]
pub(crate) struct Elsewhere {
    range: Range,
    withstanding: Withstanding,
    said: Said,
}

impl Elsewhere {
    pub(crate) fn new(range: Range) -> Self {
        Self {
            range,
            withstanding: Withstanding::default(),
            said: Said::default(),
        }
    }

    /// Looks at every process that listens, ends the adb servers of other programs among them and hands
    /// what came of each to `found` at once. `now` is the time of the look on a clock that only goes on.
    /// It gives back the servers of the protected adb that are not the real one, of which nothing is ended.
    /// Under the mode `off` nothing is looked at.
    pub(crate) fn look(
        &mut self,
        by: &Sight<'_>,
        now: Duration,
        found: &mut dyn FnMut(Found),
    ) -> Vec<ProtectedServer> {
        let mut protected = Vec::new();
        if self.range == Range::Nowhere || (by.mode)() == Mode::Off {
            return protected;
        }
        let listening: Ports = match by.machine.listening() {
            Ok(listening) => listening,
            Err(error) => {
                let trouble = untold(AdbGateTrouble::ElsewhereUntold, None, Some(error));
                found(self.said.left(trouble, None, now));
                return protected;
            }
        };
        self.withstanding
            .0
            .retain(|id, _| listening.contains_key(id));
        let named = by.machine.named_as_adb();
        if named.is_none() {
            // An adb that cannot be opened is not told from any other such process then.
            let trouble = untold(AdbGateTrouble::ElsewhereUntold, None, None);
            found(self.said.left(trouble, None, now));
        }
        let named = named.unwrap_or_default();
        for (&id, ports) in &listening {
            let Some(&port) = ports.first() else {
                continue;
            };
            let process = match by.judge(&self.range, id, ports, named.contains(&id)) {
                Listener::NoneOfTheirs => continue,
                Listener::Protected => {
                    protected.push(ProtectedServer {
                        process_id: id,
                        port,
                    });
                    continue;
                }
                Listener::Theirs(process) => process,
                Listener::Untold(program) => {
                    // Of one that ended meanwhile there is nothing to tell.
                    if by.ports_of(id).is_some() {
                        let trouble = untold(AdbGateTrouble::ElsewhereUntold, Some(id), None);
                        let trouble = match program {
                            Some(program) => trouble.with_program(&program),
                            None => trouble,
                        };
                        found(self.said.left(trouble, Some(port), now));
                    }
                    continue;
                }
            };
            let not_let_go = |refused| {
                about(AdbGateTrouble::ElsewhereCloseRefused, id, &process)
                    .with_os_error(Some(refused))
            };
            if let Some(refused) = self.withstanding.rests(id, &process, now) {
                found(self.said.left(not_let_go(refused), Some(port), now));
                continue;
            }
            // The mode comes last: a person may switch the gate off at any moment.
            let still = || {
                by.ports_of(id).is_some_and(|ports| {
                    matches!(
                        by.judge(&self.range, id, &ports, false),
                        Listener::Theirs(again) if again == process
                    )
                }) && (by.mode)() != Mode::Off
            };
            match by.machine.end(id, &still) {
                Ok(()) => found(Found::Ended {
                    process_id: id,
                    process,
                    port,
                }),
                // It ended by itself, is something else by now, or the gate was switched off: the next
                // look tells what there is.
                Err(NotEnded::Gone | NotEnded::Changed) => {}
                Err(NotEnded::Refused(error)) => {
                    self.withstanding.note(id, &process, error, now);
                    found(self.said.left(not_let_go(error), Some(port), now));
                }
            }
        }
        protected
    }
}

#[cfg(test)]
mod tests {
    use super::starts_a_server;

    // What adb makes of its words, by command lines as adb and the programs that bring one write them. A
    // server is one that stays by `fork-server` or `nodaemon` beside `server`, whatever options stand
    // around them; a command that starts one is none itself, a command for a device is none whatever it is
    // given, and neither is anything with a word adb does not take for an option in front.
    #[test]
    fn a_server_is_told_by_the_words_adb_begins_with() {
        for line in [
            "adb -L tcp:5037 fork-server server --reply-fd 588",
            r#""C:\Program Files\emulator\adb.exe" -P 5038 nodaemon server"#,
            "adb.exe -P5038 server nodaemon",
            "adb.exe\t-a  nodaemon   server",
            r#"adb -L "tcp:localhost:5038" --one-device "a b" server fork-server"#,
        ] {
            assert!(starts_a_server(line), "{line}");
        }
        for line in [
            "",
            "adb",
            "adb track-devices",
            "adb start-server",
            "adb -P 5038 server",
            "adb nodaemon",
            "adb -L nodaemon server",
            "adb shell nodaemon server",
            "adb -s SERIAL01 shell nodaemon server",
            r#"adb shell "nodaemon server" fork-server server"#,
            "adb --made-up nodaemon server",
            "nodaemon server",
            r#""adb nodaemon server""#,
        ] {
            assert!(!starts_a_server(line), "{line}");
        }
    }
}
