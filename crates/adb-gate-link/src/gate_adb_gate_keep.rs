// SPDX-License-Identifier: AGPL-3.0-only

// Since 0.12.196 (contracts/runtime-config.md, "The adb gate"): when a gate is started and when it is
// left alone, on gates of the test's own, and what an installation's gate is started with, from a
// temporary install root. No pipe is opened and nothing is started.

use crate::codes::{AdbGateCode, AdbGateTrouble};
use crate::keep::{Gates, Kept, keep_with, look};
use crate::pipe::Unanswered;
use crate::start::GateStart;
use crate::words::{Closed, Mode, Place, Status, Trouble};
use actingcommand_contract::adb_child::DEFAULT_ADB_SERVER_PORT;
use actingcommand_contract::outcome::{FileState, Outcome};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::cell::{Cell, RefCell};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const SERVER_PORT: u16 = 25_037;
/// The process of the gate that stands before anything is done, and of one that is started.
const EARLIER: u32 = 11;
const STARTED: u32 = 12;

fn wanted() -> GateStart {
    GateStart {
        program: PathBuf::from(r"C:\neutral\tools\actingcommand-adb-gate.exe"),
        program_sha256: "ab".repeat(32),
        port: DEFAULT_ADB_SERVER_PORT,
        server_port: SERVER_PORT,
        protected_adb: PathBuf::from(r"C:\neutral\tools\platform-tools\adb.exe"),
        protected_sha256: "cd".repeat(32),
    }
}

/// What a gate started with `start` answers as the process `process_id`.
fn status(start: &GateStart, process_id: u32) -> Status {
    Status {
        program: start.program.clone(),
        program_sha256: start.program_sha256.clone(),
        process_id,
        port: start.port,
        server_port: start.server_port,
        protected_adb: start.protected_adb.clone(),
        protected_sha256: start.protected_sha256.clone(),
        mode: Mode::Enforce,
        stand: Place::Held { process_id },
        server: Place::Held { process_id: 25 },
        closed: Closed::default(),
    }
}

/// Gates that answer what a test says and note each start.
struct FakeGates {
    there: Result<Status, Unanswered>,
    wanted: Result<GateStart, Trouble>,
    /// What answers once one was started, or the number the system refuses the start with.
    then: Result<Result<Status, Unanswered>, i32>,
    starts: Cell<u32>,
}

impl FakeGates {
    fn new(there: Result<Status, Unanswered>) -> Self {
        Self {
            there,
            wanted: Ok(wanted()),
            then: Ok(Ok(status(&wanted(), STARTED))),
            starts: Cell::new(0),
        }
    }
}

impl Gates for FakeGates {
    fn status(&self, port: u16) -> Result<Status, Unanswered> {
        assert_eq!(port, DEFAULT_ADB_SERVER_PORT);
        self.there.clone()
    }

    fn wanted(&self, server_port: u16) -> Result<GateStart, Trouble> {
        assert_eq!(server_port, SERVER_PORT);
        self.wanted.clone()
    }

    fn start(&self, gate: &GateStart) -> io::Result<u32> {
        assert_eq!(*gate, wanted());
        self.starts.set(self.starts.get() + 1);
        match self.then {
            Ok(_) => Ok(STARTED),
            Err(number) => Err(io::Error::from_raw_os_error(number)),
        }
    }

    fn status_once(&self, _gate: &GateStart) -> Result<Status, Unanswered> {
        self.then.clone().expect("a gate that was started")
    }
}

/// Each thing said: its code and what is in the way, where something is.
fn said(kept: &Kept) -> Vec<(String, Option<Value>)> {
    kept.said
        .iter()
        .map(|outcome| {
            (
                outcome.code().as_str().to_owned(),
                outcome.value("adb_gate_trouble").cloned(),
            )
        })
        .collect()
}

fn trouble(kind: AdbGateTrouble) -> (String, Option<Value>) {
    (
        AdbGateCode::AdbGateNotStanding.as_str().to_owned(),
        Some(json!(kind.as_str())),
    )
}

/// Gates nobody may touch.
struct Untouched;

impl Gates for Untouched {
    fn status(&self, _port: u16) -> Result<Status, Unanswered> {
        panic!("a gate was asked for");
    }

    fn wanted(&self, _server_port: u16) -> Result<GateStart, Trouble> {
        panic!("the installed files were read");
    }

    fn start(&self, _gate: &GateStart) -> io::Result<u32> {
        panic!("a gate was started");
    }

