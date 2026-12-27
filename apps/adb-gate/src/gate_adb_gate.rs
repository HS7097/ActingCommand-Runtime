// SPDX-License-Identifier: AGPL-3.0-only

// Since 0.12.195 (contracts/runtime-config.md, "The adb gate"): the gate's judgment by itself, on a
// machine of the test's own: who counts as the protected adb and who does not, what each request of
// adb's protocol is, and what becomes of it in each mode; and whose process on adb's own port is ended.
// No socket is opened and no process is looked at; `tests/relay.rs` and `tests/post.rs` run the gate
// itself.

use crate::judge::{Gate, Judgment, Mode, Refusal};
use crate::occupant::{Cleared, clear};
use crate::peer::{
    Connection, Digest, Known, Machine, NamedProgram, NotEnded, RunningProcess, Untold, Unusable,
};
use crate::record::{KEPT, Said, Times};
use actingcommand_adb_gate_link::AdbGateTrouble;
use actingcommand_contract::adb_request::AdbRequestClass;
use actingcommand_host_metrics::LoopbackListener;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

const GATE_PORT: u16 = 5037;
const SERVER_PORT: u16 = 25037;
/// When the gate took every connection here, in the clock of the processes' creation times.
const ACCEPTED_AT: u64 = 1_000;
/// The process that listens on [`SERVER_PORT`] where a test says no other.
const SERVER: u32 = 25;

const PROTECTED: &str = "C:/tools/adb.exe";
/// Another way to the protected adb's file.
const PROTECTED_BY_A_LINK: &str = "C:/link/adb.exe";
const SAME_BYTES_ELSEWHERE: &str = "C:/emulator/adb.exe";
const OTHER_VERSION: &str = "C:/old/adb.exe";
/// A path without a file.
const GONE: &str = "C:/gone/adb.exe";
const LISTED: &str = "C:/apps/listed.exe";
const SPEAKER: &str = "C:/apps/speaker.exe";

/// The machine's files: a path, the file it leads to, and the byte that file's digest repeats.
const FILES: [(&str, &str, u8); 6] = [
    (PROTECTED, PROTECTED, 1),
    (PROTECTED_BY_A_LINK, PROTECTED, 1),
    (SAME_BYTES_ELSEWHERE, SAME_BYTES_ELSEWHERE, 1),
    (OTHER_VERSION, OTHER_VERSION, 2),
    (LISTED, LISTED, 3),
    (SPEAKER, SPEAKER, 4),
];

/// A machine of the test's own.
struct FakeMachine {
    /// Who holds the client's end of the connection, look by look; the last answer stays.
    owners: Vec<Option<u32>>,
    looks: AtomicUsize,
    /// Each running process: its id, what it runs and when it was created.
    processes: Vec<(u32, &'static str, u64)>,
    /// What the system says of who listens on the port it is asked for, the server's but where a test
    /// says otherwise.
    listener: Result<LoopbackListener, u32>,
    asked_port: u16,
    /// What becomes of a process that is to be ended, and which were.
    ending: Result<(), NotEnded>,
    ended: Mutex<Vec<(u32, u16)>>,
}

impl Machine for FakeMachine {
    fn owner(&self, connection: &Connection) -> Result<Option<u32>, u32> {
        assert_eq!(connection.gate.port(), GATE_PORT);
        let look = self.looks.fetch_add(1, Ordering::Relaxed);
        Ok(self.owners[look.min(self.owners.len() - 1)])
    }

    fn process(&self, id: u32) -> Option<RunningProcess> {
        self.processes
            .iter()
            .find(|(running, _, _)| *running == id)
            .map(|(_, image, created_at)| RunningProcess {
                image: PathBuf::from(image),
                created_at: *created_at,
            })
    }

    fn listener(&self, port: u16) -> Result<LoopbackListener, u32> {
        assert_eq!(port, self.asked_port);
        self.listener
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
            .map(|(_, _, byte)| Digest([*byte; 32]))
    }

