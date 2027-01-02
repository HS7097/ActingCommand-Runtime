// SPDX-License-Identifier: AGPL-3.0-only

// Since 0.12.195 (contracts/runtime-config.md, "The adb gate"): the gate's judgment by itself, on a
// machine of the test's own: who counts as the protected adb and who does not, what each request of
// adb's protocol is, and what becomes of it in each mode; what waits until it is recorded, and what is
// counted instead; whose process on adb's own port is ended, and how often; and what the program of an
// external step may ask.
// No socket is opened and no process is looked at; `tests/relay.rs` and `tests/post.rs` run the gate
// itself.

use crate::judge::{Caller, Gate, Judgment, Mode, Refusal};
use crate::loans::Narrowed;
use crate::occupant::{Cleared, Closes, clear};
use crate::peer::{
    Connection, Digest, Known, Machine, NamedProgram, NotEnded, Ports, RunningProcess, Untold,
    Unusable,
};
use crate::record::{KEPT, Said, Times};
use actingcommand_adb_gate_link::{
    AdbGateRefusal, AdbGateTrouble, AllowedProgram, Answer, AskedDevice, ClosedProgram,
    ClosedServer, DeviceOwnership, Loan, News, Refused, Rules,
};
use actingcommand_contract::adb_lent::STEP_JOBS;
use actingcommand_contract::adb_request::AdbRequestClass;
use actingcommand_contract::external_adb::AdbRefusal;
use actingcommand_host_metrics::LoopbackListener;
use std::collections::BTreeSet;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const GATE_PORT: u16 = 5037;
const SERVER_PORT: u16 = 25037;
/// When the gate took every connection here, in the clock of the processes' creation times.
const ACCEPTED_AT: u64 = 1_000;
/// The process that listens on [`SERVER_PORT`] where a test says no other.
const SERVER: u32 = 25;

/// The protected adb, at its place in the gate's own installation.
const PROTECTED: &str = "C:/ours/tools/platform-tools/adb.exe";
/// Another way to the protected adb's file.
const PROTECTED_BY_A_LINK: &str = "C:/link/adb.exe";
const SAME_BYTES_ELSEWHERE: &str = "C:/emulator/adb.exe";
const RENAMED_COPY: &str = "C:/apps/copy.exe";
const OTHER_VERSION: &str = "C:/old/adb.exe";
const ANOTHER_VERSION: &str = "C:/older/adb.exe";
/// The adb of another installation of this software, of another version and of the protected one's.
const INSTALLED: &str = "C:/installation/tools/platform-tools/adb.exe";
const INSTALLED_SAME_BYTES: &str = "C:/twin/tools/platform-tools/adb.exe";
/// An adb elsewhere in that other installation, with the bytes of the one it lists.
const BESIDE_INSTALLED: &str = "C:/installation/runner/adb.exe";
/// Adbs below the gate's own installation: a program's, and one laid out as an installation's.
const BELOW_OURS: &str = "C:/ours/runner/adb.exe";
const LAID_OUT_BELOW_OURS: &str = "C:/ours/kept/tools/platform-tools/adb.exe";
/// Adbs at an installation's place: with other bytes than are listed there, without a list that can be
/// read, and one that cannot be read itself.
const NOT_AS_LISTED: &str = "C:/changed/tools/platform-tools/adb.exe";
const WITHOUT_A_LIST: &str = "C:/unlisted/tools/platform-tools/adb.exe";
const UNREADABLE: &str = "C:/closed/tools/platform-tools/adb.exe";
/// A path without a file.
const GONE: &str = "C:/gone/adb.exe";
const LISTED: &str = "C:/apps/listed.exe";
const SPEAKER: &str = "C:/apps/speaker.exe";

/// The machine's files: a path, the file it leads to, and the byte that file's digest repeats, 0 for a
/// file that cannot be read.
const FILES: [(&str, &str, u8); 16] = [
    (PROTECTED, PROTECTED, 1),
    (PROTECTED_BY_A_LINK, PROTECTED, 1),
    (SAME_BYTES_ELSEWHERE, SAME_BYTES_ELSEWHERE, 1),
    (RENAMED_COPY, RENAMED_COPY, 1),
    (OTHER_VERSION, OTHER_VERSION, 2),
    (ANOTHER_VERSION, ANOTHER_VERSION, 5),
    (INSTALLED, INSTALLED, 2),
    (INSTALLED_SAME_BYTES, INSTALLED_SAME_BYTES, 1),
    (BESIDE_INSTALLED, BESIDE_INSTALLED, 2),
    (BELOW_OURS, BELOW_OURS, 2),
    (LAID_OUT_BELOW_OURS, LAID_OUT_BELOW_OURS, 2),
    (NOT_AS_LISTED, NOT_AS_LISTED, 2),
    (WITHOUT_A_LIST, WITHOUT_A_LIST, 2),
    (UNREADABLE, UNREADABLE, 0),
    (LISTED, LISTED, 3),
    (SPEAKER, SPEAKER, 4),
];

/// The installations whose lists can be read, and the byte the digest they list for their adb repeats.
const INSTALLATIONS: [(&str, u8); 6] = [
    ("C:/ours", 1),
    ("C:/ours/kept", 2),
    ("C:/installation", 2),
    ("C:/twin", 1),
    ("C:/changed", 5),
    ("C:/closed", 2),
];

/// What the system says of who listens on a port.
type Listens = Result<LoopbackListener, u32>;

/// Which external step's job the system says the process that connects is in, as it is when it is asked.
type InAJob = Arc<Mutex<Result<Option<u32>, u32>>>;