    fn status_once(&self, _gate: &GateStart) -> Result<Status, Unanswered> {
        panic!("a gate was waited for");
    }
}

// The default: while the adb server is on adb's own port nothing at all is done, asked or said.
#[test]
fn on_adbs_own_port_there_is_no_gate_and_nothing_is_touched() {
    for kept in [
        keep_with(&Untouched, 5037),
        look(PathBuf::from(r"C:\neutral"), 5037),
    ] {
        assert!(kept.status.is_none() && kept.said.is_empty(), "{kept:?}");
    }
}

// A gate is started where none answers, or none in time, and where the one that does is this
// installation's with another build, another adb or another port behind it; the gate that is as it
// should be is left alone, and so is another installation's.
#[test]
fn a_gate_is_started_where_none_answers_or_the_one_there_is_outdated() {
    let started = (AdbGateCode::AdbGateStarted.as_str().to_owned(), None);
    let but = |change: fn(&mut GateStart)| {
        let mut start = wanted();
        change(&mut start);
        Ok(status(&start, EARLIER))
    };
    for (there, starts, expected) in [
        (Err(Unanswered::Nobody), 1, vec![started.clone()]),
        (Err(Unanswered::Silent), 1, vec![started.clone()]),
        (Err(Unanswered::Garbled), 1, vec![started.clone()]),
        (but(|_| {}), 0, Vec::new()),
        (
            but(|start| start.program_sha256 = "ef".repeat(32)),
            1,
            vec![started.clone()],
        ),
        (
            but(|start| start.protected_sha256 = "ef".repeat(32)),
            1,
            vec![started.clone()],
        ),
        (but(|start| start.server_port = 25_038), 1, vec![started]),
        (
            but(|start| start.program = PathBuf::from(r"C:\another\tools\gate.exe")),
            0,
            vec![trouble(AdbGateTrouble::OtherInstallation)],
        ),
        (
            Err(Unanswered::Refused(5)),
            0,
            vec![trouble(AdbGateTrouble::ChannelRefused)],
        ),
    ] {
        let gates = FakeGates::new(there);
        let kept = keep_with(&gates, SERVER_PORT);
        assert_eq!(gates.starts.get(), starts, "{:?}", gates.there);
        assert_eq!(said(&kept), expected, "{:?}", gates.there);
        let stands = kept.status.map(|status| status.process_id);
        let expected = match (starts, &gates.there) {
            (1, _) => Some(STARTED),
            (_, there) => there.as_ref().ok().map(|status| status.process_id),
        };
        assert_eq!(stands, expected, "{:?}", gates.there);
    }
}

// What goes wrong is said with its own word and leaves whatever stands: files that are not as the
// Tools list them, a start the system refuses, a gate that does not answer, an earlier one that still
// stands, and what the gate itself says of its two ports.
#[test]
fn what_keeps_the_gate_from_standing_is_said() {
    let earlier = || {
        let mut start = wanted();
        start.program_sha256 = "ef".repeat(32);
        status(&start, EARLIER)
    };
    let unready = Trouble::of(AdbGateTrouble::GateUnready).with_state(FileState::Sha256Mismatch);

    let mut gates = FakeGates::new(Ok(earlier()));
    gates.wanted = Err(unready);
    let kept = keep_with(&gates, SERVER_PORT);
    assert_eq!(gates.starts.get(), 0);
    assert_eq!(said(&kept), [trouble(AdbGateTrouble::GateUnready)]);
    assert_eq!(kept.said[0].value("state"), Some(&json!("sha256_mismatch")));
    assert_eq!(kept.status, Some(earlier()));

    let mut gates = FakeGates::new(Err(Unanswered::Nobody));
    gates.then = Err(5);
    let kept = keep_with(&gates, SERVER_PORT);
    assert_eq!(said(&kept), [trouble(AdbGateTrouble::StartRefused)]);
    assert_eq!(kept.said[0].value("os_error"), Some(&json!(5)));

    let mut gates = FakeGates::new(Err(Unanswered::Nobody));
    gates.then = Ok(Err(Unanswered::Nobody));
    let kept = keep_with(&gates, SERVER_PORT);
    assert_eq!(said(&kept), [trouble(AdbGateTrouble::Silent)]);
    assert!(kept.status.is_none());

    let mut gates = FakeGates::new(Ok(earlier()));
    gates.then = Ok(Ok(earlier()));
    let kept = keep_with(&gates, SERVER_PORT);
    assert_eq!(said(&kept), [trouble(AdbGateTrouble::NotReplaced)]);
    assert_eq!(kept.status, Some(earlier()));

    let mut troubled = status(&wanted(), EARLIER);
    troubled.stand = Place::Trouble(
        Trouble::of(AdbGateTrouble::PortOtherProgram)
            .with_process(7)
            .with_program(Path::new(r"C:\neutral\other.exe")),
    );
    troubled.server = Place::Trouble(Trouble::of(AdbGateTrouble::ServerNotStarted));
    let kept = keep_with(&FakeGates::new(Ok(troubled)), SERVER_PORT);
    assert_eq!(
        said(&kept),
        [
            trouble(AdbGateTrouble::PortOtherProgram),
            (
                AdbGateCode::AdbGateServerUnready.as_str().to_owned(),
                Some(json!("server_not_started")),
            ),
        ]
    );
    assert_eq!(kept.said[0].value("pid"), Some(&json!(7)));
    assert_eq!(
        kept.said[0].value("program"),
        Some(&json!(r"C:\neutral\other.exe"))
    );

    // Two starters at once: the gate that answers is the other one's, and nothing is said of a start.
    let mut gates = FakeGates::new(Err(Unanswered::Nobody));
    gates.then = Ok(Ok(status(&wanted(), 13)));
    assert!(keep_with(&gates, SERVER_PORT).said.is_empty());
}