    fn end(&self, id: u32, process: &RunningProcess, port: u16) -> Result<(), NotEnded> {
        assert_eq!(self.process(id).as_ref(), Some(process));
        self.ended.lock().expect("the ended").push((id, port));
        self.ending
    }
}

fn machine(owners: &[Option<u32>], processes: &[(u32, &'static str, u64)]) -> FakeMachine {
    FakeMachine {
        owners: owners.to_vec(),
        looks: AtomicUsize::new(0),
        processes: processes.to_vec(),
        listener: Ok(LoopbackListener::Process(SERVER)),
        asked_port: SERVER_PORT,
        ending: Ok(()),
        ended: Mutex::default(),
    }
}

/// A machine on which the one process that connects runs `image`.
fn running(image: &'static str) -> FakeMachine {
    machine(&[Some(7)], &[(7, image, 500)])
}

/// What a gate said, in order.
type Heard = Arc<Mutex<Vec<Said>>>;

fn heard(said: &Heard) -> Vec<Said> {
    said.lock().expect("what was said").clone()
}

/// The programs that pass: the protected adb at the path `protected` names, with a digest that repeats
/// the byte beside it, and the one on the list.
fn known(protected: (&str, u8)) -> Known {
    Known {
        protected: NamedProgram {
            path: PathBuf::from(protected.0),
            digest: Digest([protected.1; 32]),
        },
        listed: vec![NamedProgram {
            path: PathBuf::from(LISTED),
            digest: Digest([3; 32]),
        }],
    }
}

/// A gate on `machine` and what it said. Its protected adb is the path `protected` names with a
/// digest that repeats the byte beside it; its clock goes on by one with every record, from 100.
fn gate_expecting(
    protected: (&str, u8),
    machine: impl Machine + 'static,
    mode: Mode,
) -> (Gate, Heard) {
    let said = Arc::new(Mutex::new(Vec::new()));
    let clock = AtomicU64::new(100);
    let heard = Arc::clone(&said);
    let gate = Gate::new(
        known(protected),
        (GATE_PORT, SERVER_PORT),
        mode,
        Box::new(machine),
        Box::new(move || clock.fetch_add(1, Ordering::Relaxed)),
        Box::new(move |said: &Said| {
            heard.lock().expect("what was said").push(said.clone());
        }),
    );
    (gate, said)
}

fn gate(machine: impl Machine + 'static, mode: Mode) -> (Gate, Heard) {
    gate_expecting((PROTECTED, 1), machine, mode)
}

/// The judgment of `request` as the first one of a connection.
fn judged(gate: &Gate, request: Option<&str>) -> (AdbRequestClass, Judgment) {
    let client = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 50_000);
    gate.judge(
        &mut gate.caller(client, ACCEPTED_AT),
        request.map(str::as_bytes),
    )
}

// Who is on the other end. The protected adb passes whoever started it, here a program that would
// not pass itself: the gate asks for the file the connecting process runs, by whatever way that
// file was reached, and for nothing before it. Whoever cannot be told is refused, however much of it
// looks like the protected adb: a process that is gone, a connection nobody holds or that another
// process holds a moment later, a process younger than the connection. An adb at another place is
// refused with the very bytes of the protected one. The process that listens on the server's port is
// the adb server itself and refused, the protected adb though it runs; where nobody can say who
// listens there, who would pass is refused, while another adb is still told as that. Each is refused
// when it asks the server's version, an adb's first question.
//
// While the protected adb's file is gone or has other bytes than expected, every adb is refused for
// that, the one at the protected place too, each of the two by its own refusal and its own words,
// and none is told to use the file that does not pass.
#[test]
fn the_protected_adb_passes_whoever_started_it_and_who_cannot_be_told_does_not() {
    let adb = |created_at| (8, PROTECTED_BY_A_LINK, created_at);
    let starter = (7, SPEAKER, 100);
    let untold = |why| Judgment::Refused(Refusal::Untold(why));
    let listened = |image, listener| FakeMachine {
        listener,
        ..running(image)
    };
    for (who, machine, expected) in [
        (
            "the protected adb, started by another program",
            machine(&[Some(8)], &[starter, adb(500)]),
            Judgment::Allowed,
        ),
        (
            "a process that is gone",
            machine(&[Some(8)], &[starter]),
            untold(Untold::Unopened),
        ),
        (
            "a connection nobody holds any more",
            machine(&[None], &[starter, adb(500)]),
            untold(Untold::Ended),
        ),
        (
            "a connection another process holds a moment later",
            machine(&[Some(8), Some(7)], &[starter, adb(500)]),
            untold(Untold::Ended),
        ),
        (
            "a process younger than the connection",
            machine(&[Some(8)], &[starter, adb(ACCEPTED_AT + 1)]),
            untold(Untold::Younger),
        ),
        (
            "an adb at another place with the same bytes",
            running(SAME_BYTES_ELSEWHERE),
            Judgment::Refused(Refusal::OtherAdb),
        ),
        (
            "an adb of another version",
            running(OTHER_VERSION),
            Judgment::Refused(Refusal::OtherAdb),
        ),
        (
            "the adb server itself",
            listened(PROTECTED, Ok(LoopbackListener::Process(7))),
            Judgment::Refused(Refusal::TheServer),
        ),
        (
            "the protected adb where nobody listens on the server's port",
            listened(PROTECTED, Ok(LoopbackListener::Nobody)),
            untold(Untold::NoServer),
        ),
        (
            "the protected adb where two processes listen on the server's port",
            listened(PROTECTED, Ok(LoopbackListener::Several)),
            untold(Untold::SeveralServers),
        ),
        (
            "the protected adb where the system does not say who listens",
            listened(PROTECTED, Err(5)),
            untold(Untold::Listeners(5)),
        ),
        (
            "a program on the list where nobody listens on the server's port",
            listened(LISTED, Ok(LoopbackListener::Nobody)),
            untold(Untold::NoServer),
        ),
        (
            "an adb of another version where nobody listens on the server's port",
            listened(OTHER_VERSION, Ok(LoopbackListener::Nobody)),
            Judgment::Refused(Refusal::OtherAdb),
        ),
    ] {
        let (gate, _) = gate(machine, Mode::Enforce);
        assert_eq!(judged(&gate, Some("host:version")).1, expected, "{who}");
    }
    assert_eq!(
        gate(running(PROTECTED), Mode::Enforce).0.no_protected_adb(),
        None
    );
    for (protected, unusable, told) in [
        ((GONE, 1), Unusable::Missing, "is not there"),
        (
            (PROTECTED, 9),
            Unusable::OtherBytes,
            "is not the expected one",
        ),
    ] {
        let refusal = Refusal::NoProtectedAdb(unusable);
        for image in [PROTECTED, OTHER_VERSION] {
            let (gate, said) = gate_expecting(protected, running(image), Mode::Enforce);
            assert_eq!(gate.no_protected_adb(), Some(refusal));
            assert_eq!(
                judged(&gate, Some("host:version")).1,
                Judgment::Refused(refusal),
                "{image}"
            );
            let said = heard(&said);
            let [Said::Refused(first)] = said.as_slice() else {
                panic!("{said:?}");
            };
            assert!(first.advice.contains(told), "{}", first.advice);
            assert!(!first.advice.contains("; use "), "{}", first.advice);
        }
    }
}

/// The requests that touch the whole server; `END` stands for every spelling of [`SERVER_ENDS`].
const WHOLE_SERVER: [&str; 22] = [
    "host:kill",
    "host:killforward-all",
    "host:disconnect:",
    "host:reconnect-offline",
    "host:kill\0and more",
    "host-usb:kill",
    "host-local:killforward-all",
    "host-serial:SERIAL01:kill",
    "host-serial:127.0.0.1:16384:killforward-all",
    "host-transport-id:3:kill",
    "host:killforward:END",
    "host:forward:END;localabstract:tool",
    "host:forward:tcp:1717;END",
    "host:forward:norebind:END;tcp:1",
    "host-serial:SERIAL01:killforward:END",
    "host-serial:127.0.0.1:16384:forward:END;tcp:1",
    "reverse:forward:localabstract:tool;END",
    "reverse:killforward:END",
    // What adb cannot part into a device and a request.
    "host-serial:SERIAL01",
    "host-serial:a;b:",
    "host-serial:[fe80::1]5555:version",
    "host-transport-id:3;4:version",
];

/// Names a device may be asked for by, as adb parts them from the request behind them: with what
/// parts a port forward's ends, with colons, with brackets, with the words of a request in them, with
/// a kind of name or a protocol before them, and none at all.
const ODD_NAMES: [&str; 16] = [
    "a;b",
    ";",
    "a;b:5555",
    "a b;",
    "\u{e9};\u{4e00}",
    "kill;",
    "forward",
    "[fe80::1]:5555",
    "[fe80::1;x]",
    "[a:forward:;]:5555",
    "usb:1-4;2",
    "usb:forward",
    "tcp:a;b:5555",
    "tcp:[a:forward:;]",
    "vsock:3;4:5555",
    "",
];

/// The server's own port and the gate's, which leads to it, as adb would read them, and what may be
/// them.
const SERVER_ENDS: [&str; 9] = [
    "tcp:25037",
    "tcp:5037",
    "tcp:05037",
    "tcp:localhost:25037",
    "tcp:127.0.0.1:5037",
    "tcp:localhost:5037x",
    "tcp:0x13ad",
    "tcp:",
    "TCP:25037",
];

/// Every other request and what it is.
const REQUESTS: [(&str, AdbRequestClass); 32] = [
    ("host:version", AdbRequestClass::Server),
    ("host:host-features", AdbRequestClass::Server),
    ("host:mdns:services", AdbRequestClass::Server),
    ("host:devices", AdbRequestClass::Devices),
    ("host:track-devices-l", AdbRequestClass::Devices),
    ("host:list-forward", AdbRequestClass::Devices),
    (
        "host-serial:127.0.0.1:16384:get-state",
        AdbRequestClass::Devices,
    ),
    (
        "host-serial:SERIAL01:wait-for-any-device",
        AdbRequestClass::Devices,
    ),
    ("host:transport:127.0.0.1:16384", AdbRequestClass::Choice),
    ("host:transport-any", AdbRequestClass::Choice),
    ("host:tport:serial:SERIAL01", AdbRequestClass::Choice),
    ("host:connect:127.0.0.1:16384", AdbRequestClass::Connection),
    (
        "host:disconnect:127.0.0.1:16384",
        AdbRequestClass::Connection,
    ),
    (
        "host-serial:SERIAL01:reconnect",
        AdbRequestClass::Connection,
    ),
    (
        "host:forward:tcp:1717;localabstract:tool",
        AdbRequestClass::Forward,
    ),
    (
        "host-serial:127.0.0.1:16384:forward:norebind:tcp:0;tcp:8000",
        AdbRequestClass::Forward,
    ),
    ("host:killforward:tcp:1717", AdbRequestClass::Forward),
    ("host-serial:a;b:get-state", AdbRequestClass::Devices),
    (
        "host-serial:a;b:5555:forward:tcp:1717;localabstract:tool",
        AdbRequestClass::Forward,
    ),
    (
        "host-serial:SERIAL01:forward:tcp:1717;localabstract:kill",
        AdbRequestClass::Forward,
    ),
    ("host-transport-id:3:features", AdbRequestClass::Server),
    ("host:emulator:5555", AdbRequestClass::EmulatorReport),
    ("host:made-up", AdbRequestClass::Unrecognised),
    ("shell,v2,raw:reboot", AdbRequestClass::DeviceService),
    ("exec:screencap -p", AdbRequestClass::DeviceService),
    ("sync:", AdbRequestClass::DeviceService),
    ("tcp:5037", AdbRequestClass::DeviceService),
    ("reverse:killforward-all", AdbRequestClass::DeviceService),
    (
        "reverse:forward:localabstract:tool;tcp:27183",
        AdbRequestClass::DeviceService,
    ),
    ("root:", AdbRequestClass::DeviceMode),
    ("tcpip:5555", AdbRequestClass::DeviceMode),
    ("reboot:", AdbRequestClass::DeviceMode),
];

// What each request is, and what becomes of it by who asks and in which mode. Whatever touches the
// whole server is refused to everyone in every mode, however it is spelled, the protected adb's own
// request too, and so is what is no request. Every other request passes for the protected adb and
// for a program on the list, a device's services and its restarts included, and is refused to
// another adb and to a program on no list under `enforce` alone: `observe` lets it through and
// counts it as one that would be refused, `off` lets it through.
#[test]
fn each_request_is_judged_by_what_it_is_and_who_asks_in_every_mode() {
    let whole_server = WHOLE_SERVER
        .iter()
        .flat_map(|request| SERVER_ENDS.map(|end| request.replace("END", end)))
        .collect::<Vec<_>>();
    for mode in [Mode::Enforce, Mode::Observe, Mode::Off] {
        for (image, refusal) in [
            (PROTECTED, None),
            (LISTED, None),
            (OTHER_VERSION, Some(Refusal::OtherAdb)),
            (SPEAKER, Some(Refusal::NotListed)),
        ] {
            let (gate, _) = gate(running(image), mode);
            for request in &whole_server {
                assert_eq!(
                    judged(&gate, Some(request)),
                    (
                        AdbRequestClass::WholeServer,
                        Judgment::Refused(Refusal::WholeServer)
                    ),
                    "{mode} {image} {request:?}"
                );
            }
            assert_eq!(
                judged(&gate, None).1,
                Judgment::Refused(Refusal::NoRequest),
                "{mode} {image}"
            );
            let expected = match (refusal, mode) {
                (None, _) | (_, Mode::Off) => Judgment::Allowed,
                (Some(refusal), Mode::Enforce) => Judgment::Refused(refusal),
                (Some(refusal), Mode::Observe) => Judgment::WouldRefuse(refusal),
            };
            for (request, class) in REQUESTS {
                assert_eq!(
                    judged(&gate, Some(request)),
                    (class, expected),
                    "{mode} {image} {request}"
                );
            }
        }
    }
}

// No name of a device hides what touches the whole server: behind each of the odd ones every such
// request is refused to the protected adb itself, in every mode.
#[test]
fn no_name_of_a_device_hides_a_request_to_the_whole_server() {
    for mode in [Mode::Enforce, Mode::Observe, Mode::Off] {
        let (gate, _) = gate(running(PROTECTED), mode);
        for name in ODD_NAMES {
            for asked in WHOLE_SERVER
                .iter()
                .filter_map(|request| request.strip_prefix("host:"))
            {
                for end in SERVER_ENDS {
                    let request = format!("host-serial:{name}:{}", asked.replace("END", end));
                    assert_eq!(
                        judged(&gate, Some(&request)),
                        (
                            AdbRequestClass::WholeServer,
                            Judgment::Refused(Refusal::WholeServer)
                        ),
                        "{mode} {request:?}"
                    );
                }
            }
        }
    }
}

// Whose process on adb's own port is ended: another adb's that listens there, whatever its version or
// its bytes, and nobody else's. The protected adb itself, a program that is no adb, and everything
// nobody can tell for sure (no process or more than one, one that is gone or cannot be opened, whose
// file is not there, or while the protected adb's own file is gone) is left and said. An adb that is
// another process by the time it is held, or that the system does not let the gate end, is said too.
#[test]
fn nothing_but_another_adbs_server_is_ended_on_adbs_own_port() {
    let on_the_port = |image| FakeMachine {
        listener: Ok(LoopbackListener::Process(7)),
        asked_port: GATE_PORT,
        ..running(image)
    };
    let told = |listener| FakeMachine {
        listener,
        ..on_the_port(OTHER_VERSION)
    };
    let refusing = |ending| FakeMachine {
        ending: Err(ending),
        ..on_the_port(OTHER_VERSION)
    };
    let nobody = FakeMachine {
        processes: Vec::new(),
        ..on_the_port(OTHER_VERSION)
    };
    let there = (PROTECTED, 1);
    let left = |kind, id, error| Some((kind, id, error));
    for (who, machine, protected, ended, expected) in [
        ("another adb", on_the_port(OTHER_VERSION), there, true, None),
        (
            "another adb of the same bytes",
            on_the_port(SAME_BYTES_ELSEWHERE),
            there,
            true,
            None,
        ),
        (
            "another adb the system does not end",
            refusing(NotEnded::Refused(5)),
            there,
            true,
            left(AdbGateTrouble::PortCloseRefused, Some(7), Some(5)),
        ),
        (
            "another adb that is another process by then",
            refusing(NotEnded::Changed),
            there,
            true,
            left(AdbGateTrouble::PortUntold, Some(7), None),
        ),
        (
            "the protected adb by another way to its file",
            on_the_port(PROTECTED_BY_A_LINK),
            there,
            false,
            left(AdbGateTrouble::PortProtectedAdb, Some(7), None),
        ),
        (
            "a program that is no adb",
            on_the_port(SPEAKER),
            there,
            false,
            left(AdbGateTrouble::PortOtherProgram, Some(7), None),
        ),
        (
            "an adb whose file is gone",
            on_the_port(GONE),
            there,
            false,
            left(AdbGateTrouble::PortUntold, Some(7), None),
        ),
        (
            "another adb while the protected one's file is gone",
            on_the_port(OTHER_VERSION),
            (GONE, 1),
            false,
            left(AdbGateTrouble::PortUntold, Some(7), None),
        ),
        (
            "a process that cannot be opened",
            nobody,
            there,
            false,
            left(AdbGateTrouble::PortUntold, Some(7), None),
        ),
        (
            "two processes",
            told(Ok(LoopbackListener::Several)),
            there,
            false,
            left(AdbGateTrouble::PortUntold, None, None),
        ),
        (
            "a table the system does not give",
            told(Err(5)),
            there,
            false,
            left(AdbGateTrouble::PortUntold, None, Some(5)),
        ),
    ] {
        let cleared = clear(&machine, &known(protected), GATE_PORT);
        let was_to_end = machine.ended.lock().expect("the ended").clone();
        assert_eq!(
            was_to_end,
            if ended {
                vec![(7, GATE_PORT)]
            } else {
                Vec::new()
            },
            "{who}"
        );
        match (cleared, expected) {
            (Cleared::Ended(7, _), None) => {}
            (Cleared::Left(trouble), Some(expected)) => assert_eq!(
                (trouble.kind, trouble.process_id, trouble.os_error),
                expected,
                "{who}"
            ),
            (cleared, expected) => panic!("{who}: {cleared:?}, not {expected:?}"),
        }
    }
    let free = told(Ok(LoopbackListener::Nobody));
    assert_eq!(clear(&free, &known(there), GATE_PORT), Cleared::Free);
}

// Who is on the other end is told when the gate takes the connection, not when its first request is
// judged: a client that was there then and is gone by the time its request is judged is still known,
// and one that was gone already is not.
#[test]
fn who_connects_is_told_when_the_connection_is_taken() {
    let client = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 50_000);
    let there_for_two_looks = machine(&[Some(7), Some(7), None], &[(7, PROTECTED, 500)]);
    let (gate, _) = gate(there_for_two_looks, Mode::Enforce);
    let mut there = gate.caller(client, ACCEPTED_AT);
    let mut gone = gate.caller(client, ACCEPTED_AT);
    assert_eq!(
        gate.judge(&mut gone, Some(b"host:emulator:5555")).1,
        Judgment::Refused(Refusal::Untold(Untold::Ended))
    );
    assert_eq!(
        gate.judge(&mut there, Some(b"host:emulator:5555")).1,
        Judgment::Allowed
    );
}

/// A machine on which every connection is another program's: an adb that unpacked itself to a place
/// of its own, by the client's port.
struct Crowd;

impl Machine for Crowd {
    fn owner(&self, connection: &Connection) -> Result<Option<u32>, u32> {
        Ok(Some(u32::from(connection.client.port())))
    }

