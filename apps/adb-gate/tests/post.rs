// SPDX-License-Identifier: AGPL-3.0-only

//! Since 0.12.196 (`contracts/runtime-config.md`, "The adb gate"): the gate's post, with the gate
//! itself and, for every adb, a program of the test's own copied under adb's name
//! (`src/fake_adb.rs`): that the server the gate starts, and the gate's port, outlive it; that a later
//! gate takes both on, though a client holds on to its connection or many have come and gone; whose
//! server is ended on the gate's port and whose is not, and that there are never two of the gate's
//! making; whose is ended on another port, of the programs below the test's folder alone; what the gate
//! has to say of all that until it is recorded; what the control channel answers, the end of the gate by
//! it among that; that a program in the very job the Runtime starts an external step in reaches the
//! device it is lent alone; that whoever keeps a gate can start it from a job no process may leave
//! (`GateStart::start`, which asks the machine's own WMI then); and that a gate which comes past the moment
//! it was given touches nothing. The ports are free ones of the machine, never adb's own, and every gate looks
//! for other programs' servers below the folder of its test alone (`support/mod.rs`). No adb runs, and no
//! device and no adb server is reached.

#![cfg(windows)]

mod support;

use actingcommand_adb_gate_link::{
    AdbGateRefusal, AdbGateTrouble, AllowedProgram, Answer, Ask, AskedDevice, Counts,
    DeviceOwnership, DeviceQueries, InstalledGate, KeptGate, LOG_FILE, Line, Loan, Mode, News,
    Place, ProtectedServer, Rules, Status, Trouble,
};
use actingcommand_contract::adb_child::ADB_GATE_FILE;
use actingcommand_device::{
    NamedProcessTree, ProcessTreeEnd, ProcessTreeRequest, ProcessTreeStdio, run_process_tree,
};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use support::{ADBS_OWN_PORT, gate_command, gate_program};
use tempfile::TempDir;

/// How long a test waits at most for what has to come.
const WAIT: Duration = Duration::from_secs(60);
const LOOK: Duration = Duration::from_millis(20);

/// The version the fake server answers.
const VERSION: &[u8] = b"OKAY00040029";

/// What each half of a build has.
const MANIFEST: &str = "BUILD-MANIFEST.json";

/// Tries `look` until it gives something; `None` when it did not in time.
fn within_the_wait<T>(mut look: impl FnMut() -> Option<T>) -> Option<T> {
    let until = Instant::now() + WAIT;
    loop {
        let seen = look();
        if seen.is_some() || Instant::now() >= until {
            return seen;
        }
        thread::sleep(LOOK);
    }
}

/// A port nobody listens on, never adb's own.
fn free_port() -> u16 {
    let port = TcpListener::bind(("127.0.0.1", 0))
        .and_then(|listener| listener.local_addr())
        .expect("a free port")
        .port();
    assert_ne!(port, ADBS_OWN_PORT, "the system gave adb's own port");
    port
}

/// What a test's programs share: a folder, and the listener the fake servers end with.
struct Bench {
    folder: TempDir,
    leash: TcpListener,
}

impl Bench {
    fn new() -> Self {
        Self {
            folder: tempfile::tempdir().expect("a folder"),
            leash: TcpListener::bind(("127.0.0.1", 0)).expect("a leash"),
        }
    }

    /// An adb of the test's own at a place named `place`.
    fn adb(&self, place: &str) -> PathBuf {
        let folder = self.folder.path().join(place);
        fs::create_dir_all(&folder).expect("a folder for it");
        let adb = folder.join("adb.exe");
        fs::copy(env!("CARGO_BIN_EXE_actingcommand-adb-gate-fake-adb"), &adb).expect("an adb");
        adb
    }

    /// Another build's: the same program with other bytes at its end, which it never looks at.
    fn other_adb(&self, place: &str) -> PathBuf {
        let adb = self.adb(place);
        with_other_bytes(&adb, &adb);
        adb
    }

    /// Makes the folder `name` an installation whose Tools list an adb of the digest `listed`.
    fn installation(&self, name: &str, listed: &str) {
        let root = self.folder.path().join(name);
        let tools = serde_json::json!({
            "files": [{ "path": "platform-tools/adb.exe", "sha256": listed }],
        });
        for (half, manifest) in [("runtime", "{}".to_owned()), ("tools", tools.to_string())] {
            let half = root.join(half);
            fs::create_dir_all(&half).expect("a folder of the installation");
            fs::write(half.join(MANIFEST), manifest).expect("its manifest");
        }
    }

    /// `command` with what the fake adbs it starts, or is one of, go by.
    fn on_the_bench(&self, mut command: Command) -> Command {
        let leash = self.leash.local_addr().expect("the leash").port();
        command
            .env("FAKE_ADB_NOTES", self.folder.path().join("notes.txt"))
            .env("FAKE_ADB_LEASH", leash.to_string())
            .stdin(Stdio::null());
        command
    }

    /// `adb`'s server on `port`, started by nobody of the gate's, once it answers.
    fn server(&self, adb: &Path, port: u16) -> Running {
        self.server_also_on(adb, port, None)
    }

    /// [`Self::server`], which listens on the port `also` too, as adb's does for a forward.
    fn server_also_on(&self, adb: &Path, port: u16, also: Option<u16>) -> Running {
        let server = self.started(adb, port, also, &["nodaemon", "server"]);
        within_the_wait(|| TcpStream::connect(("127.0.0.1", port)).ok()).expect("it listens");
        server
    }

    /// `adb` as it was started with `words` behind its port, on which it is about to listen.
    fn started(&self, adb: &Path, port: u16, also: Option<u16>, words: &[&str]) -> Running {
        let started = self
            .on_the_bench(Command::new(adb))
            .envs(also.map(|port| ("FAKE_ADB_ALSO", port.to_string())))
            .args(["-L", &format!("tcp:localhost:{port}")])
            .args(words)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("it starts");
        Running(started)
    }

    /// How an adb was told to start a server, each time.
    fn starts(&self) -> Vec<String> {
        self.noted("start-server")
    }

    /// Whether a server ever began while another of this bench ran.
    fn had_two(&self) -> bool {
        !self.noted("a server beside another").is_empty()
    }

    fn noted(&self, words: &str) -> Vec<String> {
        fs::read_to_string(self.folder.path().join("notes.txt"))
            .unwrap_or_default()
            .lines()
            .filter(|line| line.contains(words))
            .map(str::to_owned)
            .collect()
    }
}

/// Writes the program at `from` to `to` with other bytes at its end, which it never looks at.
fn with_other_bytes(from: &Path, to: &Path) {
    let mut bytes = fs::read(from).expect("a program");
    bytes.extend_from_slice(b"another build");
    fs::write(to, bytes).expect("another build of it");
}

/// A gate of a later build than [`gate_program`].
fn later_gate(bench: &Bench) -> PathBuf {
    let later = bench.folder.path().join("later-gate.exe");
    with_other_bytes(gate_program(), &later);
    later
}

/// A process of the test's, ended with it.
struct Running(Child);

impl Running {
    fn id(&self) -> u32 {
        self.0.id()
    }

    fn runs(&mut self) -> bool {
        self.0.try_wait().expect("its state").is_none()
    }

    /// How it ended by itself, or by another program.
    fn ended(&mut self) -> ExitStatus {
        within_the_wait(|| self.0.try_wait().expect("its state")).expect("it ends")
    }

