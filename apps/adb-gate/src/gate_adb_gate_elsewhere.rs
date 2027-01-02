// SPDX-License-Identifier: AGPL-3.0-only

// Since 0.12.198 (contracts/runtime-config.md, "The adb gate", "Other programs' servers on other ports"):
// whose adb server on another port than adb's own is ended, whose never, and how often, on a machine of the
// test's own. No socket is opened and no process is looked at or ended; `tests/post.rs` has the gate itself
// do it to programs of the test's.

use crate::elsewhere::{Elsewhere, Found, Range, Sight};
use crate::judge::Mode;
use crate::peer::{
    Connection, Digest, Known, Machine, NamedProgram, NotEnded, Ports, RunningProcess,
};
use actingcommand_adb_gate_link::{AdbGateTrouble, ProtectedServer};
use actingcommand_host_metrics::LoopbackListener;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

const SERVER_PORT: u16 = 25037;
const HOUR: u64 = 60 * 60;
const DAY: u64 = 24 * HOUR;

/// The protected adb, and another way to its file.
const PROTECTED: &str = "C:/ours/tools/platform-tools/adb.exe";
const PROTECTED_BY_A_LINK: &str = "C:/link/adb.exe";
const OTHER: &str = "C:/emulator/adb.exe";
const ANOTHER: &str = "C:/old/adb.exe";
const SAME_BYTES_ELSEWHERE: &str = "C:/copy/adb.exe";
/// The adb of another installation of this software, and one at such a place that cannot be read.
const INSTALLED: &str = "C:/installation/tools/platform-tools/adb.exe";
const UNREADABLE: &str = "C:/closed/tools/platform-tools/adb.exe";
/// A path without a file.
const GONE: &str = "C:/gone/adb.exe";
/// Another program's adb under a name of its own.
const RENAMED: &str = "C:/emulator/bridge.exe";
const SPEAKER: &str = "C:/apps/speaker.exe";
/// The folder of [`OTHER`].
const FOLDER: &str = "C:/emulator";

/// The machine's files: a path, the file it leads to, and the byte that file's digest repeats, 0 for one
/// that cannot be read.
const FILES: [(&str, &str, u8); 10] = [
    (PROTECTED, PROTECTED, 1),
    (PROTECTED_BY_A_LINK, PROTECTED, 1),
    (OTHER, OTHER, 2),
    (ANOTHER, ANOTHER, 3),
    (SAME_BYTES_ELSEWHERE, SAME_BYTES_ELSEWHERE, 1),
    (INSTALLED, INSTALLED, 2),
    (UNREADABLE, UNREADABLE, 0),
    (RENAMED, RENAMED, 2),
    (SPEAKER, SPEAKER, 4),
    (FOLDER, FOLDER, 0),
];

/// As an adb starts its server.
const SERVES: &str = "adb -L tcp:5038 fork-server server --reply-fd 588";

/// A process of the test's machine.
#[derive(Debug, Clone, Copy)]
struct Process {
    id: u32,
    image: &'static str,
    /// Whether it can be opened.
    opens: bool,
    /// Its command line, where that can be read.
    line: Option<&'static str>,
    ports: &'static [u16],
}

/// The process `id`, a server that runs `image`.
fn server(id: u32, image: &'static str) -> Process {
    Process {
        id,
        image,
        opens: true,
        line: Some(SERVES),
        ports: &[5038],
    }
}

/// A machine of the test's own.
struct FakeMachine {
    running: Vec<Process>,
    /// What runs once a process is held to be ended, where that changed meanwhile.
    then: Option<Vec<Process>>,
    held: AtomicBool,
    /// How often it was asked who listens, and the system's number where it does not say.
    looks: AtomicUsize,
    unsaid: Option<u32>,
    /// Whether it says which processes are named as adb is.
    names: bool,
    /// What becomes of a process that is to be ended, and which were.
    ending: Result<(), NotEnded>,
    ended: Mutex<Vec<u32>>,
}

fn machine(running: &[Process]) -> FakeMachine {
    FakeMachine {
        running: running.to_vec(),
        then: None,
        held: AtomicBool::new(false),
        looks: AtomicUsize::new(0),
        unsaid: None,
        names: true,
        ending: Ok(()),
        ended: Mutex::default(),
    }
}

