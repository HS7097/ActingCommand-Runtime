// SPDX-License-Identifier: AGPL-3.0-only

// Since 0.12.195 (contracts/runtime-config.md, "The adb gate"): the gate's judgment by itself, on a
// machine of the test's own: who counts as the protected adb and who does not, what each request of
// adb's protocol is, and what becomes of it in each mode. No socket is opened and no process is
// looked at; `tests/relay.rs` runs the gate itself.

use crate::arguments::Settings;
use crate::judge::{Gate, Judgment, Mode, Refusal};
use crate::peer::{Connection, Digest, Known, Machine, NamedProgram, RunningProcess, Untold};
use crate::record::{FirstRefusal, Times};
use actingcommand_contract::adb_request::AdbRequestClass;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

const GATE_PORT: u16 = 5037;
const SERVER_PORT: u16 = 25037;
/// When the gate took every connection here, in the clock of the processes' creation times.
const ACCEPTED_AT: u64 = 1_000;

const PROTECTED: &str = "C:/tools/adb.exe";
/// Another way to the protected adb's file.
const PROTECTED_BY_A_LINK: &str = "C:/link/adb.exe";
const SAME_BYTES_ELSEWHERE: &str = "C:/emulator/adb.exe";
const OTHER_VERSION: &str = "C:/old/adb.exe";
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
}

fn machine(owners: &[Option<u32>], processes: &[(u32, &'static str, u64)]) -> FakeMachine {
    FakeMachine {
        owners: owners.to_vec(),
        looks: AtomicUsize::new(0),
        processes: processes.to_vec(),
    }
}

/// A machine on which the one process that connects runs `image`.
fn running(image: &'static str) -> FakeMachine {
    machine(&[Some(7)], &[(7, image, 500)])
}

/// A gate on `machine` and what it said of first refusals. The digest it expects the protected adb
/// to have repeats `expected`; its clock goes on by one with every record, from 100.
fn gate_expecting(
    expected: u8,
    machine: FakeMachine,
    mode: Mode,
) -> (Gate, Arc<Mutex<Vec<FirstRefusal>>>) {
    let settings = Settings {
        port: GATE_PORT,
        server_port: SERVER_PORT,
        mode,
        known: Known {
            protected: NamedProgram {
                path: PathBuf::from(PROTECTED),
                digest: Digest([expected; 32]),
            },
            listed: vec![NamedProgram {
                path: PathBuf::from(LISTED),
                digest: Digest([3; 32]),
            }],
        },
    };
    let said = Arc::new(Mutex::new(Vec::new()));
    let clock = AtomicU64::new(100);
    let heard = Arc::clone(&said);
    let gate = Gate::new(
        settings,
        GATE_PORT,
        Box::new(machine),
        Box::new(move || clock.fetch_add(1, Ordering::Relaxed)),
        Box::new(move |refused: &FirstRefusal| {
            heard.lock().expect("what was said").push(refused.clone());
        }),
    );
    (gate, said)
}

fn gate(machine: FakeMachine, mode: Mode) -> (Gate, Arc<Mutex<Vec<FirstRefusal>>>) {
    gate_expecting(1, machine, mode)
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
// refused with the very bytes of the protected one, and so are other bytes at the protected place.
// Each is refused when it asks the server's version, an adb's first question.
#[test]
fn the_protected_adb_passes_whoever_started_it_and_who_cannot_be_told_does_not() {
    let adb = |created_at| (8, PROTECTED_BY_A_LINK, created_at);
    let starter = (7, SPEAKER, 100);
    let untold = |why| Judgment::Refused(Refusal::Untold(why));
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
    ] {
        let (gate, _) = gate(machine, Mode::Enforce);
        assert_eq!(judged(&gate, Some("host:version")).1, expected, "{who}");
    }
    let (gate, _) = gate_expecting(9, running(PROTECTED), Mode::Enforce);
    assert!(!gate.protected_adb_is_there());
    assert_eq!(
        judged(&gate, Some("host:version")).1,
        Judgment::Refused(Refusal::OtherAdb),
        "other bytes at the protected place"
    );
}

/// The requests that touch the whole server; `END` stands for every spelling of [`SERVER_ENDS`].
const WHOLE_SERVER: [&str; 18] = [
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
const REQUESTS: [(&str, AdbRequestClass); 28] = [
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

// The request behind a choice of a device is judged as the first one is, in every mode, and by the
// mode there is then. What was judged is counted by program, class, device or none, and judgment;
// the first refusal of a program is said once, however often it is refused, and nothing is said of
// what `observe` lets through. `off` counts its refusals alone.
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
        assert_eq!(said.lock().expect("what was said").len(), 1, "{mode}");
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
    assert!(said.lock().expect("what was said").is_empty());

    gate.set_mode(Mode::Enforce);
    for _ in 0..2 {
        assert_eq!(
            gate.judge(&mut caller, Some(b"host:devices")).1,
            Judgment::Refused(Refusal::NotListed)
        );
    }
    assert_eq!(*said.lock().expect("what was said"), gate.refused());
    assert_eq!(gate.refused().len(), 1);
    assert_eq!(gate.refused()[0].at_ms, 102);
}