/// A machine of the test's own.
struct FakeMachine {
    /// Who holds the client's end of the connection, look by look; the last answer stays.
    owners: Vec<Option<u32>>,
    looks: AtomicUsize,
    /// Each running process: its id, what it runs and when it was created.
    processes: Vec<(u32, &'static str, u64)>,
    /// Who listens on the server's port, and on adb's own, which the judgments never ask for.
    listener: Listens,
    on_adbs_own: Option<Listens>,
    /// Who listens on adb's own port and on the server's once a process is held to be ended, where that
    /// changed meanwhile.
    then: Option<(Listens, Listens)>,
    held: AtomicBool,
    /// What becomes of a process that is ended, and which were.
    ending: Result<(), NotEnded>,
    ended: Mutex<Vec<u32>>,
    step_job: InAJob,
    /// adb's list of port forwards; none where it does not come.
    forwards: Option<&'static str>,
    /// Its list of devices, likewise.
    devices: Option<&'static str>,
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

    fn listener(&self, port: u16) -> Listens {
        let then = self.then.filter(|_| self.held.load(Ordering::Relaxed));
        match port {
            GATE_PORT => then
                .map(|(own, _)| own)
                .or(self.on_adbs_own)
                .expect("adb's own port is not asked for"),
            SERVER_PORT => then.map_or(self.listener, |(_, server)| server),
            other => panic!("the port {other} was asked for"),
        }
    }

    fn step_job(&self, _id: u32) -> Result<Option<u32>, u32> {
        *self.step_job.lock().expect("the job")
    }

    fn sees_step_job(&self, job: u32) -> Result<(), u32> {
        if job == UNSEEN { Err(5) } else { Ok(()) }
    }

    fn forwards(&self, server_port: u16) -> Option<Vec<u8>> {
        assert_eq!(server_port, SERVER_PORT);
        self.forwards.map(|list| list.as_bytes().to_vec())
    }

    fn devices(&self, server_port: u16) -> Option<Vec<u8>> {
        assert_eq!(server_port, SERVER_PORT);
        self.devices.map(|list| list.as_bytes().to_vec())
    }

    // The other ports are `gate_adb_gate_elsewhere.rs`'s.
    fn listening(&self) -> Result<Ports, u32> {
        panic!("every process that listens was asked for");
    }

    fn named_as_adb(&self) -> Option<BTreeSet<u32>> {
        panic!("the processes named as adb were asked for");
    }

    fn command_line(&self, _id: u32) -> Option<String> {
        panic!("a command line was asked for");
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
        INSTALLATIONS
            .iter()
            .find(|(installation, _)| Path::new(installation) == root)
            .map(|(_, byte)| Digest([*byte; 32]))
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

fn machine(owners: &[Option<u32>], processes: &[(u32, &'static str, u64)]) -> FakeMachine {
    FakeMachine {
        owners: owners.to_vec(),
        looks: AtomicUsize::new(0),
        processes: processes.to_vec(),
        listener: Ok(LoopbackListener::Process(SERVER)),
        on_adbs_own: None,
        then: None,
        held: AtomicBool::new(false),
        ending: Ok(()),
        ended: Mutex::default(),
        step_job: Arc::new(Mutex::new(Ok(None))),
        forwards: None,
        devices: None,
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
    Known::new(
        NamedProgram {
            path: PathBuf::from(protected.0),
            digest: Digest([protected.1; 32]),
        },
        vec![NamedProgram {
            path: PathBuf::from(LISTED),
            digest: Digest([3; 32]),
        }],
    )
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
    let client = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 50_000);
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
            "a direct client whose server cannot be identified",
            listened(SPEAKER, Err(5)),
            untold(Untold::Listeners(5)),
        ),
        (
            "a direct client whose job cannot be identified",
            FakeMachine {
                step_job: Arc::new(Mutex::new(Err(5))),
                ..running(SPEAKER)
            },
            untold(Untold::StepJobs(5)),
        ),
        (
            "an adb of another version where nobody listens on the server's port",
            listened(OTHER_VERSION, Ok(LoopbackListener::Nobody)),
            Judgment::Refused(Refusal::OtherAdb),
        ),
    ] {
        let (gate, _) = gate(machine, Mode::Off);
        let mut caller = gate.caller(client, ACCEPTED_AT);
        for mode in [Mode::Off, Mode::Observe, Mode::Enforce] {
            gate.set_mode(mode);
            gate.set_check_device_registration(mode == Mode::Enforce);
            assert_eq!(
                gate.judge(&mut caller, Some(b"host:version")).1,
                expected,
                "{who} {mode}"
            );
        }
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

/// The first requests a direct client may make without naming a device.
const QUERIES: &[(&str, AdbRequestClass)] = &[
    ("host:version", AdbRequestClass::Server),
    ("host:host-features", AdbRequestClass::Server),
    ("host:mdns:services", AdbRequestClass::Server),
    ("host:devices", AdbRequestClass::Devices),
    ("host:track-devices-l", AdbRequestClass::Devices),
    ("host:list-forward", AdbRequestClass::Devices),
];

/// Those with an explicit target.
const TARGETED: &[(&str, AdbRequestClass)] = &[
    (
        "host-serial:127.0.0.1:16384:get-state",
        AdbRequestClass::Devices,
    ),
    (
        "host-serial:SERIAL01:wait-for-any-device",
        AdbRequestClass::Devices,
    ),
    ("host:transport:127.0.0.1:16384", AdbRequestClass::Choice),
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
        "host-serial:127.0.0.1:16384:forward:norebind:tcp:0;tcp:8000",
        AdbRequestClass::Forward,
    ),
    (
        "host-serial:SERIAL01:forward:tcp:1717;localabstract:kill",
        AdbRequestClass::Forward,
    ),
];

/// Those without a definite target as the first request on a connection.
const AMBIGUOUS: &[(&str, AdbRequestClass)] = &[
    ("host:transport-any", AdbRequestClass::Choice),
    (
        "host:forward:tcp:1717;localabstract:tool",
        AdbRequestClass::Forward,
    ),
    ("host:killforward:tcp:1717", AdbRequestClass::Forward),
    ("host-serial:a;b:get-state", AdbRequestClass::Devices),
    (
        "host-serial:a;b:5555:forward:tcp:1717;localabstract:tool",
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
// request too, and so is what is no request. Other adbs never pass. Ordinary direct clients need
// no registration for a general query, but must identify the target of a device request. Only a
// known managed target of an unlisted client makes the mode matter.
#[test]
fn each_request_is_judged_by_what_it_is_and_who_asks_in_every_mode() {
    let whole_server = WHOLE_SERVER
        .iter()
        .flat_map(|request| SERVER_ENDS.map(|end| request.replace("END", end)))
        .collect::<Vec<_>>();
    for mode in [Mode::Enforce, Mode::Observe, Mode::Off] {
        for image in [
            PROTECTED,
            LISTED,
            OTHER_VERSION,
            SAME_BYTES_ELSEWHERE,
            SPEAKER,
        ] {
            let (gate, _) = gate(
                FakeMachine {
                    forwards: Some(""),
                    ..running(image)
                },
                mode,
            );
            gate.register_devices(move |_| {
                assert_eq!(image, SPEAKER);
                assert_ne!(mode, Mode::Off);
                DeviceOwnership::Managed
            });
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
            let managed = match (image, mode) {
                (LISTED, _) | (_, Mode::Off) => Judgment::Allowed,
                (_, Mode::Observe) => Judgment::WouldRefuse(Refusal::NotListed),
                (_, Mode::Enforce) => Judgment::Refused(Refusal::NotListed),
            };
            for (requests, direct) in [
                (QUERIES, Judgment::Allowed),
                (TARGETED, managed),
                (AMBIGUOUS, Judgment::Refused(Refusal::TargetUnknown)),
            ] {
                let expected = match image {
                    OTHER_VERSION | SAME_BYTES_ELSEWHERE => Judgment::Refused(Refusal::OtherAdb),
                    PROTECTED => Judgment::Allowed,
                    _ => direct,
                };
                for &(request, class) in requests {
                    assert_eq!(
                        judged(&gate, Some(request)),
                        (class, expected),
                        "{mode} {image} {request}"
                    );
                }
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

/// The process on adb's own port in the tests of whose is ended.
const THERE: u32 = 7;

/// A machine on which the process [`THERE`] runs `image` and listens on adb's own port, and the real
/// server on its own.
fn on_adbs_own_port(image: &'static str) -> FakeMachine {
    FakeMachine {
        on_adbs_own: Some(Ok(LoopbackListener::Process(THERE))),
        ..machine(&[None], &[(THERE, image, 500), (SERVER, PROTECTED, 400)])
    }
}

/// What becomes of who is on adb's own port of `machine` at the time `now` of `closes`, by a gate that
/// enforces.
fn cleared(
    machine: &FakeMachine,
    protected: (&str, u8),
    closes: &mut Closes,
    now: Duration,
) -> Cleared {
    clear(
        machine,
        &known(protected),
        (GATE_PORT, SERVER_PORT),
        &|| Mode::Enforce,
        closes,
        now,
    )
}

/// What becomes of who is on adb's own port of `machine` by the `mode` there is at each look.
fn cleared_under(machine: &FakeMachine, mode: &dyn Fn() -> Mode) -> Cleared {
    clear(
        machine,
        &known((PROTECTED, 1)),
        (GATE_PORT, SERVER_PORT),
        mode,
        &mut Closes::default(),
        Duration::ZERO,
    )
}

// An adb server on adb's own port that is not the real one is ended by a gate that enforces and by one
// that only observes, which is of who connects alone; one that is switched off ends none, another adb's
// or the protected one's, and says that it is left for that. A gate that is switched off while it holds
// the process does not end it either. What is ended under no mode is said under `off` as under the others.
#[test]
fn an_adb_server_is_ended_under_enforce_and_observe_and_left_under_off() {
    for image in [OTHER_VERSION, PROTECTED] {
        for mode in [Mode::Enforce, Mode::Observe] {
            let machine = on_adbs_own_port(image);
            let ended = cleared_under(&machine, &|| mode);
            assert!(
                matches!(ended, Cleared::Ended(THERE, _)),
                "{mode} {image}: {ended:?}"
            );
            assert_eq!(*machine.ended.lock().expect("the ended"), [THERE]);
        }

        let machine = on_adbs_own_port(image);
        let left = cleared_under(&machine, &|| Mode::Off);
        let Cleared::Left(trouble) = &left else {
            panic!("{image}: {left:?}");
        };
        assert_eq!(
            (trouble.kind, trouble.process_id, trouble.program.as_deref()),
            (
                AdbGateTrouble::PortModeOff,
                Some(THERE),
                Some(Path::new(image))
            )
        );
        assert!(!machine.held.load(Ordering::Relaxed), "{image}");
    }

    let machine = on_adbs_own_port(OTHER_VERSION);
    let left = cleared_under(&machine, &|| {
        if machine.held.load(Ordering::Relaxed) {
            Mode::Off
        } else {
            Mode::Enforce
        }
    });
    assert!(matches!(left, Cleared::Left(_)), "{left:?}");
    assert!(machine.ended.lock().expect("the ended").is_empty());

    for (image, kind) in [
        (SPEAKER, AdbGateTrouble::PortOtherProgram),
        (INSTALLED, AdbGateTrouble::PortOtherInstallation),
    ] {
        for mode in [Mode::Enforce, Mode::Observe, Mode::Off] {
            let left = cleared_under(&on_adbs_own_port(image), &|| mode);
            assert!(
                matches!(&left, Cleared::Left(trouble) if trouble.kind == kind),
                "{mode} {image}: {left:?}"
            );
        }
    }
}

// Whose process on adb's own port is ended: that of an adb server which is not the real one, and nobody
// else's. Which is the real one is told by who listens on the server's port: another process that runs
// the protected adb, or nobody, and then the one on adb's own port goes, the protected adb's too. The
// very same process there is the real server itself and never ended; and where nobody can say who
// listens there, or another program does, nothing is ended either. The adb another installation of this
// software has, at its place there and with the bytes that installation lists, a program that is no
// adb, and everything nobody can tell for sure is left and said. What only looks like an installation's
// is another program's and ended: the protected one's bytes at another place, an adb anywhere else in
// an installation or below the gate's own, laid out as one or not, and one at an installation's place
// where other bytes are listed or no list can be read.
#[test]
fn nothing_but_another_adbs_server_is_ended_on_adbs_own_port() {
    let there = (PROTECTED, 1);
    let process = |id| Ok(LoopbackListener::Process(id));
    let behind = |image, listener| FakeMachine {
        listener,
        ..on_adbs_own_port(image)
    };
    let own = |on_adbs_own| FakeMachine {
        on_adbs_own: Some(on_adbs_own),
        ..on_adbs_own_port(OTHER_VERSION)
    };
    let beside = |other| FakeMachine {
        listener: process(30),
        on_adbs_own: Some(process(THERE)),
        ..machine(&[None], &[(THERE, PROTECTED, 500), (30, other, 400)])
    };
    let nobody = Ok(LoopbackListener::Nobody);
    let several = Ok(LoopbackListener::Several);
    for (who, machine) in [
        ("another adb", on_adbs_own_port(OTHER_VERSION)),
        (
            "the protected adb by another way to its file",
            on_adbs_own_port(PROTECTED_BY_A_LINK),
        ),
        (
            "another adb where there is no real server",
            behind(OTHER_VERSION, nobody),
        ),
        (
            "the protected adb where there is no real server",
            behind(PROTECTED, nobody),
        ),
        (
            "the protected one's bytes at another place",
            on_adbs_own_port(SAME_BYTES_ELSEWHERE),
        ),
        (
            "an adb elsewhere in another installation",
            on_adbs_own_port(BESIDE_INSTALLED),
        ),
        (
            "an adb elsewhere in the gate's own installation",
            on_adbs_own_port(BELOW_OURS),
        ),
        (
            "an adb laid out as an installation's below the gate's own",
            on_adbs_own_port(LAID_OUT_BELOW_OURS),
        ),
        (
            "an adb at an installation's place with other bytes than listed",
            on_adbs_own_port(NOT_AS_LISTED),
        ),
        (
            "an adb at an installation's place without a list that can be read",
            on_adbs_own_port(WITHOUT_A_LIST),
        ),
    ] {
        let ended = cleared(&machine, there, &mut Closes::default(), Duration::ZERO);
        assert!(
            matches!(ended, Cleared::Ended(THERE, _)),
            "{who}: {ended:?}"
        );
        assert_eq!(*machine.ended.lock().expect("the ended"), [THERE], "{who}");
    }

    let its_id = Some(THERE);
    for (who, machine, protected, expected) in [
        (
            "the real server, which has a forward of adb's own port",
            behind(PROTECTED, process(THERE)),
            there,
            (AdbGateTrouble::PortTheServer, its_id, None),
        ),
        (
            "another adb's server on both ports",
            behind(OTHER_VERSION, process(THERE)),
            there,
            (AdbGateTrouble::PortTheServer, its_id, None),
        ),
        (
            "the protected adb where two processes listen on the server's port",
            behind(PROTECTED, several),
            there,
            (AdbGateTrouble::PortServerUntold, its_id, None),
        ),
        (
            "another adb where the system does not say who listens on the server's port",
            behind(OTHER_VERSION, Err(5)),
            there,
            (AdbGateTrouble::PortServerUntold, its_id, None),
        ),
        (
            "the protected adb where the server's process cannot be opened",
            behind(PROTECTED, process(31)),
            there,
            (AdbGateTrouble::PortServerUntold, its_id, None),
        ),
        (
            "the protected adb where a program that is no adb has the server's port",
            beside(SPEAKER),
            there,
            (AdbGateTrouble::PortServerUntold, its_id, None),
        ),
        (
            "the protected adb where another adb has the server's port",
            beside(OTHER_VERSION),
            there,
            (AdbGateTrouble::PortServerUntold, its_id, None),
        ),
        (
            "another installation's adb of the protected one's version",
            on_adbs_own_port(INSTALLED_SAME_BYTES),
            there,
            (AdbGateTrouble::PortOtherInstallation, its_id, None),
        ),
        (
            "another installation's adb of another version, where there is no real server",
            behind(INSTALLED, nobody),
            there,
            (AdbGateTrouble::PortOtherInstallation, its_id, None),
        ),
        (
            "an adb at an installation's place that cannot be read",
            on_adbs_own_port(UNREADABLE),
            there,
            (AdbGateTrouble::PortUntold, its_id, None),
        ),
        (
            "a program that is no adb",
            on_adbs_own_port(SPEAKER),
            there,
            (AdbGateTrouble::PortOtherProgram, its_id, None),
        ),
        (
            "an adb whose file is gone",
            on_adbs_own_port(GONE),
            there,
            (AdbGateTrouble::PortUntold, its_id, None),
        ),
        (
            "another adb while the protected one's file is gone",
            on_adbs_own_port(OTHER_VERSION),
            (GONE, 1),
            (AdbGateTrouble::PortUntold, its_id, None),
        ),
        (
            "a process that cannot be opened",
            own(process(31)),
            there,
            (AdbGateTrouble::PortUntold, Some(31), None),
        ),
        (
            "two processes",
            own(several),
            there,
            (AdbGateTrouble::PortUntold, None, None),
        ),
        (
            "a table the system does not give",
            own(Err(5)),
            there,
            (AdbGateTrouble::PortUntold, None, Some(5)),
        ),
    ] {
        let left = cleared(&machine, protected, &mut Closes::default(), Duration::ZERO);
        let Cleared::Left(trouble) = &left else {
            panic!("{who}: {left:?}");
        };
        assert_eq!(
            (trouble.kind, trouble.process_id, trouble.os_error),
            expected,
            "{who}"
        );
        assert!(!machine.held.load(Ordering::Relaxed), "{who}");
    }
    let free = cleared(&own(nobody), there, &mut Closes::default(), Duration::ZERO);
    assert_eq!(free, Cleared::Free);
}

// Everything a process is ended for is looked at once more while it is held. One that has let go of
// adb's own port by then, that turns out to be the real server, or beside which nobody can say who the
// real server is any more, is not ended; a real server that came up as another process meanwhile saves
// nobody. A process the system does not let the gate end is said with the system's number.
#[test]
fn whose_process_is_ended_is_looked_at_again_while_it_is_held() {
    let process = |id| Ok(LoopbackListener::Process(id));
    let nobody = Ok(LoopbackListener::Nobody);
    let changed = |own, server| FakeMachine {
        listener: nobody,
        then: Some((own, server)),
        ..on_adbs_own_port(PROTECTED)
    };
    let refusing = FakeMachine {
        ending: Err(NotEnded::Refused(5)),
        ..on_adbs_own_port(OTHER_VERSION)
    };
    for (who, machine, tried, expected) in [
        (
            "nobody listens on adb's own port any more",
            changed(nobody, nobody),
            false,
            Some((AdbGateTrouble::PortUntold, None)),
        ),
        (
            "it listens on the server's port too",
            changed(process(THERE), process(THERE)),
            false,
            Some((AdbGateTrouble::PortUntold, None)),
        ),
        (
            "the system does not say any more who listens on the server's port",
            changed(process(THERE), Err(5)),
            false,
            Some((AdbGateTrouble::PortUntold, None)),
        ),
        (
            "the real server came up",
            changed(process(THERE), process(SERVER)),
            true,
            None,
        ),
        (
            "the system does not end it",
            refusing,
            true,
            Some((AdbGateTrouble::PortCloseRefused, Some(5))),
        ),
    ] {
        let there = (PROTECTED, 1);
        let what = cleared(&machine, there, &mut Closes::default(), Duration::ZERO);
        assert_eq!(
            !machine.ended.lock().expect("the ended").is_empty(),
            tried,
            "{who}"
        );
        match (&what, expected) {
            (Cleared::Ended(THERE, _), None) => {}
            (Cleared::Left(trouble), Some(expected)) => {
                assert_eq!((trouble.kind, trouble.os_error), expected, "{who}");
            }
            _ => panic!("{who}: {what:?}, not {expected:?}"),
        }
    }
}

// A program whose server comes back each time it is ended is ended three times within ten minutes, then
// left and said until the first of them is ten minutes ago; another program's is ended meanwhile.
#[test]
fn a_server_that_keeps_coming_back_is_left_after_three_times() {
    let there = (PROTECTED, 1);
    let mut closes = Closes::default();
    for (seconds, image, ended) in [
        (0, OTHER_VERSION, true),
        (5, OTHER_VERSION, true),
        (10, OTHER_VERSION, true),
        (15, OTHER_VERSION, false),
        (20, ANOTHER_VERSION, true),
        (599, OTHER_VERSION, false),
        (600, OTHER_VERSION, true),
        (601, OTHER_VERSION, false),
        (605, OTHER_VERSION, true),
    ] {
        let machine = on_adbs_own_port(image);
        match cleared(&machine, there, &mut closes, Duration::from_secs(seconds)) {
            Cleared::Ended(THERE, _) if ended => {}
            Cleared::Left(trouble) if !ended => {
                assert_eq!(trouble.kind, AdbGateTrouble::PortKeepsComing, "{seconds}");
                assert_eq!(trouble.process_id, Some(THERE), "{seconds}");
            }
            other => panic!("{seconds}: {other:?}"),
        }
    }
}

// One that ended by itself the moment it was to be ended is none the gate could not end: nobody has the port
// any more.
#[test]
fn a_server_that_is_gone_when_it_is_to_be_ended_leaves_the_port_free() {
    let machine = FakeMachine {
        ending: Err(NotEnded::Gone),
        ..on_adbs_own_port(OTHER_VERSION)
    };
    let mut closes = Closes::default();
    let free = cleared(&machine, (PROTECTED, 1), &mut closes, Duration::ZERO);
    assert_eq!(free, Cleared::Free);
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

    fn step_job(&self, _id: u32) -> Result<Option<u32>, u32> {
        Ok(None)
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
        panic!("every process that listens was asked for");
    }

    fn named_as_adb(&self) -> Option<BTreeSet<u32>> {
        panic!("the processes named as adb were asked for");
    }

    fn command_line(&self, _id: u32) -> Option<String> {
        panic!("a command line was asked for");
    }

    fn resolved(&self, path: &Path) -> Option<PathBuf> {
        Some(path.to_owned())
    }

    fn digest(&self, path: &Path) -> Option<Digest> {
        Some(Digest(
            [if path == Path::new(PROTECTED) { 1 } else { 2 }; 32],
        ))
    }

    fn listed_adb(&self, _root: &Path) -> Option<Digest> {
        panic!("an installation was looked for");
    }

    fn end(&self, _id: u32, _still: &dyn Fn() -> bool) -> Result<(), NotEnded> {
        panic!("a process was ended");
    }
}

// The tables do not grow with the programs for ever. Up to their bound every program has a row and
// its first refusal is said. What is new from there on is refused all the same and counted together
// in one row, and that a table is full is said once; a program that has its row is counted in it
// still. Whoever records what the gate says hears of each refusal that found no place that it was lost.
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
    assert_eq!(gate.news().1, 0);

    for port in bound + 1..=bound + 3 {
        ask(port);
    }
    ask(1);
    let (news, lost) = gate.news();
    assert_eq!((news.len(), lost), (KEPT, 3));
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
        caller.chose(b"host:transport-any");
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
    gate.register_devices(|_| DeviceOwnership::Managed);
    let mut caller = gate.caller(client, ACCEPTED_AT);
    for _ in 0..2 {
        assert_eq!(
            gate.judge(&mut caller, Some(b"host:transport:SERIAL01")).1,
            Judgment::WouldRefuse(Refusal::NotListed)
        );
    }
    let rows = gate.rows();
    assert_eq!(rows.len(), 1);
    let (judged, times) = &rows[0];
    assert_eq!(judged.program.digest, Some(Digest([4; 32])));
    assert!(judged.for_a_device);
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
            gate.judge(&mut caller, Some(b"host-serial:SERIAL01:get-state"))
                .1,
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
    assert_eq!(
        gate.judge(&mut caller, Some(b"host:version")).1,
        Judgment::Allowed
    );
    assert!(
        gate.rows()
            .iter()
            .any(|(row, _)| row.class == AdbRequestClass::Server && !row.for_a_device)
    );
}

/// An entry of the list for the program at `path`, whose digest repeats `byte`.
fn listed(path: &str, byte: u8) -> AllowedProgram {
    AllowedProgram {
        program: PathBuf::from(path),
        sha256: Digest([byte; 32]).to_string(),
    }
}

// The list, switch and mode change together, even for a client that already chose a device.
// Device ownership is not a property of the connection either. An invalid list changes nothing.
#[test]
fn the_rules_are_told_anew_while_the_gate_runs() {
    let (speaker, said) = gate(running(SPEAKER), Mode::Enforce);
    let refused = Judgment::Refused(Refusal::NotListed);
    let unknown = Judgment::Refused(Refusal::TargetUnknown);
    let unavailable = Judgment::Refused(Refusal::RegistryUnavailable);
    let rules = |mode, allow| Rules {
        mode,
        allow,
        check_device_registration: true,
    };
    let managed = format!("host:transport:{LENT}");
    let other = format!("host:tport:serial:{OTHER}");
    assert!(speaker.check_device_registration());
    assert_eq!(judged(&speaker, Some("host:version")).1, Judgment::Allowed);
    assert_eq!(judged(&speaker, Some(&managed)).1, unavailable);
    speaker.set_mode(Mode::Observe);
    speaker.register_devices(|_| DeviceOwnership::Unknown);
    assert_eq!(judged(&speaker, Some(&managed)).1, unavailable);
    speaker.set_mode(Mode::Enforce);

    let registered = Arc::new(AtomicBool::new(true));
    let now = Arc::clone(&registered);
    speaker.register_devices(move |asked| {
        let [lent, other] = [LENT, OTHER].map(AskedDevice::named);
        if Some(asked) == lent && now.load(Ordering::Relaxed) {
            DeviceOwnership::Managed
        } else {
            assert!(Some(asked) == lent || Some(asked) == other);
            DeviceOwnership::Unmanaged
        }
    });
    let client = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 50_000);
    let mut caller = speaker.caller(client, ACCEPTED_AT);
    let ask =
        |caller: &mut Caller, request: &str| speaker.judge(caller, Some(request.as_bytes())).1;
    assert_eq!(ask(&mut caller, &other), Judgment::Allowed);
    assert_eq!(ask(&mut caller, "shell:id"), unknown);
    caller.chose(other.as_bytes());
    assert_eq!(ask(&mut caller, "shell:id"), Judgment::Allowed);
    assert_eq!(ask(&mut caller, &state_of(LENT)), refused);
    assert_eq!(ask(&mut caller, &managed), refused);

    let with_it = vec![listed(LISTED, 3), listed(SPEAKER, 4)];
    assert!(speaker.judge_by(&rules(Mode::Enforce, with_it.clone())));
    assert_eq!(speaker.rules().allow, with_it);
    assert_eq!(ask(&mut caller, &managed), Judgment::Allowed);
    caller.chose(managed.as_bytes());
    assert_eq!(ask(&mut caller, "shell:id"), Judgment::Allowed);
    // By its path and its bytes, not by its path alone.
    assert!(speaker.judge_by(&rules(Mode::Enforce, vec![listed(SPEAKER, 9)])));
    assert_eq!(ask(&mut caller, "shell:id"), refused);
    registered.store(false, Ordering::Relaxed);
    assert_eq!(ask(&mut caller, "shell:id"), Judgment::Allowed);
    registered.store(true, Ordering::Relaxed);
    assert_eq!(ask(&mut caller, "shell:id"), refused);
    assert_eq!(ask(&mut caller, &state_of(OTHER)), Judgment::Allowed);

    for not_told in [
        listed("speaker.exe", 4),
        listed(OTHER_VERSION, 2),
        AllowedProgram {
            sha256: "4".to_owned(),
            ..listed(SPEAKER, 4)
        },
    ] {
        let mut invalid = rules(Mode::Off, vec![listed(SPEAKER, 4), not_told]);
        invalid.check_device_registration = false;
        assert!(!speaker.judge_by(&invalid));
        assert_eq!(speaker.mode(), Mode::Enforce);
        assert!(speaker.check_device_registration());
        assert_eq!(ask(&mut caller, "shell:id"), refused);
    }

    speaker.register_devices(|_| panic!("the registration check is disabled"));
    let mut unchecked = rules(Mode::Enforce, Vec::new());
    unchecked.check_device_registration = false;
    assert!(speaker.judge_by(&unchecked));
    assert_eq!(speaker.rules(), unchecked);
    assert_eq!(ask(&mut caller, "shell:id"), Judgment::Allowed);
    assert_eq!(ask(&mut caller, "host:transport-any"), unknown);
    assert!(speaker.judge_by(&rules(Mode::Off, Vec::new())));
    assert!(speaker.check_device_registration());
    assert_eq!(ask(&mut caller, "shell:id"), Judgment::Allowed);
    assert_eq!(
        judged(&speaker, Some("host:kill")).1,
        Judgment::Refused(Refusal::WholeServer)
    );
    for notice in heard(&said) {
        let notice = notice.to_string();
        assert!(!notice.contains(LENT) && !notice.contains(OTHER));
    }
}

// The gate tells the Runtime of each target whether it may be a port of this machine, for a request that
// names the device and for one behind a choice of it. Here the Runtime cannot place one of its emulators and
// decides nothing of such a target: a phone on USB, told by its plain serial, passes all the same. Every
// other spelling counts as one that may be: this machine's own address, an emulator's console, an address
// that looks like another machine's, and a device adb found on the network.
#[test]
fn only_a_plain_serial_is_told_apart_from_a_port_of_this_machine() {
    let client = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 50_000);
    let (speaker, _) = gate(
        FakeMachine {
            devices: Some("SERIAL01\tdevice\n"),
            ..running(SPEAKER)
        },
        Mode::Enforce,
    );
    speaker.register_devices(|asked| {
        if asked.local_port {
            DeviceOwnership::Unknown
        } else {
            DeviceOwnership::Unmanaged
        }
    });
    let unavailable = Judgment::Refused(Refusal::RegistryUnavailable);
    for (name, expected) in [
        ("SERIAL01", Judgment::Allowed),
        (LENT, unavailable),
        ("localhost:16384", unavailable),
        ("[::1]:16384", unavailable),
        ("emulator-5554", unavailable),
        ("192.0.2.7:5555", unavailable),
        ("phone.example:5555", unavailable),
        ("adb-SERIAL01-AbCdEf._adb-tls-connect._tcp", unavailable),
    ] {
        let choice = format!("host:tport:serial:{name}");
        let mut caller = speaker.caller(client, ACCEPTED_AT);
        for request in [&state_of(name), &choice] {
            assert_eq!(
                speaker.judge(&mut caller, Some(request.as_bytes())).1,
                expected,
                "{request}"
            );
        }
        caller.chose(choice.as_bytes());
        assert_eq!(
            speaker.judge(&mut caller, Some(b"shell:id")).1,
            expected,
            "{name}"
        );
    }
}

// No other name of a host leads to a managed device on its port. Of every target with a port the gate says
// which one that is, and the Runtime here, whose device is on the port of LENT, decides nothing of another
// name with that port: a program on no list neither connects to such a target nor ends its connection, nor
// asks of it, chooses it or has a service of it behind a choice the server took. A name without a port is a
// device of that host to adb, whatever its port: the gate asks about the one the server has too, and where
// the server's list does not come nobody can say which device is meant. A device on a port of its own, a
// phone on USB and a program on the list pass as ever.
#[test]
fn a_managed_devices_port_is_reached_under_no_other_name_of_a_host() {
    const CONNECTED: &str = "SERIAL01\tdevice\n\
                             workstation:16384\tdevice\n\
                             phone.example:16384\toffline\n\
                             phone:5555\tdevice\n";
    let client = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 50_000);
    let before = |image: &'static str, devices: Option<&'static str>| {
        let machine = FakeMachine {
            devices,
            ..running(image)
        };
        let (gate, _) = gate(machine, Mode::Enforce);
        let managed = AskedDevice::named(LENT).expect("a device");
        gate.register_devices(move |asked| {
            if asked.token == managed.token {
                DeviceOwnership::Managed
            } else if asked.same_port == managed.same_port {
                DeviceOwnership::Unknown
            } else {
                DeviceOwnership::Unmanaged
            }
        });
        gate
    };
    let judgments = |gate: &Gate, name: &str| {
        let mut caller = gate.caller(client, ACCEPTED_AT);
        let choice = format!("host:transport:{name}");
        let mut requests = vec![state_of(name), choice.clone()];
        if name.contains(':') {
            requests.push(format!("host:connect:{name}"));
            requests.push(format!("host:disconnect:{name}"));
        }
        let mut judgments = requests
            .iter()
            .map(|request| gate.judge(&mut caller, Some(request.as_bytes())).1)
            .collect::<Vec<_>>();
        caller.chose(choice.as_bytes());
        judgments.push(gate.judge(&mut caller, Some(b"shell:id")).1);
        judgments
    };
    let unlisted = before(SPEAKER, Some(CONNECTED));
    let on_the_list = before(LISTED, None);
    let unavailable = Judgment::Refused(Refusal::RegistryUnavailable);
    for (name, expected) in [
        (LENT, Judgment::Refused(Refusal::NotListed)),
        ("workstation:16384", unavailable),
        ("phone.example:16384", unavailable),
        ("192.0.2.7:16384", unavailable),
        ("workstation", unavailable),
        ("WORKSTATION", unavailable),
        ("phone.example", unavailable),
        (OTHER, Judgment::Allowed),
        ("workstation:5555", Judgment::Allowed),
        ("192.0.2.7:5555", Judgment::Allowed),
        ("phone", Judgment::Allowed),
        ("SERIAL01", Judgment::Allowed),
    ] {
        for judgment in judgments(&unlisted, name) {
            assert_eq!(judgment, expected, "{name}");
        }
        for judgment in judgments(&on_the_list, name) {
            assert_eq!(judgment, Judgment::Allowed, "{name}");
        }
    }

    let without_a_list = before(SPEAKER, None);
    for (name, expected) in [
        ("SERIAL01", Judgment::Refused(Refusal::TargetUnknown)),
        ("192.0.2.7:5555", Judgment::Allowed),
    ] {
        for judgment in judgments(&without_a_list, name) {
            assert_eq!(judgment, expected, "{name}");
        }
    }
}

/// The device a step lends in the tests of one, and another of the machine's.
const LENT: &str = "127.0.0.1:16384";
const OTHER: &str = "127.0.0.1:16416";
/// The job of an external step, and one the system does not show the gate.
const JOB: u32 = 3;
const UNSEEN: u32 = 5;
/// The port forwards there are.
const FORWARDS: &str = "127.0.0.1:16416 tcp:1717 localabstract:tool\n\
                        127.0.0.1:16384 tcp:1718 localabstract:tool\n";

/// A machine on which the one process that connects runs `image` in the job [`JOB`], as long as the
/// test does not say otherwise.
fn in_a_step(image: &'static str) -> (FakeMachine, InAJob) {
    let machine = FakeMachine {
        step_job: Arc::new(Mutex::new(Ok(Some(JOB)))),
        forwards: Some(FORWARDS),
        ..running(image)
    };
    let step_job = Arc::clone(&machine.step_job);
    (machine, step_job)
}

fn loan(job: u32, device: Option<&str>) -> Loan {
    Loan {
        job,
        device: device.map(str::to_owned),
    }
}

/// A request for `device` that names it.
fn state_of(device: &str) -> String {
    format!("host-serial:{device}:get-state")
}

// Since 0.12.198 (contracts/linear-steps.md, "The adb gate"): a program an external step started has the
// one device the step lends it, the protected adb as a direct program on the list or not:
// that device by its name and behind a choice of it, its rows of a list, and the server's version.
// Another device, none, the whole server, a restart of its own device and what is not known are refused by
// the word the adb guard has for it; so it is recorded, without a device's name. Neither a loan nor
// the mode can give an adb at another path access or make a loan wider.
#[test]
fn an_external_steps_program_has_the_lent_device_and_nothing_else() {
    let client = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 50_000);
    let refused = |refusal| Judgment::Refused(Refusal::Step(refusal));
    let choice_of = |device: &str| format!("host:transport:{device}");
    for image in [PROTECTED, LISTED, SPEAKER] {
        let (gate, said) = gate(in_a_step(image).0, Mode::Enforce);
        let _loan = gate.lend(loan(JOB, Some(LENT))).expect("a loan");
        for request in ["host:version".to_owned(), state_of(LENT), choice_of(LENT)] {
            assert_eq!(
                judged(&gate, Some(&request)).1,
                Judgment::Allowed,
                "{image} {request}"
            );
        }
        for (request, refusal) in [
            (state_of(OTHER), AdbRefusal::DeviceNotLent),
            (choice_of(OTHER), AdbRefusal::DeviceNotLent),
            ("host:transport-any".to_owned(), AdbRefusal::DeviceNotNamed),
            ("shell:id".to_owned(), AdbRefusal::DeviceNotNamed),
            ("host:kill".to_owned(), AdbRefusal::CommandNotAllowed),
            (
                "host:killforward-all".to_owned(),
                AdbRefusal::FormNotAllowed,
            ),
            ("host:made-up".to_owned(), AdbRefusal::CommandNotAllowed),
        ] {
            assert_eq!(
                judged(&gate, Some(&request)).1,
                refused(refusal),
                "{image} {request}"
            );
        }
        assert_eq!(judged(&gate, None).1, Judgment::Refused(Refusal::NoRequest));

        let mut caller = gate.caller(client, ACCEPTED_AT);
        let choice = choice_of(LENT);
        gate.judge(&mut caller, Some(choice.as_bytes()));
        assert!(caller.narrowed().is_none());
        caller.chose(choice.as_bytes());
        for (request, expected) in [
            ("shell:id", Judgment::Allowed),
            ("root:", refused(AdbRefusal::CommandNotAllowed)),
            ("host:kill", refused(AdbRefusal::CommandNotAllowed)),
        ] {
            let judgment = gate.judge(&mut caller, Some(request.as_bytes())).1;
            assert_eq!(judgment, expected, "{image} {request}");
        }
        gate.judge(&mut caller, Some(b"host:devices"));
        assert!(
            matches!(caller.narrowed(), Some(Narrowed::Rows { device }) if device == LENT),
            "{image}"
        );

        let (news, _) = gate.news();
        let News::Refused(first) = &news[0] else {
            panic!("{news:?}");
        };
        assert_eq!(
            (first.refusal, first.adb_refusal),
            (
                AdbGateRefusal::ExternalStep,
                Some(AdbRefusal::DeviceNotLent)
            )
        );
        for said in heard(&said) {
            let said = said.to_string();
            assert!(!said.contains(LENT) && !said.contains(OTHER), "{said}");
        }
    }

    for mode in [Mode::Enforce, Mode::Observe, Mode::Off] {
        for (image, why) in [
            (OTHER_VERSION, Refusal::OtherAdb),
            (SAME_BYTES_ELSEWHERE, Refusal::OtherAdb),
            (RENAMED_COPY, Refusal::OtherAdb),
            (UNREADABLE, Refusal::Untold(Untold::File)),
        ] {
            let (gate, _) = gate(in_a_step(image).0, mode);
            assert!(gate.judge_by(&Rules {
                mode,
                check_device_registration: false,
                allow: vec![listed(RENAMED_COPY, 1)],
            }));
            let _loan = gate.lend(loan(JOB, Some(LENT))).expect("a loan");
            assert_eq!(
                judged(&gate, Some(&state_of(LENT))).1,
                Judgment::Refused(why)
            );
        }
        let (gate, _) = gate(in_a_step(LISTED).0, mode);
        gate.set_check_device_registration(false);
        let _loan = gate.lend(loan(JOB, Some(LENT))).expect("a loan");
        let mut caller = gate.caller(client, ACCEPTED_AT);
        let choice = choice_of(OTHER);
        assert_eq!(
            gate.judge(&mut caller, Some(choice.as_bytes())).1,
            refused(AdbRefusal::DeviceNotLent)
        );
        gate.judge(&mut caller, Some(b"host:devices"));
        assert!(matches!(caller.narrowed(), Some(Narrowed::Rows { device }) if device == LENT));
        assert_eq!(
            gate.judge(&mut caller, Some(b"host:kill")).1,
            refused(AdbRefusal::CommandNotAllowed)
        );
        assert_eq!(
            gate.judge(&mut caller, Some(b"shell:id")).1,
            refused(AdbRefusal::DeviceNotNamed)
        );
    }
}

// Observation still enforces the loan: a shell on the lent device, a port forward made and taken
// away and the list of devices are allowed and counted so. Another device is refused outright.
#[test]
fn a_gate_that_observes_takes_nothing_the_step_lends_for_refused() {
    let client = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 50_000);
    let (gate, _) = gate(in_a_step(PROTECTED).0, Mode::Observe);
    let _loan = gate.lend(loan(JOB, Some(LENT))).expect("a loan");
    let refused = || {
        gate.rows()
            .iter()
            .filter_map(|(judged, _)| match judged.judgment {
                Judgment::Refused(refusal) => Some(refusal),
                Judgment::Allowed => None,
                Judgment::WouldRefuse(refusal) => panic!("a loan was not enforced: {refusal:?}"),
            })
            .collect::<Vec<_>>()
    };
    let shell_on = |device: &str| {
        judged(&gate, Some("host:version"));
        judged(&gate, Some(&format!("host-serial:{device}:features")));
        let mut caller = gate.caller(client, ACCEPTED_AT);
        let choice = format!("host:tport:serial:{device}");
        let choice_result = gate.judge(&mut caller, Some(choice.as_bytes())).1;
        if choice_result != Judgment::Allowed {
            return choice_result;
        }
        caller.chose(choice.as_bytes());
        gate.judge(&mut caller, Some(b"shell,v2,raw:id")).1
    };
    assert_eq!(shell_on(LENT), Judgment::Allowed);
    let named = |asked: &str| format!("host-serial:{LENT}:{asked}");
    let mut caller = gate.caller(client, ACCEPTED_AT);
    let made = named("forward:tcp:1718;tcp:1");
    gate.judge(&mut caller, Some(made.as_bytes()));
    let Some(Narrowed::Forward { loan: of, local }) = caller.narrowed() else {
        panic!("the forward is noted");
    };
    of.upgrade().expect("the loan").note(local);
    judged(&gate, Some(&named("killforward:tcp:1718")));
    judged(&gate, Some("host:devices"));
    assert_eq!(refused(), Vec::<Refusal>::new());

    let outside = Refusal::Step(AdbRefusal::DeviceNotLent);
    assert_eq!(shell_on(OTHER), Judgment::Refused(outside));
    assert!(refused().contains(&outside));
}

// A loan lasts as long as whoever told it holds on, so that none outlives the step or the Runtime. While
// the step's job is there and nobody says what is lent, before a loan, after one, and after a Runtime that
// ended, its programs reach no device, the one they were lent neither, on a connection they had before too;
// the next loan is the next one's device alone, and while two are said of one job there is none. Once the
// step is over the same process is a stranger as any other: the protected adb, or a program on no list.
// Where the system does not say whether a process is a step's, who would pass is refused. A loan without a
// device lets nothing through, and one of a job the gate cannot tell, or the system does not show, is none.
#[test]
fn a_loan_ends_with_whoever_told_it_and_a_step_without_one_reaches_no_device() {
    let client = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 50_000);
    let untold = Judgment::Refused(Refusal::StepUntold);
    let not_lent = Judgment::Refused(Refusal::Step(AdbRefusal::DeviceNotLent));
    let (machine, step_job) = in_a_step(PROTECTED);
    let (gate, _) = gate(machine, Mode::Enforce);
    let asked = |device: &str| judged(&gate, Some(&state_of(device))).1;
    assert_eq!(asked(LENT), untold);

    let first = gate.lend(loan(JOB, Some(LENT))).expect("a loan");
    assert_eq!(asked(LENT), Judgment::Allowed);
    let mut caller = gate.caller(client, ACCEPTED_AT);
    drop(first);
    assert_eq!(gate.judge(&mut caller, Some(b"host:version")).1, untold);
    assert_eq!(asked(LENT), untold);
    assert_eq!(asked(OTHER), untold);

    let second = gate.lend(loan(JOB, Some(OTHER))).expect("a loan");
    assert_eq!(gate.judge(&mut caller, Some(b"host:version")).1, untold);
    assert_eq!(asked(LENT), not_lent);
    assert_eq!(asked(OTHER), Judgment::Allowed);
    let mut second_caller = gate.caller(client, ACCEPTED_AT);
    let third = gate.lend(loan(JOB, Some(LENT))).expect("a loan");
    assert_eq!(
        gate.judge(&mut second_caller, Some(b"host:version")).1,
        untold
    );
    assert_eq!(asked(LENT), untold);
    assert_eq!(asked(OTHER), untold);
    drop(second);
    assert_eq!(asked(LENT), Judgment::Allowed);
    assert_eq!(asked(OTHER), not_lent);

    *step_job.lock().expect("the job") = Ok(None);
    assert_eq!(asked(LENT), Judgment::Allowed);
    assert_eq!(asked(OTHER), Judgment::Allowed);
    *step_job.lock().expect("the job") = Err(5);
    assert_eq!(
        asked(LENT),
        Judgment::Refused(Refusal::Untold(Untold::StepJobs(5)))
    );
    *step_job.lock().expect("the job") = Ok(Some(JOB));
    drop(third);

    let _nothing = gate.lend(loan(JOB, None)).expect("a loan");
    assert_eq!(asked(LENT), not_lent);
    assert_eq!(judged(&gate, Some("host:version")).1, not_lent);
    for (lent, why) in [
        (loan(STEP_JOBS, Some(LENT)), Answer::NotUnderstood),
        (loan(JOB, Some("")), Answer::NotUnderstood),
        (loan(UNSEEN, Some(LENT)), Answer::JobUnseen { os_error: 5 }),
    ] {
        assert_eq!(gate.lend(lent).err(), Some(why));
    }
}

// The port forwards: one is made only at an end no other device holds, and removed only when the step's
// own program made it and the lent device holds it; where adb's list does not come nobody can say so.
#[test]
fn an_external_step_makes_and_removes_its_own_port_forwards_alone() {
    let client = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 50_000);
    let (gate, _) = gate(in_a_step(SPEAKER).0, Mode::Enforce);
    let kept = gate.lend(loan(JOB, Some(LENT))).expect("a loan");
    let named = |asked: &str| format!("host-serial:{LENT}:{asked}");
    let asked = |request: &str| judged(&gate, Some(&named(request))).1;
    let not_lent = Judgment::Refused(Refusal::Step(AdbRefusal::DeviceNotLent));

    assert_eq!(asked("forward:tcp:1717;tcp:1"), not_lent);
    let mut caller = gate.caller(client, ACCEPTED_AT);
    let made = named("forward:tcp:1718;tcp:1");
    assert_eq!(
        gate.judge(&mut caller, Some(made.as_bytes())).1,
        Judgment::Allowed
    );
    let Some(Narrowed::Forward { loan: of, local }) = caller.narrowed() else {
        panic!("the forward is noted");
    };
    assert_eq!(asked("killforward:tcp:1718"), not_lent);
    of.upgrade().expect("the loan").note(local);
    kept.note("tcp:1717".to_owned());
    assert_eq!(asked("killforward:tcp:1718"), Judgment::Allowed);
    assert_eq!(asked("killforward:tcp:1717"), not_lent);

    let without_a_list = FakeMachine {
        forwards: None,
        ..in_a_step(SPEAKER).0
    };
    let (gate, _) = self::gate(without_a_list, Mode::Enforce);
    let _loan = gate.lend(loan(JOB, Some(LENT))).expect("a loan");
    let made = named("forward:tcp:1719;tcp:1");
    assert_eq!(judged(&gate, Some(&made)).1, not_lent);

    // Even a direct request naming an unmanaged device must not take another device's binding.
    let direct = |forwards| {
        let (gate, _) = self::gate(
            FakeMachine {
                forwards,
                ..running(SPEAKER)
            },
            Mode::Enforce,
        );
        gate.register_devices(|asked| {
            assert_eq!(Some(asked), AskedDevice::named(LENT));
            DeviceOwnership::Unmanaged
        });
        gate
    };
    let gate = direct(Some(FORWARDS));
    let ask = |request: &str| judged(&gate, Some(&named(request))).1;
    let unknown = Judgment::Refused(Refusal::TargetUnknown);
    assert_eq!(ask("forward:tcp:1717;tcp:1"), unknown);
    assert_eq!(ask("killforward:tcp:1717"), unknown);
    assert_eq!(ask("forward:tcp:1718;tcp:1"), Judgment::Allowed);
    assert_eq!(ask("killforward:tcp:1718"), Judgment::Allowed);
    assert_eq!(ask("forward:tcp:1719;tcp:1"), Judgment::Allowed);
    assert_eq!(ask("killforward:tcp:1719"), unknown);
    for rows in [None, Some("incomplete row\n")] {
        assert_eq!(judged(&direct(rows), Some(&made)).1, unknown);
    }
}

// What the gate did and what it first refused waits in the order it came until it is recorded: it is
// said again as long as it is not, what came after it stays, and a program that is refused again for the
// same reason adds nothing. Past the bound what is new is counted as lost, which is said until that is
// recorded too.
#[test]
fn what_is_to_be_recorded_waits_until_it_is() {
    let (speaker, _) = gate(running(SPEAKER), Mode::Enforce);
    let server = |process_id| News::Server {
        process_id,
        started: true,
        at_ms: 1,
    };
    speaker.note(server(25));
    for request in [
        "host:transport:SERIAL01",
        "host:transport:SERIAL01",
        "host:devices",
        "host:kill",
    ] {
        judged(&speaker, Some(request));
    }
    judged(&speaker, Some("host:transport-any"));
    speaker.register_devices(|_| DeviceOwnership::Managed);
    judged(&speaker, Some("host-serial:SERIAL01:features"));
    let first = |class, refusal, at_ms| {
        News::Refused(Refused {
            program: Some(PathBuf::from(SPEAKER)),
            sha256: Some(Digest([4; 32]).to_string()),
            class,
            refusal,
            adb_refusal: None,
            at_ms,
        })
    };
    let waits = vec![
        server(25),
        first(
            AdbRequestClass::Choice,
            AdbGateRefusal::RegistryUnavailable,
            100,
        ),
        first(
            AdbRequestClass::WholeServer,
            AdbGateRefusal::WholeServer,
            103,
        ),
        first(AdbRequestClass::Choice, AdbGateRefusal::TargetUnknown, 104),
        first(AdbRequestClass::Server, AdbGateRefusal::NotListed, 105),
    ];
    assert_eq!(speaker.news(), (waits.clone(), 0));
    assert_eq!(speaker.news(), (waits.clone(), 0));
    speaker.recorded(2, 0);
    assert_eq!(speaker.news(), (waits[2..].to_vec(), 0));
    speaker.recorded(5, 0);
    assert_eq!(speaker.news(), (Vec::new(), 0));

    for process_id in 0..u32::try_from(KEPT).expect("a bound") + 3 {
        speaker.note(server(process_id));
    }
    let (kept, lost) = speaker.news();
    assert_eq!((kept.len(), lost), (KEPT, 3));
    assert_eq!(kept[0], server(0));
    speaker.note(server(7));
    speaker.recorded(KEPT, 3);
    assert_eq!(speaker.news(), (Vec::new(), 1));
}

// However often one program's server is ended on another port, it is said and waits to be recorded once, the
// first one; the further ones are counted, with the last of them. Another program has its own, and so has
// the same one at another place. Past the bound a program that is new is not said, which is said once, and
// each server of it is lost, which is counted; one that has its row is counted in it still.
#[test]
fn a_server_that_is_ended_over_and_over_is_said_once_and_counted() {
    let (gate, said) = gate(running(SPEAKER), Mode::Enforce);
    let server = |program: &str, byte, at_ms| ClosedServer {
        process_id: 7,
        program: PathBuf::from(program),
        sha256: Some(Digest([byte; 32]).to_string()),
        port: 5038,
        at_ms,
    };
    for at_ms in 1..=5 {
        let first = gate.closed_elsewhere(server(OTHER_VERSION, 2, at_ms), at_ms);
        assert_eq!(first, at_ms == 1, "{at_ms}");
    }
    assert!(gate.closed_elsewhere(server(ANOTHER_VERSION, 5, 6), 6));
    let first = [server(OTHER_VERSION, 2, 1), server(ANOTHER_VERSION, 5, 6)];
    let news = first.clone().map(|server| News::Closed {
        count: server.at_ms,
        server,
    });
    assert_eq!(gate.news(), (news.to_vec(), 0));
    assert_eq!(heard(&said), first.map(Said::Closed));
    let row = |count, first_ms, last| ClosedProgram {
        count,
        first_ms,
        last,
    };
    assert_eq!(
        gate.closed_programs(),
        [
            row(5, 1, server(OTHER_VERSION, 2, 5)),
            row(1, 6, server(ANOTHER_VERSION, 5, 6)),
        ]
    );

    for number in 0..KEPT {
        gate.closed_elsewhere(server(&format!("C:/unpacked/{number}/adb.exe"), 2, 7), 7);
    }
    assert!(!gate.closed_elsewhere(server(OTHER_VERSION, 2, 8), 8));
    let rows = gate.closed_programs();
    assert_eq!(rows.len(), KEPT);
    assert!(rows.contains(&row(6, 1, server(OTHER_VERSION, 2, 8))));
    let (kept, lost) = gate.news();
    assert_eq!((kept.len(), lost), (KEPT, 2));
    let said = heard(&said);
    assert_eq!(said.len(), KEPT + 1);
    assert_eq!(said.last(), Some(&Said::ClosedFull));
}