impl FakeMachine {
    fn runs(&self) -> &[Process] {
        match &self.then {
            Some(then) if self.held.load(Ordering::Relaxed) => then,
            _ => &self.running,
        }
    }

    fn opened(&self, id: u32) -> Option<&Process> {
        self.runs()
            .iter()
            .find(|process| process.id == id && process.opens)
    }

    fn ended(&self) -> Vec<u32> {
        self.ended.lock().expect("the ended").clone()
    }
}

impl Machine for FakeMachine {
    fn owner(&self, _connection: &Connection) -> Result<Option<u32>, u32> {
        panic!("who connects was asked for");
    }

    fn process(&self, id: u32) -> Option<RunningProcess> {
        self.opened(id).map(|process| RunningProcess {
            image: PathBuf::from(process.image),
            created_at: 500,
        })
    }

    fn listener(&self, port: u16) -> Result<LoopbackListener, u32> {
        panic!("the port {port} alone was asked for");
    }

    // What an external step lends is `gate_adb_gate.rs`'s.
    fn step_job(&self, _id: u32) -> Result<Option<u32>, u32> {
        panic!("a step's job was asked for");
    }

    fn sees_step_job(&self, _job: u32) -> Result<(), u32> {
        panic!("a step's job was looked for");
    }

    fn forwards(&self, _server_port: u16) -> Option<Vec<u8>> {
        panic!("the port forwards were asked for");
    }

    fn devices(&self, _server_port: u16) -> Option<Vec<u8>> {
        panic!("the devices were asked for");
    }

    fn listening(&self) -> Result<Ports, u32> {
        self.looks.fetch_add(1, Ordering::Relaxed);
        if let Some(error) = self.unsaid {
            return Err(error);
        }
        Ok(self
            .runs()
            .iter()
            .filter(|process| !process.ports.is_empty())
            .map(|process| (process.id, process.ports.iter().copied().collect()))
            .collect())
    }

    fn named_as_adb(&self) -> Option<BTreeSet<u32>> {
        let named = |process: &&Process| process.image.ends_with("/adb.exe");
        self.names.then(|| {
            self.runs()
                .iter()
                .filter(named)
                .map(|process| process.id)
                .collect()
        })
    }

    fn command_line(&self, id: u32) -> Option<String> {
        self.opened(id)?.line.map(str::to_owned)
    }

    fn resolved(&self, path: &Path) -> Option<PathBuf> {
        FILES
            .iter()
            .find(|(spelled, _, _)| Path::new(spelled) == path)
            .map(|(_, file, _)| PathBuf::from(file))
    }

    fn digest(&self, path: &Path) -> Option<Digest> {
        FILES
            .iter()
            .find(|(_, file, _)| Path::new(file) == path)
            .filter(|(_, _, byte)| *byte != 0)
            .map(|(_, _, byte)| Digest([*byte; 32]))
    }

    fn listed_adb(&self, root: &Path) -> Option<Digest> {
        ["C:/installation", "C:/closed"]
            .iter()
            .any(|installation| Path::new(installation) == root)
            .then_some(Digest([2; 32]))
    }

    fn end(&self, id: u32, still: &dyn Fn() -> bool) -> Result<(), NotEnded> {
        self.held.store(true, Ordering::Relaxed);
        if !still() {
            return Err(NotEnded::Changed);
        }
        self.ended.lock().expect("the ended").push(id);
        self.ending
    }
}

/// What one look at `machine` came to, `seconds` after the gate began, whose protected adb is at
/// `protected` and whose mode is the one there is at each moment.
fn look_by(
    elsewhere: &mut Elsewhere,
    machine: &FakeMachine,
    protected: &str,
    mode: &dyn Fn() -> Mode,
    seconds: u64,
) -> Vec<Found> {
    looked(elsewhere, machine, protected, mode, seconds).0
}

