// SPDX-License-Identifier: AGPL-3.0-only

// Since 0.12.196 (contracts/runtime-config.md, "The adb gate"): when a gate is started and when it is
// left alone, on gates of the test's own, whose gate is told anything, and what an installation's gate is
// started with, from a temporary install root. No pipe is opened and nothing is started: the one program
// that is to be is not there.

use crate::codes::{AdbGateCode, AdbGateTrouble};
use crate::keep::{Gates, Kept, RulesFor, ask_own, keep_with, look};
use crate::pipe::Unanswered;
use crate::start::GateStart;
use crate::words::{Answer, Ask, Closed, Loan, Place, Status, Trouble};
use actingcommand_contract::adb_child::DEFAULT_ADB_SERVER_PORT;
use actingcommand_contract::outcome::{FileState, Outcome};
use actingcommand_runtime_config::adb_gate::{AllowedProgram, Mode, Rules};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::cell::{Cell, RefCell};
use std::fs;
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

/// The rules every gate here is started with.
fn rules() -> Rules {
    Rules {
        mode: Mode::Observe,
        check_device_registration: false,
        allow: vec![AllowedProgram {
            program: PathBuf::from(r"C:\neutral apps\speaker.exe"),
            sha256: "12".repeat(32),
        }],
    }
}

/// [`keep_with`] while a Runtime runs, which tells the gate that stands its rules itself.
fn kept(gates: &dyn Gates) -> Kept {
    keep_with(gates, SERVER_PORT, &rules(), RulesFor::AStart)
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
        began_ms: 1,
        mode: Mode::Enforce,
        check_device_registration: true,
        allow: Vec::new(),
        stand: Place::Held { process_id },
        server: Place::Held { process_id: 25 },
        server_started: true,
        closed: Closed::default(),
        left_servers: Vec::new(),
        protected_elsewhere: Vec::new(),
    }
}

/// Gates that answer what a test says and note each start.
struct FakeGates {
    there: Result<Status, Unanswered>,
    wanted: Result<GateStart, Trouble>,
    /// What answers once one was started, or what the start says that did not come about.
    then: Result<Result<Status, Unanswered>, Outcome>,
    starts: Cell<u32>,
    /// The rules the gate that stands was told, and whether it answers then.
    told: RefCell<Vec<Rules>>,
    deaf: bool,
}