    fn end(&mut self) {
        self.0.kill().expect("it is ended");
        self.0.wait().expect("it is gone");
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Gate {
    process: Running,
    port: u16,
    /// What it says on standard error.
    said: PathBuf,
}

impl Gate {
    /// The gate `program` on `port`, 0 for one of the system's choice, before the server of `adb` on
    /// `server_port`; it looks below the folder of `bench` alone.
    fn start(
        bench: &Bench,
        program: &Path,
        port: u16,
        (adb, server_port): (&Path, u16),
        more: &[&str],
    ) -> Self {
        let said = bench
            .folder
            .path()
            .join(format!("said-{}.txt", free_port()));
        let mut gate = bench
            .on_the_bench(gate_command(program, (port, server_port), &bench.folder))
            .arg("--protected-adb")
            .arg(adb)
            .args(["--protected-sha256", &sha256(adb)])
            .args(more)
            .stdout(if port == 0 {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stderr(File::create(&said).expect("a file for what it says"))
            .spawn()
            .expect("the gate starts");
        let output = gate.stdout.take();
        let mut gate = Self {
            process: Running(gate),
            port,
            said,
        };
        if let Some(output) = output {
            let mut line = String::new();
            BufReader::new(output)
                .read_line(&mut line)
                .expect("the gate's first line");
            gate.port = line
                .split_once("listening on 127.0.0.1:")
                .and_then(|(_, rest)| rest.split_once(','))
                .and_then(|(port, _)| port.parse().ok())
                .unwrap_or_else(|| panic!("no port in {line:?}; {}", gate.said()));
        }
        gate
    }

    fn said(&self) -> String {
        fs::read_to_string(&self.said).unwrap_or_default()
    }

    /// What the gate itself, not another on its port, says of itself once `done` is.
    #[track_caller]
    fn once(&self, done: impl Fn(&Status) -> bool) -> Status {
        let mut last = None;
        let seen = within_the_wait(|| {
            last = status(self.port);
            last.clone()
                .filter(|status| status.process_id == self.process.id() && done(status))
        });
        seen.unwrap_or_else(|| panic!("the last answer was {last:?}; it said {}", self.said()))
    }

    /// [`Self::once`] it has its port and the server is there.
    #[track_caller]
    fn once_it_stands(&self) -> Status {
        self.once(|status| {
            matches!(status.stand, Place::Held { .. })
                && matches!(status.server, Place::Held { .. })
        })
    }
}

fn sha256(file: &Path) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(fs::read(file).expect("a file")))
}

fn channel(port: u16) -> Option<Line> {
    Line::open(port, Instant::now() + LOOK).ok()
}

fn status(port: u16) -> Option<Status> {
    match channel(port)?.ask(Ask::Status, Instant::now() + WAIT) {
        Ok(Answer::Status(status)) => Some(*status),
        _ => None,
    }
}

fn counts(port: u16) -> Counts {
    let mut line = channel(port).expect("the gate's channel");
    match line.ask(Ask::Counts, Instant::now() + WAIT) {
        Ok(Answer::Counts(counts)) => *counts,
        answer => panic!("{answer:?}"),
    }
}

/// `request` as adb sends it.
fn framed(request: &str) -> Vec<u8> {
    format!("{:04x}{request}", request.len()).into_bytes()
}

fn connect(port: u16) -> TcpStream {
    let stream = TcpStream::connect(("127.0.0.1", port)).expect("somebody listens");
    stream
        .set_read_timeout(Some(WAIT))
        .expect("a bound for its reads");
    stream
}

/// Everything that is answered to `request` on `port`.
fn answer(port: u16, request: &str) -> Vec<u8> {
    let mut stream = connect(port);
    stream.write_all(&framed(request)).expect("it is taken");
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).expect("the answer ends");
    answer
}

/// A choice or service the fake server answers with just OKAY. The gate may first ask the Runtime.
fn ask(mut stream: &TcpStream, request: &str, at_the_gate: impl FnOnce()) -> Vec<u8> {
    stream.write_all(&framed(request)).expect("it is taken");
    at_the_gate();
    let mut answer = vec![0; 4];
    stream.read_exact(&mut answer).expect("an answer");
    if answer == b"FAIL" {
        stream.read_to_end(&mut answer).expect("the refusal ends");
    }
    answer
}

/// A client that has a service of a device through the gate on `port` and holds on to it.
fn held_connection(port: u16) -> TcpStream {
    let stream = connect(port);
    for request in ["host:transport:SERIAL01", "exec:made-up"] {
        assert_eq!(ask(&stream, request, || {}), b"OKAY");
    }
    stream
}

// No gate of these tests reaches a process beyond its test, whatever the test asks for. One that is to stand
// on adb's own port, or to have the server there behind it, fails before anything is started; each start has
// the test's folder to look below, and one that is given another beside it is none; and no test's file names
// the option of the port, without which a gate does not stand, so that every start is the fixture's. Nothing
// here can become a gate however wrong the fixture is: the one program that is started is not told its adb.
#[test]
fn no_gate_of_a_test_has_adbs_own_port_or_looks_beyond_the_folder_of_the_test() {
    let folder = tempfile::tempdir().expect("a folder");
    for ports in [(ADBS_OWN_PORT, 25_037), (25_037, ADBS_OWN_PORT)] {
        let made = std::panic::catch_unwind(|| gate_command(gate_program(), ports, &folder));
        assert!(made.is_err(), "{ports:?}");
    }

    let mut start = gate_command(gate_program(), (0, 25_037), &folder);
    let words = start.get_args().collect::<Vec<_>>();
    let looks = words
        .iter()
        .position(|word| *word == "--look-below")
        .expect("where it looks");
    assert_eq!(Path::new(words[looks + 1]), folder.path());
    let ended = start
        .args(["--look-below", r"C:\"])
        .output()
        .expect("it runs");
    let said = String::from_utf8_lossy(&ended.stderr);
    assert!(!ended.status.success(), "{said}");
    assert!(said.contains("--look-below is given twice"), "{said}");

    let option = format!("\"--{}\"", "port");
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let files = fs::read_dir(tests)
        .expect("the tests")
        .map(|entry| entry.expect("one of them").path())
        .filter(|path| path.is_file())
        .collect::<Vec<_>>();
    assert!(files.len() > 1, "{files:?}");
    for file in files {
        let text = fs::read_to_string(&file).expect("its text");
        assert!(!text.contains(&option), "{}", file.display());
    }
}

// A gate that is ended, here by force and with a client that holds on to its connection, takes neither
// the server it started with it nor its port: the server still answers, and the next gate has the port
// and takes on that very server without starting another. The server was started once, as an adb is
// told to: on its port by the name of this machine, with the port and the switch in its environment.
#[test]
fn the_server_and_the_port_outlive_the_gate_and_the_next_one_takes_them_on() {
    let bench = Bench::new();
    let adb = bench.adb("protected");
    let server_port = free_port();
    let behind = (adb.as_path(), server_port);
    let mut first = Gate::start(
        &bench,
        gate_program(),
        0,
        behind,
        &["--check-device-registration", "false"],
    );
    let stood = first.once_it_stands();
    assert!(!stood.check_device_registration);
    assert!(stood.server_started);
    assert_eq!(
        bench.starts(),
        [format!(
            "-L tcp:localhost:{server_port} start-server | {server_port} 1"
        )]
    );
    let held = held_connection(first.port);

    first.process.end();
    assert_eq!(answer(server_port, "host:version"), VERSION);
    let next = Gate::start(&bench, gate_program(), first.port, behind, &[]);
    let stands = next.once_it_stands();
    assert!(stands.check_device_registration);
    assert!(ask(&connect(next.port), "host:transport:SERIAL01", || {}).starts_with(b"FAIL"));
    assert_eq!(stands.server, stood.server);
    assert!(!stands.server_started);
    assert_eq!(bench.starts().len(), 1);
    drop(held);
}

// A later build takes the place of the gate that stands while a client of that one holds on to its
// connection and never lets go: it has the port, judges by the mode the earlier one was told, and
// takes on the same server; the earlier one ends and the client's connection with it, and the later one
// has both to say. The same gate started once more leaves the one that stands alone and ends.
#[test]
fn a_later_gate_takes_the_port_from_one_whose_client_holds_on() {
    let bench = Bench::new();
    let adb = bench.adb("protected");
    let behind = (adb.as_path(), free_port());
    let mut earlier = Gate::start(&bench, gate_program(), 0, behind, &["--mode", "off"]);
    let stood = earlier.once_it_stands();
    let mut held = held_connection(earlier.port);

    let later_program = later_gate(&bench);
    let later = Gate::start(&bench, &later_program, earlier.port, behind, &[]);
    let stands = later.once_it_stands();
    assert_eq!(stands.mode, Mode::Off);
    assert_eq!(stands.server, stood.server);
    assert_eq!(stands.program_sha256, sha256(&later_program));
    assert!(earlier.process.ended().success(), "{}", earlier.said());
    assert!(matches!(held.read(&mut [0; 1]), Ok(0) | Err(_)));
    assert_eq!(bench.starts().len(), 1);
    let news = counts(later.port).news;
    let [
        News::Relieved { process_id, .. },
        News::Server {
            process_id: server,
            started,
            ..
        },
    ] = news.as_slice()
    else {
        panic!("{news:?}");
    };
    assert_eq!(*process_id, Some(stood.process_id));
    let process_id = *server;
    assert_eq!(
        (Place::Held { process_id }, *started),
        (stood.server, false)
    );

    let mut again = Gate::start(&bench, &later_program, earlier.port, behind, &[]);
    assert!(again.process.ended().success(), "{}", again.said());
    assert_eq!(later.once_it_stands().process_id, stands.process_id);
}

// The same with clients that are no trouble: many connections have ended in good order, as each command
// of an adb leaves one, and the one there still is lets go the moment it is cut. What the system keeps
// of a connection that ended does not keep the port from the later gate, which tries for no longer than
// its two seconds and goes away when it does not get it.
#[test]
fn a_later_gate_takes_the_port_though_many_connections_have_ended_on_it() {
    let bench = Bench::new();
    let adb = bench.adb("protected");
    let behind = (adb.as_path(), free_port());
    let mut earlier = Gate::start(&bench, gate_program(), 0, behind, &["--mode", "off"]);
    earlier.once_it_stands();
    for _ in 0..50 {
        assert_eq!(answer(earlier.port, "host:version"), VERSION);
    }
    let mut connection = held_connection(earlier.port);
    let client = thread::spawn(move || {
        let read = connection.read(&mut [0; 1]);
        drop(connection);
        read
    });

    let later_program = later_gate(&bench);
    let later = Gate::start(&bench, &later_program, earlier.port, behind, &[]);
    later.once_it_stands();
    assert!(earlier.process.ended().success(), "{}", earlier.said());
    let read = client.join().expect("the client");
    assert!(matches!(read, Ok(0) | Err(_)), "{read:?}");
    assert_eq!(answer(earlier.port, "host:version"), VERSION);
}

// A gate that was asked for its port leaves it free, connections held on to or not, and tells whoever
// else asks that it is being taken; when the one that asked goes away without having taken it, the
// gate stands again.
#[test]
fn a_gate_whose_port_is_not_taken_after_all_stands_again() {
    let bench = Bench::new();
    let adb = bench.adb("protected");
    let gate = Gate::start(
        &bench,
        gate_program(),
        0,
        (adb.as_path(), free_port()),
        &["--mode", "off"],
    );
    gate.once_it_stands();
    let _held = held_connection(gate.port);

    let soon = || Instant::now() + WAIT;
    let mut asking = channel(gate.port).expect("the gate's channel");
    assert_eq!(
        asking.ask(Ask::HandOver, soon()),
        Ok(Answer::HandedOver {
            mode: Mode::Off,
            stood: true
        })
    );
    let mut other = channel(gate.port).expect("the gate's channel");
    assert_eq!(other.ask(Ask::HandOver, soon()), Ok(Answer::Busy));
    let taken = within_the_wait(|| TcpListener::bind(("127.0.0.1", gate.port)).ok());
    assert!(taken.is_some(), "the port is free; {}", gate.said());
    drop(taken);
    drop(asking);
    gate.once_it_stands();
    assert_eq!(answer(gate.port, "host:version"), VERSION);
}

/// What is in the way at a place, and which process it is about.
fn in_the_way(place: &Place) -> Option<(AdbGateTrouble, Option<u32>)> {
    match place {
        Place::Trouble(Trouble {
            kind, process_id, ..
        }) => Some((*kind, *process_id)),
        Place::Pending | Place::Held { .. } => None,
    }
}

// Whoever stands on the gate's port before it, while the real server is there: another adb's server is
// ended, and so is one the protected adb itself runs there; a program that is no adb is left as it is
// and said, and the gate takes the port once it is free.
#[test]
fn another_adbs_server_is_ended_on_the_port_and_nobody_elses() {
    let bench = Bench::new();
    let adb = bench.adb("protected");
    let server_port = free_port();
    let behind = (adb.as_path(), server_port);
    let mut real = bench.server(adb.as_path(), server_port);
    for beside in [bench.other_adb("other"), adb.clone()] {
        let port = free_port();
        let mut beside = bench.server(&beside, port);
        let gate = Gate::start(&bench, gate_program(), port, behind, &[]);
        let stands = gate.once_it_stands();
        beside.ended();
        assert_eq!(stands.closed.count, 1);
        let last = stands.closed.last.expect("the one that was ended");
        assert_eq!(last.process_id, beside.id());
        let ended = News::Closed {
            server: last,
            count: 1,
        };
        assert!(counts(gate.port).news.contains(&ended));
    }

    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("a program that is no adb");
    let port = listener.local_addr().expect("its address").port();
    let gate = Gate::start(&bench, gate_program(), port, behind, &[]);
    let expected = (AdbGateTrouble::PortOtherProgram, Some(std::process::id()));
    let blocked = gate.once(|status| in_the_way(&status.stand) == Some(expected));
    assert_eq!(blocked.closed.count, 0);
    assert!(TcpStream::connect(("127.0.0.1", port)).is_ok());
    drop(listener);
    gate.once_it_stands();
    assert!(real.runs());
    assert_eq!(bench.starts(), Vec::<String>::new());
}

// A gate that is switched off ends nobody's server: it leaves another adb's on its port, starts none
// beside it and says why it does not stand. Told to go by its rules again, here to observe alone, it ends
// that server, takes the port and has its own started.
#[test]
fn a_gate_that_is_switched_off_leaves_another_adbs_server_until_it_is_switched_on() {
    let bench = Bench::new();
    let adb = bench.adb("protected");
    let other = bench.other_adb("other");
    let port = free_port();
    let mut beside = bench.server(&other, port);
    let behind = (adb.as_path(), free_port());
    let gate = Gate::start(&bench, gate_program(), port, behind, &["--mode", "off"]);
    let its_id = Some(beside.id());
    let left = gate.once(|status| {
        in_the_way(&status.stand) == Some((AdbGateTrouble::PortModeOff, its_id))
            && in_the_way(&status.server) == Some((AdbGateTrouble::ServerWithheld, its_id))
    });
    assert_eq!(left.closed.count, 0);
    assert!(beside.runs());
    assert_eq!(bench.starts(), Vec::<String>::new());

    let rules = Rules {
        mode: Mode::Observe,
        ..Rules::default()
    };
    let mut line = channel(port).expect("the gate's channel");
    let told = line.ask(Ask::JudgeBy { rules }, Instant::now() + WAIT);
    assert!(matches!(told, Ok(Answer::Status(_))), "{told:?}");
    let stands = gate.once_it_stands();
    beside.ended();
    assert_eq!(stands.closed.count, 1);
    assert_eq!(bench.starts().len(), 1);
    assert!(!bench.had_two(), "{}", gate.said());
}

// While it stands a gate looks for other programs' adb servers on other ports too, here below the test's own
// folder alone, so that it reaches no process but this test's. The one that is there is ended and said with
// its port; one of the same program that is started later is ended too and only counted. What else it looked
// at all the while runs on, and nothing is said of it: a server of the protected adb, one of another
// installation's, and a client of the very adb whose servers it ended, though that listens too. The server
// the gate stands for is the same throughout.
#[test]
fn another_programs_server_on_another_port_is_ended_while_the_gate_stands() {
    let bench = Bench::new();
    let adb = bench.adb("protected");
    let other = bench.other_adb("other");
    let installed = bench.other_adb(r"installation\tools\platform-tools");
    bench.installation("installation", &sha256(&installed));
    let client_port = free_port();
    let mut left = [
        bench.server(&adb, free_port()),
        bench.server(&installed, free_port()),
        bench.started(&other, client_port, None, &["track-devices"]),
    ];
    within_the_wait(|| TcpStream::connect(("127.0.0.1", client_port)).ok()).expect("it listens");
    let port = free_port();
    let mut there = bench.server(&other, port);

    let gate = Gate::start(
        &bench,
        gate_program(),
        0,
        (adb.as_path(), free_port()),
        &["--mode", "observe"],
    );
    let stood = gate.once_it_stands();
    let ended = gate.once(|status| status.closed.count == 1);
    there.ended();
    let last = ended.closed.last.expect("the one that was ended");
    assert_eq!((last.process_id, last.port), (there.id(), port));
    let news = News::Closed {
        server: last,
        count: 1,
    };
    assert!(counts(gate.port).news.contains(&news));

    // It may be ended the moment it listens, so nobody waits for that.
    let mut later = bench.started(&other, free_port(), None, &["nodaemon", "server"]);
    let status = gate.once(|status| status.closed.count == 2);
    later.ended();
    let Counts { news, closed, .. } = counts(gate.port);
    let said = |news: &&News| matches!(news, News::Closed { .. });
    assert_eq!(news.iter().filter(said).count(), 1, "{news:?}");
    let [program] = closed.as_slice() else {
        panic!("{closed:?}");
    };
    assert_eq!((program.count, program.last.process_id), (2, later.id()));
    assert!(status.left_servers.is_empty(), "{status:?}");
    assert_eq!(status.server, stood.server);
    for process in &mut left {
        assert!(process.runs(), "{}", gate.said());
    }
}

// A server of the protected adb that is not the one the gate stands for, as the one from before the
// configured port was changed, takes the phones from it too: nothing ends it, and the gate tells it with its
// process and its port for as long as it runs.
#[test]
fn another_server_of_the_protected_adb_is_told_for_as_long_as_it_runs() {
    let bench = Bench::new();
    let adb = bench.adb("protected");
    let port = free_port();
    let mut before = bench.server(&adb, port);
    let behind = (adb.as_path(), free_port());
    let gate = Gate::start(&bench, gate_program(), 0, behind, &[]);
    let told = [ProtectedServer {
        process_id: before.id(),
        port,
    }];
    let status = gate.once(|status| status.protected_elsewhere == told);
    assert_eq!(status.closed.count, 0);
    assert!(status.left_servers.is_empty(), "{status:?}");
    assert!(before.runs());
    before.end();
    gate.once(|status| status.protected_elsewhere.is_empty());
}

// The server's port was changed: the server from before still stands on the gate's port, and nobody
// listens on the new one. It is ended and the port taken before another is started, once, so that there
// are never two.
#[test]
fn the_server_from_before_the_port_was_changed_is_ended_before_another_is_started() {
    let bench = Bench::new();
    let adb = bench.adb("protected");
    let (port, server_port) = (free_port(), free_port());
    let mut before = bench.server(&adb, port);
    let gate = Gate::start(
        &bench,
        gate_program(),
        port,
        (adb.as_path(), server_port),
        &[],
    );
    let stands = gate.once_it_stands();
    before.ended();
    assert_ne!(
        stands.server,
        Place::Held {
            process_id: before.id()
        }
    );
    assert_eq!(answer(server_port, "host:version"), VERSION);
    assert_eq!(bench.starts().len(), 1);
    assert!(!bench.had_two(), "{}", gate.said());
}

// The real server itself has the gate's port beside its own, as a forward gives it: it is left running
// and said to be that, and it is the server the gate stands for.
#[test]
fn the_real_server_is_never_ended_though_it_has_the_gates_port_too() {
    let bench = Bench::new();
    let adb = bench.adb("protected");
    let (port, server_port) = (free_port(), free_port());
    let mut real = bench.server_also_on(&adb, server_port, Some(port));
    let gate = Gate::start(
        &bench,
        gate_program(),
        port,
        (adb.as_path(), server_port),
        &[],
    );
    let expected = (AdbGateTrouble::PortTheServer, Some(real.id()));
    let process_id = real.id();
    let status = gate.once(|status| {
        in_the_way(&status.stand) == Some(expected) && status.server == Place::Held { process_id }
    });
    assert_eq!(status.closed.count, 0);
    assert!(real.runs());
    assert_eq!(bench.starts(), Vec::<String>::new());
}

// The adb server of another installation of this software on the gate's port, told by its adb, which lies
// at its place there with the bytes that installation lists, is left running and said, be it of the
// protected adb's version or of another; and while it is there the gate starts none of its own beside
// it, which it does once the other is gone.
#[test]
fn another_installations_server_is_left_and_none_is_started_beside_it() {
    let bench = Bench::new();
    let adb = bench.adb("protected");
    let same_version = bench.adb(r"twin\tools\platform-tools");
    bench.installation("twin", &sha256(&same_version));
    let other_version = bench.other_adb(r"installation\tools\platform-tools");
    bench.installation("installation", &sha256(&other_version));
    for (starts, theirs) in [(1, same_version), (2, other_version)] {
        let (port, server_port) = (free_port(), free_port());
        let mut there = bench.server(&theirs, port);
        let gate = Gate::start(
            &bench,
            gate_program(),
            port,
            (adb.as_path(), server_port),
            &[],
        );
        let its_id = Some(there.id());
        let status = gate.once(|status| {
            in_the_way(&status.stand) == Some((AdbGateTrouble::PortOtherInstallation, its_id))
                && in_the_way(&status.server) == Some((AdbGateTrouble::ServerWithheld, its_id))
        });
        assert_eq!(status.closed.count, 0);
        assert!(there.runs());
        assert_eq!(bench.starts().len(), starts - 1);

        there.end();
        gate.once_it_stands();
        assert_eq!(bench.starts().len(), starts);
    }
}

// An adb that only looks like another installation's is another program's, and its server is ended: one
// with the protected adb's bytes at a place of its own, one put elsewhere below the gate's own
// installation, one below folders that have a build's manifests, which list its very bytes, and one at
// an installation's place where the manifest lists other bytes or cannot be read.
#[test]
fn an_adb_that_only_looks_like_an_installations_is_ended() {
    let bench = Bench::new();
    let adb = bench.adb(r"ours\tools\platform-tools");
    bench.installation("ours", &sha256(&adb));
    let server_port = free_port();
    let mut real = bench.server(&adb, server_port);

    let below_manifests = bench.other_adb(r"program\bin");
    bench.installation("program", &sha256(&below_manifests));
    fs::write(bench.folder.path().join("program").join(MANIFEST), "{}").expect("one more");
    let not_as_listed = bench.other_adb(r"changed\tools\platform-tools");
    bench.installation("changed", &sha256(&adb));
    let without_a_list = bench.other_adb(r"spoiled\tools\platform-tools");
    bench.installation("spoiled", &sha256(&without_a_list));
    let list = bench.folder.path().join("spoiled").join("tools");
    fs::write(list.join(MANIFEST), "no manifest").expect("a spoiled one");
    for theirs in [
        bench.adb("elsewhere"),
        bench.other_adb(r"ours\runner"),
        below_manifests,
        not_as_listed,
        without_a_list,
    ] {
        let port = free_port();
        let mut beside = bench.server(&theirs, port);
        let behind = (adb.as_path(), server_port);
        let gate = Gate::start(&bench, gate_program(), port, behind, &[]);
        let stands = gate.once_it_stands();
        beside.ended();
        assert_eq!(stands.closed.count, 1, "{}", theirs.display());
        assert_eq!(
            stands.closed.last.map(|server| server.process_id),
            Some(beside.id())
        );
    }
    assert!(real.runs());
    assert_eq!(bench.starts(), Vec::<String>::new());
}

// A gate that is told to leave ends and gives its port free, says which process the server is, and
// leaves that one running; the command that tells it says the same to a person, and says so where no
// gate stands.
#[test]
fn a_gate_that_is_told_to_leave_ends_and_its_server_runs_on() {
    let bench = Bench::new();
    let adb = bench.adb("protected");
    let server_port = free_port();
    let behind = (adb.as_path(), server_port);
    let mut gate = Gate::start(&bench, gate_program(), 0, behind, &[]);
    let stood = gate.once_it_stands();
    let mut line = channel(gate.port).expect("the gate's channel");
    let Ok(Answer::Leaving(last)) = line.ask(Ask::Leave, Instant::now() + WAIT) else {
        panic!("it leaves; {}", gate.said());
    };
    assert_eq!(last.server, stood.server);
    assert!(gate.process.ended().success(), "{}", gate.said());
    assert_eq!(answer(server_port, "host:version"), VERSION);
    assert!(channel(gate.port).is_none());

    let mut gate = Gate::start(&bench, gate_program(), gate.port, behind, &[]);
    assert_eq!(gate.once_it_stands().server, stood.server);
    let leave = || {
        let port = gate.port.to_string();
        let mut leave = bench.on_the_bench(Command::new(gate_program()));
        let output = leave.args(["--leave", &port]).output().expect("it runs");
        assert!(output.status.success(), "{output:?}");
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    let Place::Held { process_id } = stood.server else {
        panic!("{stood:?}");
    };
    let told = leave();
    assert!(
        told.contains(&format!("127.0.0.1:{server_port} is process {process_id} ")),
        "{told}"
    );
    let told = leave();
    assert!(told.contains("no gate stands on"), "{told}");
    assert!(gate.process.ended().success(), "{}", gate.said());
    assert_eq!(answer(server_port, "host:version"), VERSION);
    assert_eq!(bench.starts().len(), 1);
}

/// The gate on this port, which is no child of the test's; it is told to leave when the test is over.
struct LeftToItself(u16);

impl Drop for LeftToItself {
    fn drop(&mut self) {
        let until = Instant::now() + WAIT;
        if let Ok(mut line) = Line::open(self.0, until) {
            let _ = line.ask(Ask::Leave, until);
            line.ends(Some(until));
        }
    }
}

// Since 0.12.200: a gate is started as those that keep one start it, `GateStart::start`, once from a job
// that lets processes go and once from one that does not, as a tick of the watchdog may run in: there the
// system refuses what is to leave with its 5, and WMI starts the gate. Either way the process the start
// names is the gate, which has its rules and every path whole, spaces in them too, takes on the real server,
// and writes the same lines to the installation's log; and it stands on once the whole job it was started
// from has been ended. Only the one WMI starts is given a moment past which it does not stand (since
// 0.12.205), and it stands, since it comes before that.
#[test]
fn a_gate_is_started_from_a_job_nobody_may_leave_and_outlives_it() {
    let bench = Bench::new();
    let adb = bench.adb("the protected one");
    let digest = sha256(&adb);
    let server_port = free_port();
    let server = bench.server(&adb, server_port);
    for (job, refused) in [("let-go", 0), ("kept", 5)] {
        let root = bench.folder.path().join(format!("installation {job}"));
        fs::create_dir_all(root.join("tools")).expect("an install root");
        let program = root.join("tools").join("a gate.exe");
        fs::copy(gate_program(), &program).expect("its gate");
        let port = free_port();
        let _gate = LeftToItself(port);
        let starter = Command::new(env!("CARGO_BIN_EXE_actingcommand-adb-gate-fake-adb"))
            .args(["start-a-gate", job])
            .args([&root, &program])
            .args([port, server_port].map(|port| port.to_string()))
            .arg(&adb)
            .arg(&digest)
            .stdin(Stdio::null())
            .output()
            .expect("the starter runs");
        assert!(starter.status.success(), "{job}: {starter:?}");
        let printed = String::from_utf8_lossy(&starter.stdout);
        let numbers = printed
            .split_whitespace()
            .map(|number| number.parse::<u32>().expect("a number"))
            .collect::<Vec<_>>();
        let [number, process_id] = numbers.as_slice() else {
            panic!("{job}: {starter:?}");
        };
        assert_eq!(*number, refused, "{job}");

        let watchdog = root.join("watchdog");
        let log = || fs::read_to_string(watchdog.join(LOG_FILE)).expect("the gate's log");
        let mut last = None;
        let stands = within_the_wait(|| {
            last = status(port);
            last.clone()
                .filter(|status| matches!(status.server, Place::Held { .. }))
        })
        .unwrap_or_else(|| panic!("{job}: the last answer was {last:?}; it said {}", log()));
        let process_id = *process_id;
        assert_eq!(stands.process_id, process_id, "{job}");
        assert_eq!(stands.stand, Place::Held { process_id }, "{job}");
        let words = actingcommand_host_metrics::process_command_line(process_id)
            .expect("the gate's command line");
        let told_a_moment = words.contains("--not-after");
        assert_eq!(told_a_moment, job == "kept", "{job}: {words}");
        let process_id = server.id();
        assert_eq!(stands.server, Place::Held { process_id }, "{job}");
        let rules = Rules {
            mode: Mode::Observe,
            check_device_registration: false,
            allow: vec![AllowedProgram {
                program: root.join("speaker.exe"),
                sha256: digest.clone(),
            }],
        };
        assert_eq!(stands.rules(), rules, "{job}");

        let log = log();
        for line in [
            format!(
                "listening on 127.0.0.1:{port}, the adb server on 127.0.0.1:{server_port}, mode observe"
            ),
            format!("the adb server on port {server_port} is process {process_id}"),
        ] {
            let line = format!("actingcommand-adb-gate: {line} (at ");
            let said = log.lines().filter(|said| said.starts_with(&line)).count();
            assert_eq!(said, 1, "{job}: {line:?} in {log}");
        }
    }
    assert_eq!(bench.starts(), Vec::<String>::new());
}

// A gate that is given a log says everything there, behind what is in it, and nothing where whoever started
// it might not listen: here why it is none.
#[test]
fn a_gate_that_is_given_a_log_says_there_why_it_does_not_stand() {
    let bench = Bench::new();
    let log = bench.folder.path().join("the log.txt");
    fs::write(&log, "from before\n").expect("a log");
    let ended = gate_command(gate_program(), (0, free_port()), &bench.folder)
        .arg("--log")
        .arg(&log)
        .args(["--look-below", r"C:\"])
        .output()
        .expect("it runs");
    assert_eq!(ended.status.code(), Some(2), "{ended:?}");
    assert!(
        ended.stdout.is_empty() && ended.stderr.is_empty(),
        "{ended:?}"
    );
    let said = fs::read_to_string(&log).expect("the log");
    let expected = "from before\nactingcommand-adb-gate: --look-below is given twice (at ";
    assert!(said.starts_with(expected), "{said}");
}

// Since 0.12.205: a gate that comes past the moment it was given says so in its log, one line, and ends as
// one that failed, with nothing touched: another adb's server stands on its port as before, and no server
// was started. One that comes before its moment stands as ever and ends that server. A later build that
// comes too late then leaves that gate its place, and the connection of a client that holds on to it.
#[test]
fn a_gate_that_comes_too_late_says_so_and_touches_nothing() {
    const HOUR: Duration = Duration::from_secs(3600);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).expect("now");
    let [before, after] = [now - HOUR, now + HOUR].map(|moment| moment.as_millis().to_string());

    let bench = Bench::new();
    let adb = bench.adb("protected");
    let (port, behind) = (free_port(), (adb.as_path(), free_port()));
    let log = bench.folder.path().join("the log.txt");
    let comes_too_late = |program: &Path, lines: usize| {
        let to_the_log = log.to_str().expect("its path");
        let more = ["--log", to_the_log, "--not-after", &before];
        let mut gate = Gate::start(&bench, program, port, behind, &more);
        assert_eq!(gate.process.ended().code(), Some(1), "{}", gate.said());
        let said = fs::read_to_string(&log).expect("the log");
        let line = format!(
            "actingcommand-adb-gate: comes too late and does not stand: it was to by {before} ms (at "
        );
        let its_lines = said.lines().filter(|said| said.starts_with(&line)).count();
        assert_eq!((its_lines, said.lines().count()), (lines, lines), "{said}");
    };

    let mut beside = bench.server(&bench.other_adb("other"), port);
    comes_too_late(gate_program(), 1);
    assert!(beside.runs());
    assert!(channel(port).is_none());
    assert_eq!(bench.starts(), Vec::<String>::new());

    let more = [
        "--not-after",
        &after,
        "--check-device-registration",
        "false",
    ];
    let mut in_time = Gate::start(&bench, gate_program(), port, behind, &more);
    in_time.once_it_stands();
    beside.ended();
    let held = held_connection(port);
    comes_too_late(&later_gate(&bench), 2);
    assert!(in_time.process.runs(), "{}", in_time.said());
    assert_eq!(ask(&held, "exec:made-up", || {}), b"OKAY");
}

// A moment that is no count of milliseconds is refused, and the gate with it: it is none that stands
// without a moment.
#[test]
fn a_gate_that_is_given_no_real_moment_does_not_stand() {
    let bench = Bench::new();
    let adb = bench.adb("protected");
    let port = free_port();
    for moment in ["soon", "-1", "1.5"] {
        let more = ["--not-after", moment];
        let behind = (adb.as_path(), free_port());
        let mut gate = Gate::start(&bench, gate_program(), port, behind, &more);
        assert_eq!(gate.process.ended().code(), Some(2), "{}", gate.said());
        let why = "--not-after has a value it cannot have (at ";
        assert!(gate.said().contains(why), "{moment}: {}", gate.said());
        assert!(channel(port).is_none());
    }
    assert_eq!(bench.starts(), Vec::<String>::new());
}

/// The device an external step lends here, and the other one the fake server lists.
const LENT: &str = "127.0.0.1:16384";
const OTHER: &str = "127.0.0.1:16416";

/// What the program `adb`, started in `job` as the Runtime starts a step's program, is answered on `port`
/// to each of `requests`.
fn asked_in(
    job: &NamedProcessTree,
    adb: &Path,
    port: u16,
    requests: &[impl AsRef<str>],
) -> Vec<String> {
    let arguments = ["ask".to_owned(), port.to_string()]
        .into_iter()
        .chain(requests.iter().map(|request| request.as_ref().to_owned()))
        .collect::<Vec<_>>();
    let run = run_process_tree(
        job,
        ProcessTreeRequest {
            program: adb,
            arguments: &arguments,
            directory: adb.parent().expect("its folder"),
            environment: &[],
            time_limit: WAIT,
            stop: &|| false,
            output_limit: 64 * 1024,
            stdio: ProcessTreeStdio::Collected,
        },
    );
    assert_eq!(run.end, ProcessTreeEnd::Exited { exit_code: 0 }, "{run:?}");
    let output = run.output.expect("what it printed");
    String::from_utf8_lossy(&output.bytes)
        .lines()
        .map(str::to_owned)
        .collect()
}

/// `answer` is a refusal that ends with `why`.
#[track_caller]
fn refused_for(answer: &str, why: &str) {
    assert!(
        answer.starts_with("FAIL") && answer.ends_with(why),
        "{answer}"
    );
}

// Since 0.12.198: the program of an external step, here the protected adb itself, in the job the Runtime
// makes for it, told by the system though the program put itself into one of its own below that. While
// the Runtime's line holds the loan it reaches the lent device and is refused another one and the end of
// the server; of the device list it is handed the lent device's row; and it removes the port forward it
// made, by the end the server gave it, and none it did not make. Once that line has ended, as it does with the step and with the Runtime, the same job reaches no device, not
// the one it was lent either, until the next loan, and then that one's. The same program in no such job is
// told by its file alone, as ever.
#[test]
fn a_program_in_an_external_steps_job_reaches_the_lent_device_alone() {
    let bench = Bench::new();
    let adb = bench.adb("protected");
    let gate = Gate::start(&bench, gate_program(), 0, (adb.as_path(), free_port()), &[]);
    gate.once_it_stands();
    let job = NamedProcessTree::new().expect("a job by a name the gate knows");
    let lend = |device: &str| {
        let loan = Loan {
            job: job.number(),
            device: Some(device.to_owned()),
        };
        let mut line = channel(gate.port).expect("the gate's channel");
        assert_eq!(
            line.ask(Ask::Lend { loan }, Instant::now() + WAIT),
            Ok(Answer::Lent)
        );
        line
    };
    let choices = [LENT, OTHER].map(|device| format!("host:transport:{device}"));

    let line = lend(LENT);
    let named = |asked: &str| format!("host-serial:{LENT}:{asked}");
    let answers = asked_in(
        &job,
        &adb,
        gate.port,
        &[
            "host:version".to_owned(),
            choices[0].clone(),
            choices[1].clone(),
            "host:kill".to_owned(),
            "host:devices".to_owned(),
            named("killforward:tcp:41234"),
            named("forward:tcp:0;localabstract:tool"),
            named("killforward:tcp:41234"),
        ],
    );
    let [version, lent, other, kill, devices, not_made, made, removed] = answers.as_slice() else {
        panic!("{answers:?}");
    };
    assert_eq!(version.as_bytes(), VERSION);
    assert_eq!(lent, "OKAY");
    refused_for(other, "device_not_lent");
    refused_for(kill, "command_not_allowed");
    assert_eq!(*devices, format!("OKAY0017{LENT}\tdevice|"));
    refused_for(not_made, "device_not_lent");
    assert_eq!(made, "OKAYOKAY000541234");
    assert_eq!(removed, "OKAY");

    // A loan never admits a second adb, even a byte-for-byte copy. Neither observing nor turning
    // off registration or the gate gives the job the other device or its row.
    let copy = bench.adb("other");
    assert_eq!(sha256(&copy), sha256(&adb));
    let mut control = channel(gate.port).expect("the gate's channel");
    for (mode, check_device_registration) in [
        (Mode::Observe, true),
        (Mode::Enforce, false),
        (Mode::Off, true),
        (Mode::Enforce, true),
    ] {
        let rules = Rules {
            mode,
            check_device_registration,
            allow: Vec::new(),
        };
        let told = control.ask(Ask::JudgeBy { rules }, Instant::now() + WAIT);
        assert!(matches!(told, Ok(Answer::Status(_))), "{told:?}");
        let copied = asked_in(
            &job,
            &copy,
            gate.port,
            &["host:version", choices[0].as_str()],
        );
        assert_eq!(copied.len(), 2);
        for answer in copied {
            refused_for(&answer, &format!("use {}", adb.display()));
        }
        let answers = asked_in(
            &job,
            &adb,
            gate.port,
            &[choices[0].as_str(), choices[1].as_str(), "host:devices"],
        );
        assert_eq!(answers[0], "OKAY");
        refused_for(&answers[1], "device_not_lent");
        assert_eq!(answers[2], *devices);
    }
    assert!(
        counts(gate.port)
            .rows
            .iter()
            .any(|row| row.refusal == Some(AdbGateRefusal::OtherAdb) && !row.passed)
    );

    drop(line);
    // The gate hears of the line's end on a thread of its own.
    let after = within_the_wait(|| {
        let answers = asked_in(&job, &adb, gate.port, &choices);
        answers
            .iter()
            .all(|answer| answer.starts_with("FAIL"))
            .then_some(answers)
    });
    for answer in after.expect("the loan is over") {
        refused_for(&answer, "is not known here now");
    }
    let _line = lend(OTHER);
    let answers = asked_in(&job, &adb, gate.port, &choices);
    refused_for(&answers[0], "device_not_lent");
    assert_eq!(answers[1], "OKAY");

    let output = bench
        .on_the_bench(Command::new(&adb))
        .args(["ask", &gate.port.to_string()])
        .args(&choices)
        .output()
        .expect("it runs");
    let answers = String::from_utf8_lossy(&output.stdout);
    assert_eq!(answers.lines().collect::<Vec<_>>(), ["OKAY", "OKAY"]);
}

// The gate and the Runtime check where each other runs. In the test's installation this very test
// program stands for the Runtime, answering the gate on a line of its own. It is also the program
// that speaks to the gate's port, at first not on its list.
#[test]
fn the_mode_is_set_and_the_counts_are_read_over_the_channel() {
    const THIS: &str = stringify!(the_mode_is_set_and_the_counts_are_read_over_the_channel);
    const PORT: &str = "ACTINGCOMMAND_TEST_GATE_PORT";
    const RUNTIME: &str = r"runtime\actingcommand-actingd.exe";
    let this = std::env::current_exe().expect("this test program");
    let Some(port) = std::env::var_os(PORT) else {
        let bench = Bench::new();
        let root = bench.folder.path();
        let adb = bench.adb(r"tools\platform-tools");
        bench.installation("", &sha256(&adb));
        let program = root.join("tools").join(ADB_GATE_FILE);
        fs::copy(gate_program(), &program).expect("the installed gate");
        let runtime = root.join(RUNTIME);
        fs::copy(this, &runtime).expect("the test program as the Runtime");
        let gate = Gate::start(&bench, &program, 0, (&adb, free_port()), &[]);
        let stood = gate.once_it_stands();
        assert_eq!(stood.mode, Mode::Enforce);
        assert!(stood.check_device_registration);
        let again = Command::new(runtime)
            .args(["--exact", THIS])
            .env(PORT, gate.port.to_string())
            .output()
            .expect("the test in the installation");
        let printed = String::from_utf8_lossy(&again.stdout);
        assert!(
            again.status.success() && printed.contains("1 passed"),
            "{printed}{}; {}",
            String::from_utf8_lossy(&again.stderr),
            gate.said()
        );
        // Look at the actual reply, including any fields an older reader would discard.
        let mut line = channel(gate.port).expect("the gate's channel");
        line.say(&Ask::Counts).expect("ask for the counts");
        let receipt = line
            .line(Some(Instant::now() + WAIT))
            .expect("an answer")
            .expect("a line");
        assert!(matches!(
            serde_json::from_str::<Answer>(&receipt),
            Ok(Answer::Counts(_))
        ));
        let log = gate.said();
        assert!(log.contains("refused"), "{log}");
        for device in [LENT, OTHER] {
            assert!(!receipt.contains(device) && !log.contains(device));
        }
        gate.once_it_stands();
        return;
    };

    let port = port
        .to_str()
        .expect("a port")
        .parse::<u16>()
        .expect("a port");
    assert_ne!(port, ADBS_OWN_PORT);
    let root = this
        .parent()
        .and_then(Path::parent)
        .expect("an installation");
    assert_eq!(this, root.join(RUNTIME));
    let gate = InstalledGate::on(root, port);
    let mut devices = gate.device_queries().expect("the Runtime's line");
    let soon = || Instant::now() + WAIT;
    let query = |devices: &mut dyn DeviceQueries, device: &str| {
        assert_eq!(
            devices.next(soon()).expect("the gate asks"),
            Some(AskedDevice::named(device).expect("a device"))
        );
    };
    let mut checked = |stream: &TcpStream, request: &str, device: &str, ownership| {
        ask(stream, request, || {
            query(&mut *devices, device);
            devices.answer(ownership).expect("the gate hears");
        })
    };
    let [choice, other] = [LENT, OTHER].map(|device| format!("host:transport:{device}"));
    let first = checked(&connect(port), &choice, LENT, DeviceOwnership::Managed);
    assert!(first.starts_with(b"FAIL"));
    let advice = String::from_utf8(first).expect("a refusal");
    let adb = root.join(r"tools\platform-tools\adb.exe");
    assert!(advice.contains(&adb.display().to_string()), "{advice}");
    assert!(!advice.contains(LENT), "{advice}");

    let mut line = channel(port).expect("the gate's channel");
    let Counts { rows, news, .. } = counts(port);
    let [row] = rows.as_slice() else {
        panic!("{rows:?}");
    };
    assert_eq!(
        (row.refusal, row.passed, row.count),
        (Some(AdbGateRefusal::NotListed), false, 1)
    );
    assert_eq!(
        row.program.as_deref().and_then(Path::file_name),
        this.file_name()
    );
    let [News::Server { started: true, .. }, News::Refused(first)] = news.as_slice() else {
        panic!("{news:?}");
    };
    assert_eq!(
        (first.refusal, &first.program, &first.sha256),
        (AdbGateRefusal::NotListed, &row.program, &row.sha256)
    );
    let recorded = Ask::Recorded { news: 2, lost: 0 };
    assert!(matches!(line.ask(recorded, soon()), Ok(Answer::Status(_))));
    assert!(counts(port).news.is_empty());

    // The next request on the same connection sees both a change of ownership and a new choice.
    assert_eq!(answer(port, "host:version"), VERSION);
    for (request, device) in [("exec:made-up", LENT), (other.as_str(), OTHER)] {
        let client = connect(port);
        assert_eq!(
            checked(&client, &choice, LENT, DeviceOwnership::Unmanaged),
            b"OKAY"
        );
        assert!(checked(&client, request, device, DeviceOwnership::Managed).starts_with(b"FAIL"));
    }

    for (mode, check_device_registration) in [
        (Mode::Observe, true),
        (Mode::Off, true),
        (Mode::Enforce, false),
    ] {
        let rules = Rules {
            mode,
            check_device_registration,
            allow: Vec::new(),
        };
        let Ok(Answer::Status(told)) = line.ask(
            Ask::JudgeBy {
                rules: rules.clone(),
            },
            soon(),
        ) else {
            panic!("the rules are set");
        };
        assert_eq!(told.rules(), rules);
        assert_eq!(answer(port, "host:version"), VERSION);
        assert!(answer(port, "host:kill").starts_with(b"FAIL"), "{mode}");
        assert!(ask(&connect(port), "host:transport-any", || {}).starts_with(b"FAIL"));
        if mode == Mode::Observe {
            assert_eq!(
                checked(&connect(port), &choice, LENT, DeviceOwnership::Managed),
                b"OKAY"
            );
            assert!(
                counts(port)
                    .rows
                    .iter()
                    .any(|row| row.passed && row.refusal == Some(AdbGateRefusal::NotListed))
            );
            assert!(
                checked(&connect(port), &choice, LENT, DeviceOwnership::Unknown)
                    .starts_with(b"FAIL")
            );
        } else {
            assert_eq!(ask(&connect(port), &choice, || {}), b"OKAY");
        }
    }
    let allow = vec![AllowedProgram {
        program: row.program.clone().expect("this test program"),
        sha256: row.sha256.clone().expect("its digest"),
    }];
    let listed = Rules {
        mode: Mode::Enforce,
        check_device_registration: true,
        allow,
    };
    let mut not_told = listed.clone();
    not_told.allow[0].program = "this.exe".into();
    for (rules, understood) in [(listed, true), (not_told, false)] {
        let told = line.ask(Ask::JudgeBy { rules }, soon());
        assert_eq!(
            matches!(told, Ok(Answer::Status(_))),
            understood,
            "{told:?}"
        );
        assert_eq!(told == Ok(Answer::NotUnderstood), !understood);
        assert_eq!(ask(&connect(port), &choice, || {}), b"OKAY");
    }

    // Removing this program from the list takes effect even after the server took its choice.
    let client = connect(port);
    assert_eq!(ask(&client, &choice, || {}), b"OKAY");
    let rules = Rules::default();
    let told = line.ask(Ask::JudgeBy { rules }, soon());
    assert!(matches!(told, Ok(Answer::Status(_))), "{told:?}");
    assert!(checked(&client, "exec:made-up", LENT, DeviceOwnership::Managed).starts_with(b"FAIL"));

    // The Runtime goes away with a question outstanding. Nothing passes on the strength of the
    // preceding answer. A new line can serve the same gate.
    let client = connect(port);
    assert_eq!(
        checked(&client, &choice, LENT, DeviceOwnership::Unmanaged),
        b"OKAY"
    );
    let refused = ask(&client, "exec:made-up", || {
        query(&mut *devices, LENT);
        drop(devices);
    });
    assert!(refused.starts_with(b"FAIL"));
    let counted = counts(port);
    let refusals = |why| {
        counted
            .rows
            .iter()
            .filter(|row| row.refusal == Some(why) && !row.passed)
            .map(|row| row.count)
            .sum::<u64>()
    };
    assert_eq!(refusals(AdbGateRefusal::RegistryUnavailable), 2);
    assert_eq!(refusals(AdbGateRefusal::TargetUnknown), 3);
    // Each question says too whether its target may be a port of this machine, and which port it is.
    let mut devices = gate.device_queries().expect("the new line");
    let port_of = |device: &str| AskedDevice::named(device).expect("a device").same_port;
    for (device, local_port, same_port) in [
        (OTHER, true, port_of(OTHER)),
        ("workstation:16416", true, port_of(OTHER)),
        ("SERIAL01", false, None),
    ] {
        let asked = AskedDevice::named(device).expect("a device");
        assert_eq!(
            (asked.local_port, asked.same_port),
            (local_port, same_port),
            "{device}"
        );
        let choice = format!("host:transport:{device}");
        let allowed = ask(&connect(port), &choice, || {
            query(&mut *devices, device);
            devices
                .answer(DeviceOwnership::Unmanaged)
                .expect("the gate hears");
        });
        assert_eq!(allowed, b"OKAY", "{device}");
    }
    // A host's name alone is its device to adb, at whatever port the server has it: the gate asks the
    // server for that one's whole name, and the Runtime about it as well.
    let refused = ask(&connect(port), "host:transport:workstation", || {
        for (device, ownership) in [
            ("workstation", DeviceOwnership::Unmanaged),
            ("workstation:16384", DeviceOwnership::Unknown),
        ] {
            query(&mut *devices, device);
            devices.answer(ownership).expect("the gate hears");
        }
    });
    assert!(refused.starts_with(b"FAIL"));

    line.say(&"no ask").expect("the gate takes it");
    let answered = line.line(Some(soon())).expect("an answer").expect("a line");
    assert_eq!(
        serde_json::from_str::<Answer>(&answered).expect("an answer"),
        Answer::NotUnderstood
    );
    assert_eq!(line.ask(Ask::Taken, soon()), Ok(Answer::NotUnderstood));
}