    fn process(&self, id: u32) -> Option<RunningProcess> {
        Some(RunningProcess {
            image: PathBuf::from(format!("C:/unpacked/{id}/adb.exe")),
            created_at: 500,
        })
    }

    fn listener(&self, _port: u16) -> Result<LoopbackListener, u32> {
        Ok(LoopbackListener::Process(0))
    }

    fn resolved(&self, path: &Path) -> Option<PathBuf> {
        Some(path.to_owned())
    }

    fn digest(&self, path: &Path) -> Option<Digest> {
        Some(Digest(
            [if path == Path::new(PROTECTED) { 1 } else { 2 }; 32],
        ))
    }

    fn end(&self, _id: u32, _process: &RunningProcess, _port: u16) -> Result<(), NotEnded> {
        panic!("a process was ended");
    }
}

// The tables do not grow with the programs for ever. Up to their bound every program has a row and
// its first refusal is said. What is new from there on is refused all the same and counted together
// in one row, and that a table is full is said once; a program that has its row is counted in it
// still.
#[test]
fn past_the_bound_what_is_new_is_counted_in_one_row_and_that_is_said_once() {
    let (gate, said) = gate(Crowd, Mode::Enforce);
    let ask = |port| {
        let client = SocketAddrV4::new(Ipv4Addr::LOCALHOST, port);
        let judgment = gate
            .judge(&mut gate.caller(client, ACCEPTED_AT), Some(b"host:version"))
            .1;
        assert_eq!(judgment, Judgment::Refused(Refusal::OtherAdb), "{port}");
    };
    let bound = u16::try_from(KEPT).expect("a bound the ports reach");
    for port in 1..=bound {
        ask(port);
    }
    assert_eq!(gate.rows().len(), KEPT);
    assert_eq!(gate.rest(), None);
    let of_each = heard(&said);
    assert_eq!(of_each.len(), KEPT);
    assert!(of_each.iter().all(|said| matches!(said, Said::Refused(_))));

    for port in bound + 1..=bound + 3 {
        ask(port);
    }
    ask(1);
    assert_eq!(gate.rows().len(), KEPT);
    assert_eq!(gate.refused().len(), KEPT);
    let first_past = 100 + u64::from(bound);
    assert_eq!(
        gate.rest(),
        Some(Times {
            count: 3,
            first_ms: first_past,
            last_ms: first_past + 2,
        })
    );
    let counts = gate
        .rows()
        .iter()
        .map(|(_, times)| times.count)
        .sum::<u64>();
    assert_eq!(counts, u64::from(bound) + 1);
    assert_eq!(
        heard(&said).split_off(KEPT),
        [Said::RefusalsFull, Said::RowsFull]
    );
}

// The request behind a choice of a device is judged as the first one is, in every mode, and by the
// mode there is then. What was judged is counted by program, class, device or none, and judgment;
// the first refusal of a program for a reason is said once, however often it is refused for it, and
// nothing is said of what `observe` lets through: a program refused for one reason while the gate
// observed is said again when it is refused for another once it enforces. `off` counts its refusals
// alone.
#[test]
fn a_request_behind_a_choice_of_a_device_is_judged_too_and_what_was_judged_is_counted() {
    let client = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 50_000);
    for mode in [Mode::Enforce, Mode::Observe, Mode::Off] {
        let (gate, said) = gate(running(PROTECTED), mode);
        let mut caller = gate.caller(client, ACCEPTED_AT);
        let (class, judgment) = gate.judge(&mut caller, Some(b"host:transport-any"));
        assert_eq!(
            (class, judgment),
            (AdbRequestClass::Choice, Judgment::Allowed),
            "{mode}"
        );
        caller.chose();
        for request in [&b"host:kill"[..], b"host:killforward-all", b"host:kill"] {
            assert_eq!(
                gate.judge(&mut caller, Some(request)).1,
                Judgment::Refused(Refusal::WholeServer),
                "{mode}"
            );
        }
        assert_eq!(
            gate.judge(&mut caller, Some(b"shell:id")).1,
            Judgment::Allowed,
            "{mode}"
        );
        assert_eq!(heard(&said).len(), 1, "{mode}");
        let refused = gate.refused();
        assert_eq!(refused.len(), 1, "{mode}");
        assert_eq!(refused[0].class, AdbRequestClass::WholeServer, "{mode}");
        assert_eq!(refused[0].program.path, Some(PathBuf::from(PROTECTED)));
        let rows = gate.rows();
        assert_eq!(rows.len(), if mode == Mode::Off { 1 } else { 3 }, "{mode}");
        assert!(rows.iter().all(|(judged, _)| judged.for_a_device), "{mode}");
    }