/// [`look_by`], and which servers of the protected adb the look told beside it.
fn looked(
    elsewhere: &mut Elsewhere,
    machine: &FakeMachine,
    protected: &str,
    mode: &dyn Fn() -> Mode,
    seconds: u64,
) -> (Vec<Found>, Vec<ProtectedServer>) {
    let protected = NamedProgram {
        path: PathBuf::from(protected),
        digest: Digest([1; 32]),
    };
    let known = Known::new(protected, Vec::new());
    let sight = Sight {
        machine,
        known: &known,
        server_port: SERVER_PORT,
        mode,
    };
    let mut found = Vec::new();
    let told = elsewhere.look(&sight, Duration::from_secs(seconds), &mut |one| {
        found.push(one)
    });
    (found, told)
}

/// The first look of the machine's gate, which enforces.
fn first_look(machine: &FakeMachine) -> Vec<Found> {
    let mut elsewhere = Elsewhere::new(Range::Machine);
    look_by(&mut elsewhere, machine, PROTECTED, &|| Mode::Enforce, 0)
}

/// What came of one process, by its id where that is known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Came {
    Ended(u32),
    /// Left for this, and whether that is to be said.
    Left(Option<u32>, AdbGateTrouble, bool),
}

fn came(found: &[Found]) -> Vec<Came> {
    found
        .iter()
        .map(|one| match one {
            Found::Ended { process_id, .. } => Came::Ended(*process_id),
            Found::Left { server, new } => {
                Came::Left(server.trouble.process_id, server.trouble.kind, *new)
            }
        })
        .collect()
}

// Another program's adb server is ended wherever it listens, under `enforce` and under `observe`, which is
// of who connects alone: started as an adb starts one or as a program does itself, of the protected one's
// bytes at another place, and on adb's own port at another address of the machine. It takes an adb that is
// not the protected one, the words of a server and a port it listens on; with one of them missing it is no
// such server and nothing is done or said: a client that listens, whatever its command is given, a command
// that starts a server, a program that is no adb, one that listens nowhere. The protected adb's own is never
// touched, by whatever way to its file and though its command line cannot be read, nor is another
// installation's, nor whoever has the real server's port.
#[test]
fn another_programs_server_on_another_port_is_ended_and_nobody_elses() {
    let by = |line: &'static str| Process {
        line: Some(line),
        ..server(7, OTHER)
    };
    let on = |ports: &'static [u16]| Process {
        ports,
        ..server(7, OTHER)
    };
    for (who, process) in [
        ("another adb's", server(7, OTHER)),
        (
            "one a program runs itself",
            by(r#""C:/emulator/adb.exe" -P 5038 nodaemon server"#),
        ),
        (
            "the protected one's bytes at another place",
            server(7, SAME_BYTES_ELSEWHERE),
        ),
        ("one on adb's own port at another address", on(&[5037])),
        ("one with a forward", on(&[5038, 27183])),
    ] {
        for mode in [Mode::Enforce, Mode::Observe] {
            let machine = machine(&[process]);
            let mut elsewhere = Elsewhere::new(Range::Machine);
            let found = look_by(&mut elsewhere, &machine, PROTECTED, &|| mode, 0);
            let ended = Found::Ended {
                process_id: 7,
                process: RunningProcess {
                    image: PathBuf::from(process.image),
                    created_at: 500,
                },
                port: process.ports[0],
            };
            assert_eq!(found, [ended], "{mode} {who}");
            assert_eq!(machine.ended(), [7_u32], "{mode} {who}");
        }
    }

    for (who, process) in [
        ("a client that listens", by("adb track-devices")),
        (
            "a client whose command is given a server's words",
            by("adb -s SERIAL01 shell nodaemon server"),
        ),
        (
            "a command that starts a server",
            by("adb -L tcp:5038 start-server"),
        ),
        ("a server that listens nowhere", on(&[])),
        ("whoever has the real server's port", on(&[SERVER_PORT])),
        (
            "whoever has the real server's port beside another",
            on(&[5038, SERVER_PORT]),
        ),
        ("the protected adb", server(7, PROTECTED)),
        (
            "the protected adb by another way to its file",
            server(7, PROTECTED_BY_A_LINK),
        ),
        (
            "the protected adb whose command line cannot be read",
            Process {
                line: None,
                ..server(7, PROTECTED)
            },
        ),
        ("another installation's", server(7, INSTALLED)),
        (
            "a program that is no adb",
            Process {
                line: Some("speaker nodaemon"),
                ..server(7, SPEAKER)
            },
        ),
        (
            "a program that is no adb and whose command line cannot be read",
            Process {
                line: None,
                ..server(7, SPEAKER)
            },
        ),
        (
            "a process that cannot be opened and is not named as adb is",
            Process {
                opens: false,
                ..server(7, SPEAKER)
            },
        ),
    ] {
        let machine = machine(&[process]);
        let found = first_look(&machine);
        assert!(found.is_empty(), "{who}: {found:?}");
        assert!(!machine.held.load(Ordering::Relaxed), "{who}");
    }
}