// An installation's gate is started with the gate and the adb its Tools list, with the bytes they
// list; while either is gone, changed or not listed, there is no start, and which file it is and what
// is wrong with it is said.
#[test]
fn a_start_goes_by_the_files_the_installed_tools_list() {
    let root = tempfile::tempdir().expect("an install root");
    let tools = root.path().join("tools");
    fs::create_dir_all(tools.join("platform-tools")).expect("the tools");
    let sha256 = |bytes: &[u8]| format!("{:x}", Sha256::digest(bytes));
    let written = RefCell::new(Vec::new());
    let write = |name: &str, bytes: &[u8]| {
        fs::write(tools.join(name), bytes).expect("a tool");
        written.borrow_mut().push(json!({
            "path": name, "size_bytes": bytes.len(), "sha256": sha256(bytes),
        }));
        fs::write(
            tools.join("BUILD-MANIFEST.json"),
            json!({ "files": *written.borrow() }).to_string(),
        )
        .expect("the manifest");
    };
    let unready = |kind: AdbGateTrouble, state: FileState| {
        let trouble = GateStart::of(root.path(), SERVER_PORT).expect_err("no start");
        assert_eq!((trouble.kind, trouble.state), (kind, Some(state)));
        assert!(
            trouble
                .program
                .is_some_and(|program| program.starts_with(&tools))
        );
    };
    unready(AdbGateTrouble::GateUnready, FileState::Missing);
    write("actingcommand-adb-gate.exe", b"the gate");
    unready(AdbGateTrouble::AdbUnready, FileState::Missing);
    write("platform-tools/adb.exe", b"the adb");
    assert_eq!(
        GateStart::of(root.path(), SERVER_PORT),
        Ok(GateStart {
            program: tools.join("actingcommand-adb-gate.exe"),
            program_sha256: sha256(b"the gate"),
            port: 5037,
            server_port: SERVER_PORT,
            protected_adb: tools.join("platform-tools").join("adb.exe"),
            protected_sha256: sha256(b"the adb"),
        })
    );
    // The same file by the system's own spelling of its path is the same place.
    let start = GateStart::of(root.path(), SERVER_PORT).expect("a start");
    let mut answered = status(&start, EARLIER);
    answered.program = fs::canonicalize(&start.program).expect("the gate's file");
    assert!(start.is(&answered));

    fs::write(tools.join("platform-tools").join("adb.exe"), b"another").expect("another adb");
    unready(AdbGateTrouble::AdbUnready, FileState::Sha256Mismatch);
}

/// What an outcome is made of here; kept to the words the catalog lists for its code.
#[test]
fn a_gate_that_was_started_is_named_by_its_process_and_its_file() {
    let kept = keep_with(&FakeGates::new(Err(Unanswered::Nobody)), SERVER_PORT);
    let started: &Outcome = &kept.said[0];
    assert!(started.is(AdbGateCode::AdbGateStarted));
    assert_eq!(started.value("pid"), Some(&json!(STARTED)));
    assert_eq!(
        started.value("program"),
        Some(&json!(wanted().program.display().to_string()))
    );
}