    let (gate, said) = gate(running(SPEAKER), Mode::Observe);
    let mut caller = gate.caller(client, ACCEPTED_AT);
    for _ in 0..2 {
        assert_eq!(
            gate.judge(&mut caller, Some(b"host:version")).1,
            Judgment::WouldRefuse(Refusal::NotListed)
        );
    }
    let rows = gate.rows();
    assert_eq!(rows.len(), 1);
    let (judged, times) = &rows[0];
    assert_eq!(judged.program.digest, Some(Digest([4; 32])));
    assert!(!judged.for_a_device);
    assert_eq!(
        *times,
        Times {
            count: 2,
            first_ms: 100,
            last_ms: 101,
        }
    );
    assert!(heard(&said).is_empty());

    // The clock goes on with every record.
    let said_at = |said: &Heard| {
        heard(said)
            .iter()
            .map(|said| match said {
                Said::Refused(first) => (first.refusal, first.at_ms),
                full => panic!("{full:?}"),
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        gate.judge(&mut caller, Some(b"host:kill")).1,
        Judgment::Refused(Refusal::WholeServer)
    );
    assert_eq!(said_at(&said), [(Refusal::WholeServer, 102)]);
    gate.set_mode(Mode::Enforce);
    for _ in 0..2 {
        assert_eq!(
            gate.judge(&mut caller, Some(b"host:devices")).1,
            Judgment::Refused(Refusal::NotListed)
        );
        assert_eq!(
            gate.judge(&mut caller, Some(b"host:kill")).1,
            Judgment::Refused(Refusal::WholeServer)
        );
    }
    assert_eq!(
        said_at(&said),
        [(Refusal::WholeServer, 102), (Refusal::NotListed, 103)]
    );
    assert_eq!(gate.refused().len(), 2);
}