// What may be another program's adb server and cannot be told for sure is left and said, with as much as is
// known of it: an adb that cannot be opened, whose command line or file cannot be read, or that lies at an
// installation's place and cannot be compared; a program of another name with the words of an adb server;
// and any other adb while the protected one's file is gone. Where the system does not say who listens
// nothing is looked at and that is said; where it does not say who is named as adb is, that is said and the
// rest looked at all the same.
#[test]
fn what_cannot_be_told_for_sure_is_left_and_said() {
    let untold = AdbGateTrouble::ElsewhereUntold;
    for (who, process, protected) in [
        (
            "an adb that cannot be opened",
            Process {
                opens: false,
                ..server(7, OTHER)
            },
            PROTECTED,
        ),
        (
            "an adb whose command line cannot be read",
            Process {
                line: None,
                ..server(7, OTHER)
            },
            PROTECTED,
        ),
        ("an adb whose file is gone", server(7, GONE), PROTECTED),
        (
            "an adb at an installation's place that cannot be read",
            server(7, UNREADABLE),
            PROTECTED,
        ),
        (
            "an adb server under another name",
            server(7, RENAMED),
            PROTECTED,
        ),
        (
            "another adb while the protected one's file is gone",
            server(7, OTHER),
            GONE,
        ),
    ] {
        let machine = machine(&[process]);
        let mut elsewhere = Elsewhere::new(Range::Machine);
        let found = look_by(&mut elsewhere, &machine, protected, &|| Mode::Enforce, 0);
        assert_eq!(came(&found), [Came::Left(Some(7), untold, true)], "{who}");
        let Found::Left { server, .. } = &found[0] else {
            panic!("{found:?}");
        };
        let program = process.opens.then(|| Path::new(process.image));
        assert_eq!(server.trouble.program.as_deref(), program, "{who}");
        assert_eq!(server.port, Some(5038), "{who}");
        assert!(!machine.held.load(Ordering::Relaxed), "{who}");
    }

    let silent = FakeMachine {
        unsaid: Some(5),
        ..machine(&[server(7, OTHER)])
    };
    let found = first_look(&silent);
    assert_eq!(came(&found), [Came::Left(None, untold, true)]);
    let Found::Left { server: left, .. } = &found[0] else {
        panic!("{found:?}");
    };
    assert_eq!((left.trouble.os_error, left.port), (Some(5), None));
    assert!(silent.ended().is_empty());

    let nameless = FakeMachine {
        names: false,
        ..machine(&[server(7, OTHER)])
    };
    assert_eq!(
        came(&first_look(&nameless)),
        [Came::Left(None, untold, true), Came::Ended(7)]
    );
}

// Everything a process is ended for is looked at once more while it is held. One that ended or listens no
// more by then, that has the real server's port, whose id is another program's or that is no server is not
// ended, and neither is any once the gate was switched off; the next look tells what there is.
#[test]
fn whose_server_is_ended_is_looked_at_again_while_it_is_held() {
    let there = server(7, OTHER);
    for (who, then, mode) in [
        ("it ended", vec![], Mode::Enforce),
        (
            "it listens no more",
            vec![Process {
                ports: &[],
                ..there
            }],
            Mode::Enforce,
        ),
        (
            "it has the real server's port",
            vec![Process {
                ports: &[5038, SERVER_PORT],
                ..there
            }],
            Mode::Enforce,
        ),
        (
            "its id is another program's",
            vec![server(7, ANOTHER)],
            Mode::Enforce,
        ),
        (
            "its id is the protected adb's",
            vec![server(7, PROTECTED)],
            Mode::Enforce,
        ),
        (
            "it is no server",
            vec![Process {
                line: Some("adb track-devices"),
                ..there
            }],
            Mode::Enforce,
        ),
        ("the gate was switched off", vec![there], Mode::Off),
    ] {
        let machine = FakeMachine {
            then: Some(then),
            ..machine(&[there])
        };
        let mode = || {
            if machine.held.load(Ordering::Relaxed) {
                mode
            } else {
                Mode::Enforce
            }
        };
        let mut elsewhere = Elsewhere::new(Range::Machine);
        let found = look_by(&mut elsewhere, &machine, PROTECTED, &mode, 0);
        assert!(found.is_empty(), "{who}: {found:?}");
        assert!(machine.held.load(Ordering::Relaxed), "{who}");
        assert!(machine.ended().is_empty(), "{who}");
    }
}