impl FakeGates {
    fn new(there: Result<Status, Unanswered>) -> Self {
        Self {
            there,
            wanted: Ok(wanted()),
            then: Ok(Ok(status(&wanted(), STARTED))),
            starts: Cell::new(0),
            told: RefCell::default(),
            deaf: false,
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

    fn tell(&self, rules: &Rules) -> Result<Status, Unanswered> {
        self.told.borrow_mut().push(rules.clone());
        if self.deaf {
            return Err(Unanswered::Silent);
        }
        self.there.clone().map(|status| Status {
            mode: rules.mode,
            check_device_registration: rules.check_device_registration,
            allow: rules.allow.clone(),
            ..status
        })
    }

    fn start(&self, gate: &GateStart, with: &Rules) -> Result<u32, Outcome> {
        assert_eq!(*gate, wanted());
        assert_eq!(*with, rules());
        self.starts.set(self.starts.get() + 1);
        self.then.clone().map(|_| STARTED)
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

    fn start(&self, _gate: &GateStart, _rules: &Rules) -> Result<u32, Outcome> {
        panic!("a gate was started");
    }

    fn tell(&self, _rules: &Rules) -> Result<Status, Unanswered> {
        panic!("a gate was told something");
    }

    fn status_once(&self, _gate: &GateStart) -> Result<Status, Unanswered> {
        panic!("a gate was waited for");
    }
}

// The default: while the adb server is on adb's own port nothing at all is done, asked or said.
#[test]
fn on_adbs_own_port_there_is_no_gate_and_nothing_is_touched() {
    for kept in [
        keep_with(&Untouched, 5037, &rules(), RulesFor::WhoeverStands),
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
        let kept = kept(&gates);
        assert_eq!(gates.starts.get(), starts, "{:?}", gates.there);
        assert!(gates.told.borrow().is_empty(), "{:?}", gates.there);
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
    let unlisted = kept(&gates);
    assert_eq!(gates.starts.get(), 0);
    assert_eq!(said(&unlisted), [trouble(AdbGateTrouble::GateUnready)]);
    assert_eq!(
        unlisted.said[0].value("state"),
        Some(&json!("sha256_mismatch"))
    );
    assert_eq!(unlisted.status, Some(earlier()));

    // Which way did not start one, and why, is said as the start says it.
    let refusal = Trouble::of(AdbGateTrouble::WmiStartRefused)
        .not_standing()
        .return_value(2);
    let mut gates = FakeGates::new(Ok(earlier()));
    gates.then = Err(refusal.clone());
    let refused = kept(&gates);
    assert_eq!(refused.said, [refusal]);
    assert_eq!(refused.status, Some(earlier()));

    let mut gates = FakeGates::new(Err(Unanswered::Nobody));
    gates.then = Ok(Err(Unanswered::Nobody));
    let silent = kept(&gates);
    assert_eq!(said(&silent), [trouble(AdbGateTrouble::Silent)]);
    assert!(silent.status.is_none());

    let mut gates = FakeGates::new(Ok(earlier()));
    gates.then = Ok(Ok(earlier()));
    let stays = kept(&gates);
    assert_eq!(said(&stays), [trouble(AdbGateTrouble::NotReplaced)]);
    assert_eq!(stays.status, Some(earlier()));

    let mut troubled = status(&wanted(), EARLIER);
    troubled.stand = Place::Trouble(
        Trouble::of(AdbGateTrouble::PortOtherProgram)
            .with_process(7)
            .with_program(Path::new(r"C:\neutral\other.exe")),
    );
    troubled.server = Place::Trouble(Trouble::of(AdbGateTrouble::ServerNotStarted));
    let troubled = kept(&FakeGates::new(Ok(troubled)));
    assert_eq!(
        said(&troubled),
        [
            trouble(AdbGateTrouble::PortOtherProgram),
            (
                AdbGateCode::AdbGateServerUnready.as_str().to_owned(),
                Some(json!("server_not_started")),
            ),
        ]
    );
    assert_eq!(troubled.said[0].value("pid"), Some(&json!(7)));
    assert_eq!(
        troubled.said[0].value("program"),
        Some(&json!(r"C:\neutral\other.exe"))
    );

    // Two starters at once: the gate that answers is the other one's, and nothing is said of a start.
    let mut gates = FakeGates::new(Err(Unanswered::Nobody));
    gates.then = Ok(Ok(status(&wanted(), 13)));
    assert!(kept(&gates).said.is_empty());
}

// While no Runtime runs the gate that stands judges by the configuration file: it is told the file's
// rules where it goes by others, once, and is left alone where it goes by them already; one that does
// not take them is said, and stands on. Whatever the rules, they make no gate an outdated one. A gate
// that is started is given them as its options, and another installation's is told nothing.
#[test]
fn while_no_runtime_runs_the_gate_that_stands_is_told_the_files_rules() {
    let by_the_file =
        |gates: &FakeGates| keep_with(gates, SERVER_PORT, &rules(), RulesFor::WhoeverStands);
    let gates = FakeGates::new(Ok(status(&wanted(), EARLIER)));
    let told = by_the_file(&gates);
    assert_eq!(told.status.map(|status| status.rules()), Some(rules()));
    assert!(told.said.is_empty());
    assert_eq!(*gates.told.borrow(), [rules()]);
    assert_eq!(gates.starts.get(), 0);

    let mut goes_by_them = status(&wanted(), EARLIER);
    goes_by_them.mode = rules().mode;
    goes_by_them.allow = rules().allow;
    let gates = FakeGates::new(Ok(goes_by_them.clone()));
    assert_eq!(
        by_the_file(&gates).status.map(|status| status.rules()),
        Some(rules())
    );
    assert_eq!(*gates.told.borrow(), [rules()]);
    goes_by_them.check_device_registration = rules().check_device_registration;
    let gates = FakeGates::new(Ok(goes_by_them.clone()));
    assert_eq!(by_the_file(&gates).status, Some(goes_by_them));
    assert!(gates.told.borrow().is_empty());

    let mut deaf = FakeGates::new(Ok(status(&wanted(), EARLIER)));
    deaf.deaf = true;
    let stands = by_the_file(&deaf);
    assert_eq!(said(&stands), [trouble(AdbGateTrouble::Silent)]);
    assert_eq!(stands.status, Some(status(&wanted(), EARLIER)));

    let mut another = wanted();
    another.program = PathBuf::from(r"C:\another\tools\gate.exe");
    let gates = FakeGates::new(Ok(status(&another, EARLIER)));
    assert_eq!(
        said(&by_the_file(&gates)),
        [trouble(AdbGateTrouble::OtherInstallation)]
    );
    assert!(gates.told.borrow().is_empty());

    let arguments = wanted().arguments(&rules());
    let from_the_mode = &arguments[arguments.len() - 6..];
    let listed = format!(r"{}=C:\neutral apps\speaker.exe", "12".repeat(32));
    assert_eq!(
        from_the_mode,
        [
            "--mode",
            "observe",
            "--check-device-registration",
            "false",
            "--allow",
            listed.as_str()
        ]
    );
}

/// The answer to `ask`, for the gate started from `own`, of a gate that answers `there` when it is asked
/// which one it is and that it is busy to all else, and what that gate heard.
fn asked(
    own: &Path,
    ask: Ask,
    there: Result<Answer, Unanswered>,
) -> (Result<Answer, Trouble>, Vec<Ask>) {
    let mut heard = Vec::new();
    let answered = ask_own(own, ask, |ask| {
        heard.push(ask.clone());
        if ask == Ask::Status {
            there.clone()
        } else {
            Ok(Answer::Busy)
        }
    });
    (answered, heard)
}

// What the Runtime's host asks and tells goes to the gate of its own installation alone. Another
// installation's on the port is asked which one it is and nothing more, whatever was to be asked or told,
// and is said by its process and its file; so is the trouble where nobody answers which gate it is. The
// installation's own, by whatever spelling of its place, is told and asked, and its answer is given.
#[test]
fn what_the_host_says_reaches_no_other_installations_gate() {
    let own = wanted().program;
    let mut another = status(&wanted(), EARLIER);
    another.program = PathBuf::from(r"C:\another\tools\actingcommand-adb-gate.exe");
    let mut ours = status(&wanted(), STARTED);
    let mut older = json!(ours);
    assert_eq!(
        older
            .as_object_mut()
            .expect("status")
            .remove("check_device_registration"),
        Some(json!(true))
    );
    let older = serde_json::from_value::<Status>(older).expect("an earlier gate");
    assert_eq!(older, ours);
    ours.program = PathBuf::from(r"c:\NEUTRAL\tools\actingcommand-adb-gate.exe");
    let asks = [
        Ask::Status,
        Ask::JudgeBy { rules: rules() },
        Ask::Counts,
        Ask::Recorded { news: 1, lost: 0 },
        Ask::Lend {
            loan: Loan {
                job: 3,
                device: Some("SERIAL01".to_owned()),
            },
        },
    ];
    for ask in asks {
        let there = Ok(Answer::Status(Box::new(another.clone())));
        let (answered, heard) = asked(&own, ask.clone(), there);
        let theirs = Trouble::of(AdbGateTrouble::OtherInstallation)
            .with_process(EARLIER)
            .with_program(&another.program);
        assert_eq!(answered, Err(theirs), "{ask:?}");
        assert_eq!(heard, [Ask::Status], "{ask:?}");

        for (there, kind) in [
            (Err(Unanswered::Nobody), AdbGateTrouble::Absent),
            (Err(Unanswered::Silent), AdbGateTrouble::Silent),
            (Err(Unanswered::Refused(5)), AdbGateTrouble::ChannelRefused),
            (Ok(Answer::NotUnderstood), AdbGateTrouble::Silent),
        ] {
            let (answered, heard) = asked(&own, ask.clone(), there);
            assert_eq!(answered.map_err(|trouble| trouble.kind), Err(kind));
            assert_eq!(heard, [Ask::Status], "{ask:?}");
        }

        let it_is = Answer::Status(Box::new(ours.clone()));
        let (answered, heard) = asked(&own, ask.clone(), Ok(it_is.clone()));
        if ask == Ask::Status {
            assert_eq!(answered, Ok(it_is));
            assert_eq!(heard, [Ask::Status]);
        } else {
            assert_eq!(answered, Ok(Answer::Busy), "{ask:?}");
            assert_eq!(heard, [Ask::Status, ask]);
        }
    }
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

// Since 0.12.200: a start that fails for anything else than a job that lets no process leave it is not
// asked of WMI: a program that is not there is the system's own refusal, with its number, and a log that
// cannot be opened comes before either way. What WMI says is `wmi`'s, and a start from such a job is in
// `apps/adb-gate/tests/post.rs`.
#[test]
fn only_a_job_that_lets_nobody_leave_has_wmi_asked() {
    let root = tempfile::tempdir().expect("an install root");
    let mut gate = wanted();
    gate.program = root.path().join("no gate.exe");
    let why = |outcome: Outcome, key: &str| outcome.value(key).cloned();

    let missing = || gate.start(root.path(), &rules()).expect_err("no program");
    assert_eq!(
        why(missing(), "adb_gate_trouble"),
        Some(json!("start_refused"))
    );
    assert_eq!(why(missing(), "os_error"), Some(json!(2)));

    let watchdog = root.path().join("watchdog");
    assert!(watchdog.join("adb-gate.log").is_file());
    fs::remove_dir_all(&watchdog).expect("the log's folder is gone");
    fs::write(&watchdog, "no folder").expect("a file in its place");
    assert_eq!(
        why(missing(), "adb_gate_trouble"),
        Some(json!("log_refused"))
    );
}

/// What an outcome is made of here; kept to the words the catalog lists for its code.
#[test]
fn a_gate_that_was_started_is_named_by_its_process_and_its_file() {
    let kept = kept(&FakeGates::new(Err(Unanswered::Nobody)));
    let started: &Outcome = &kept.said[0];
    assert!(started.is(AdbGateCode::AdbGateStarted));
    assert_eq!(started.value("pid"), Some(&json!(STARTED)));
    assert_eq!(
        started.value("program"),
        Some(&json!(wanted().program.display().to_string()))
    );
}