// A gate that is switched off does not even look who listens, and neither does one that is not the
// machine's, which is the one on adb's own port. One that is told a folder looks at the programs below it
// alone, whatever its port.
#[test]
fn a_gate_that_is_switched_off_or_not_the_machines_looks_at_nothing() {
    let folder = || Some(PathBuf::from(FOLDER));
    assert_eq!(Range::of(5037, None), Range::Machine);
    assert_eq!(Range::of(5037, folder()), Range::Below(FOLDER.into()));
    assert_eq!(Range::of(0, folder()), Range::Below(FOLDER.into()));
    for port in [0, 5038, SERVER_PORT] {
        assert_eq!(Range::of(port, None), Range::Nowhere);
    }

    for (range, mode) in [
        (Range::Machine, Mode::Off),
        (Range::Below(FOLDER.into()), Mode::Off),
        (Range::Nowhere, Mode::Enforce),
    ] {
        let machine = machine(&[server(7, OTHER)]);
        let mut elsewhere = Elsewhere::new(range);
        let found = look_by(&mut elsewhere, &machine, PROTECTED, &|| mode, 0);
        assert!(found.is_empty(), "{found:?}");
        assert_eq!(machine.looks.load(Ordering::Relaxed), 0);
    }

    let unopened = Process {
        opens: false,
        ..server(9, OTHER)
    };
    let machine = machine(&[server(7, OTHER), server(8, ANOTHER), unopened]);
    let mut elsewhere = Elsewhere::new(Range::of(0, folder()));
    let found = look_by(&mut elsewhere, &machine, PROTECTED, &|| Mode::Enforce, 0);
    assert_eq!(came(&found), [Came::Ended(7)]);
}

// Something that starts its adb server again each time never has it up for longer than until the next look:
// every one is ended, six in a row as well as those of an hour and of a day later, each another process of
// the one program, and two of them at one look both. None is ever left, and nothing is said to be.
#[test]
fn a_server_that_comes_back_is_ended_at_every_look_that_finds_it() {
    let mut elsewhere = Elsewhere::new(Range::Machine);
    let looks = [
        0,
        5,
        10,
        15,
        20,
        25,
        HOUR,
        HOUR + 5,
        HOUR + 10,
        HOUR + 15,
        DAY,
        DAY + 5,
    ];
    for (id, seconds) in (7..).zip(looks) {
        let beside = id + 100;
        let machine = machine(&[server(id, OTHER), server(beside, OTHER)]);
        let found = look_by(
            &mut elsewhere,
            &machine,
            PROTECTED,
            &|| Mode::Enforce,
            seconds,
        );
        assert_eq!(
            came(&found),
            [Came::Ended(id), Came::Ended(beside)],
            "{seconds}"
        );
        assert_eq!(machine.ended(), [id, beside], "{seconds}");
    }
}

// One the system does not let the gate end stays, and is tried ever less often: after a minute, then after
// twice as long each time, up to an hour, which it stays at. It is left with the system's number at every
// look, tried or not, and that is said once a day. It is that process that is left alone: another one of the
// same program is tried at the first look that finds it, and ended where the system lets it go.
#[test]
fn one_that_cannot_be_ended_is_tried_ever_less_often_and_said_once_a_day() {
    const MINUTE: u64 = 60;
    let enforce = || Mode::Enforce;
    let refusing = |running: &[Process]| FakeMachine {
        ending: Err(NotEnded::Refused(5)),
        ..machine(running)
    };
    let left = |id, new| Came::Left(Some(id), AdbGateTrouble::ElsewhereCloseRefused, new);
    let mut elsewhere = Elsewhere::new(Range::Machine);
    for (seconds, tried, new) in [
        (0, true, true),
        (5, false, false),
        (MINUTE - 1, false, false),
        (MINUTE, true, false),
        (3 * MINUTE - 1, false, false),
        (3 * MINUTE, true, false),
        (7 * MINUTE, true, false),
        (15 * MINUTE, true, false),
        (31 * MINUTE, true, false),
        (62 * MINUTE, false, false),
        (63 * MINUTE, true, false),
        (63 * MINUTE + HOUR - 1, false, false),
        (63 * MINUTE + HOUR, true, false),
        (63 * MINUTE + 2 * HOUR - 1, false, false),
        (63 * MINUTE + 2 * HOUR, true, false),
        (DAY, true, true),
    ] {
        let machine = refusing(&[server(7, OTHER)]);
        let found = look_by(&mut elsewhere, &machine, PROTECTED, &enforce, seconds);
        assert_eq!(came(&found), [left(7, new)], "{seconds}");
        let Found::Left { server, .. } = &found[0] else {
            panic!("{found:?}");
        };
        assert_eq!(server.trouble.os_error, Some(5), "{seconds}");
        assert_eq!(!machine.ended().is_empty(), tried, "{seconds}");
    }

    let machine = refusing(&[server(7, OTHER), server(8, OTHER)]);
    let found = look_by(&mut elsewhere, &machine, PROTECTED, &enforce, DAY + 5);
    assert_eq!(came(&found), [left(7, false), left(8, false)]);
    assert_eq!(machine.ended(), [8_u32]);
    let machine = self::machine(&[server(7, OTHER), server(9, OTHER)]);
    let found = look_by(&mut elsewhere, &machine, PROTECTED, &enforce, DAY + 10);
    assert_eq!(came(&found), [left(7, false), Came::Ended(9)]);
}

// One that ended by itself the moment it was to be ended is none the gate could not end: nothing is said of
// it and nothing kept, and what is there at the next look, under the same id too, is ended then.
#[test]
fn one_that_is_gone_when_it_is_to_be_ended_is_nothing_to_say() {
    let mut elsewhere = Elsewhere::new(Range::Machine);
    for (seconds, ending, expected) in [
        (0, Err(NotEnded::Gone), Vec::new()),
        (5, Err(NotEnded::Gone), Vec::new()),
        (10, Ok(()), vec![Came::Ended(7)]),
    ] {
        let machine = FakeMachine {
            ending,
            ..machine(&[server(7, OTHER)])
        };
        let found = look_by(
            &mut elsewhere,
            &machine,
            PROTECTED,
            &|| Mode::Enforce,
            seconds,
        );
        assert_eq!(came(&found), expected, "{seconds}");
        assert_eq!(machine.ended(), [7_u32], "{seconds}");
    }
}

// A server of the protected adb that is not the real one, as the one from before the configured port was
// changed, is told with its process and its port by whatever way to its file, and never ended: the real
// server, whatever else it listens on, is not told, and neither is a client of that adb. Under `off` nobody
// is looked at.
#[test]
fn another_server_of_the_protected_adb_is_told_with_its_port_and_left() {
    let real = Process {
        ports: &[27183, SERVER_PORT],
        ..server(8, PROTECTED)
    };
    let client = Process {
        line: Some("adb track-devices"),
        ..server(9, PROTECTED)
    };
    let machine = machine(&[
        server(7, PROTECTED),
        real,
        client,
        server(10, PROTECTED_BY_A_LINK),
    ]);
    let mut elsewhere = Elsewhere::new(Range::Machine);
    let told = |process_id| ProtectedServer {
        process_id,
        port: 5038,
    };
    for (mode, expected) in [
        (Mode::Enforce, vec![told(7), told(10)]),
        (Mode::Off, Vec::new()),
        (Mode::Observe, vec![told(7), told(10)]),
    ] {
        let (found, protected) = looked(&mut elsewhere, &machine, PROTECTED, &|| mode, 0);
        assert!(found.is_empty(), "{mode}: {found:?}");
        assert_eq!(protected, expected, "{mode}");
        assert!(!machine.held.load(Ordering::Relaxed), "{mode}");
    }
}
