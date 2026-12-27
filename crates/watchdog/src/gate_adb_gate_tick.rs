// SPDX-License-Identifier: AGPL-3.0-only

// Since 0.12.196 (contracts/runtime-watchdog.md, "The adb gate"): what a tick does of the adb gate, on
// the tick's seams (`start::TickSeams`): nothing at all while the adb server is on adb's own port;
// on a port of its own the gate first, with the file's rules, then the Runtime, whatever became of the
// gate; while a Runtime runs only a question. The fake machine notes what it was asked for, in order; no gate and no adb is
// started, and the one Runtime that runs is a host without instances in this process.

use super::decide::LiveOwner;
use super::gate_382_a4::install_root;
use super::observe::{self, HostProbe};
use super::start::{Attempt, StartedProcess, StartedState, Target, TickSeams};
use super::{Report, log, run_once_with};
use crate::no_instance_runtime::{NoInstances, TEST_SALT};
use actingcommand_adb_gate_link::{
    AdbGateCode, AdbGateTrouble, AllowedProgram, Closed, ClosedServer, Kept, Mode, Place, Rules,
    Status, Trouble,
};
use actingcommand_contract::outcome::{Detail, Outcome};
use actingcommand_runtime_config::adb_gate::AdbGateConfig;
use actingcommand_runtime_host::{RuntimeHost, RuntimeHostConfig};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::cell::{Cell, RefCell};
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tempfile::TempDir;

// The tick's wall clock when it begins, as `gate_382_a4` has it.
const T0: u64 = 1_800_000_000_000;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Asked {
    // The gate is looked after: one is started where none stands, and it is told its rules.
    Gate(PathBuf, AdbGateConfig),
    // How the gate stands, and nothing else.
    Look(PathBuf, u16),
    Runtime,
}

// A machine on which the Runtime crashed and answers at once when it is started, and whose gate
// becomes what a test says.
struct Machine {
    kept: Kept,
    asked: RefCell<Vec<Asked>>,
    elapsed: Cell<Duration>,
}

impl Machine {
    fn new(kept: Kept) -> Self {
        Self {
            kept,
            asked: RefCell::new(Vec::new()),
            elapsed: Cell::new(Duration::ZERO),
        }
    }
}

struct Runs;

impl StartedProcess for Runs {
    fn state(&mut self) -> Result<StartedState, Outcome> {
        Ok(StartedState::Running)
    }
}

impl TickSeams for Machine {
    fn now_unix_ms(&self) -> u64 {
        T0
    }

    fn monotonic(&self) -> Duration {
        self.elapsed.get()
    }

    fn pause(&self, interval: Duration) {
        self.elapsed.set(self.elapsed.get() + interval);
    }

    fn host_probe(&self, _root_plain: &Path) -> Result<HostProbe, Outcome> {
        Ok(HostProbe {
            processes: Vec::new(),
            boot_unix_ms: Some(T0 - 24 * 3_600_000),
        })
    }

    fn spawn(
        &self,
        _target: &Target<'_>,
        _entry: &Path,
        _log_file: File,
        _log: &Path,
        _from_task: bool,
    ) -> Result<(&'static str, Box<dyn StartedProcess>), Attempt> {
        self.asked.borrow_mut().push(Asked::Runtime);
        Ok(("breakaway", Box::new(Runs)))
    }

    fn answering_owner(&self, _state_root: &Path) -> Option<LiveOwner> {
        Some(LiveOwner {
            pid: 4242,
            owner_epoch: "epoch_started".to_owned(),
            started_at_unix_ms: T0 + 500,
        })
    }

    fn keep_adb_gate(&self, root_plain: &Path, gate: &AdbGateConfig) -> Kept {
        self.asked
            .borrow_mut()
            .push(Asked::Gate(root_plain.to_owned(), gate.clone()));
        self.kept.clone()
    }

    fn look_at_adb_gate(&self, root_plain: &Path, server_port: u16) -> Kept {
        self.asked
            .borrow_mut()
            .push(Asked::Look(root_plain.to_owned(), server_port));
        self.kept.clone()
    }
}

// `gate_382_a4`'s installation, whose configuration has this `adb_gate` section when one is given.
fn installation(base: &Path, adb_gate: Option<Value>) -> PathBuf {
    let root = install_root(base);
    let Some(section) = adb_gate else {
        return root;
    };
    let file = root
        .join("install")
        .join("generations")
        .join("1")
        .join("actingd.config.json");
    let read = |path: &Path| {
        serde_json::from_slice::<Value>(&fs::read(path).expect("a fixture file")).expect("JSON")
    };
    let mut config = read(&file);
    config["adb_gate"] = section;
    let bytes = serde_json::to_vec(&config).expect("the config JSON");
    fs::write(&file, &bytes).expect("write the config");
    let active = root.join("install").join("active.json");
    let mut selection = read(&active);
    selection["config"]["sha256"] = json!(format!("{:x}", Sha256::digest(&bytes)));
    fs::write(&active, selection.to_string()).expect("write the selection");
    root
}

fn line(report: &Report) -> Value {
    report.line(Detail::Full).expect("the report's line")
}

// The lines of the watchdog's log that are about the gate.
fn gate_lines(root: &Path) -> Vec<String> {
    fs::read_to_string(root.join("watchdog").join(log::LOG_FILE))
        .expect("the watchdog's log")
        .lines()
        .filter(|line| line.contains("adb_gate"))
        .map(str::to_owned)
        .collect()
}

// The default, without the section and with adb's own port named: no gate is asked for, and neither the
// report nor the log says a word of one; the Runtime is started as ever.
#[test]
fn on_adbs_own_port_a_tick_does_nothing_of_a_gate() {
    for section in [None, Some(json!({})), Some(json!({"server_port": 5037}))] {
        let base = TempDir::new().expect("tempdir");
        let root = installation(base.path(), section.clone());
        let machine = Machine::new(Kept::default());
        let report = run_once_with(&machine, &root, true);
        assert_eq!(
            report.outcome.code().as_str(),
            "watchdog_started_runtime",
            "{section:?}: {}",
            line(&report)
        );
        assert_eq!(*machine.asked.borrow(), [Asked::Runtime], "{section:?}");
        assert!(line(&report).get("adb_gate").is_none(), "{section:?}");
        assert_eq!(gate_lines(&root), Vec::<String>::new(), "{section:?}");
    }
}

// On a port of its own: the gate is looked after first, by the rules of the configuration file, then
// the Runtime is started, though the gate does not stand. What there was to say of the gate is in the log, each its own line, and in the
// report; the tick's decision and its count of starts are the Runtime's alone.
#[test]
fn on_a_port_of_its_own_the_gate_comes_first_and_its_trouble_stops_nothing() {
    let base = TempDir::new().expect("tempdir");
    let sha256 = "ab".repeat(32);
    let section = json!({
        "server_port": 25_037,
        "mode": "observe",
        "allow": [{"program": r"C:\apps\speaker.exe", "sha256": sha256}],
    });
    let root = installation(base.path(), Some(section));
    let in_the_way = Trouble::of(AdbGateTrouble::PortOtherProgram).with_process(7);
    let machine = Machine::new(Kept {
        status: None,
        said: vec![
            Outcome::new(AdbGateCode::AdbGateStarted)
                .pid(12_u32)
                .program(Path::new("gate.exe")),
            in_the_way.not_standing(),
        ],
    });

    let report = run_once_with(&machine, &root, true);

    let plain = observe::plain_path(&fs::canonicalize(&root).expect("the root"));
    let program = PathBuf::from(r"C:\apps\speaker.exe");
    let gate = AdbGateConfig {
        server_port: 25_037,
        rules: Rules {
            mode: Mode::Observe,
            allow: vec![AllowedProgram { program, sha256 }],
        },
    };
    assert_eq!(
        *machine.asked.borrow(),
        [Asked::Gate(plain, gate), Asked::Runtime]
    );
    let line = line(&report);
    assert_eq!(
        line["outcome"]["code"], "watchdog_started_runtime",
        "{line}"
    );
    let state = fs::read(root.join("watchdog").join("state.json")).expect("the state");
    let state = serde_json::from_slice::<Value>(&state).expect("JSON");
    assert_eq!(state["starts"].as_array().map(Vec::len), Some(1), "{state}");
    assert_eq!(line["adb_gate"]["server_port"], 25_037, "{line}");
    let said = line["adb_gate"]["said"].as_array().expect("what was said");
    assert_eq!(said.len(), 2, "{line}");
    assert_eq!(said[1]["values"]["pid"], 7, "{line}");
    let logged = gate_lines(&root);
    assert_eq!(logged.len(), 2, "{logged:?}");
    assert!(
        logged[0].contains(" INFO adb_gate_started pid=12 "),
        "{logged:?}"
    );
    assert!(
        logged[1].contains(" WARN adb_gate_not_standing adb_gate_trouble=port_other_program pid=7"),
        "{logged:?}"
    );
}

// The configuration names a port of the server's own, and a Runtime runs that was started before it
// did: that Runtime's adb server is still on adb's own port, where a gate would end it. So the tick asks
// how the gate stands and starts none, whether the Runtime answers or only holds its owner lock, and
// what it hears is in the log all the same.
#[test]
fn while_a_runtime_runs_a_tick_asks_for_the_gate_and_starts_none() {
    for (answers, decided) in [
        (true, "watchdog_alive"),
        (false, "watchdog_owner_lock_held"),
    ] {
        let base = TempDir::new().expect("tempdir");
        let root = installation(base.path(), Some(json!({"server_port": 25_037})));
        let state = root.join("state");
        let journal = state.join("owner.lock");
        let (mut runtime, mut silent) = (None, None);
        if answers {
            // A Runtime of its own begins without the crashed owner of the fixture.
            fs::remove_file(&journal).expect("no owner before it");
            let config = RuntimeHostConfig::new(state, TEST_SALT);
            runtime = Some(RuntimeHost::start(config, Arc::new(NoInstances)).expect("a Runtime"));
        } else {
            let owner = File::options()
                .read(true)
                .write(true)
                .open(&journal)
                .expect("the owner journal");
            owner.try_lock().expect("the owner lock");
            silent = Some(owner);
        }
        let absent = Trouble::of(AdbGateTrouble::Absent).not_standing();
        let machine = Machine::new(Kept {
            status: None,
            said: vec![absent],
        });

        let report = run_once_with(&machine, &root, true);
        if let Some(runtime) = runtime {
            runtime.close().expect("the Runtime closes");
        }
        drop(silent);

        let line = line(&report);
        assert_eq!(line["outcome"]["code"], decided, "{line}");
        let plain = observe::plain_path(&fs::canonicalize(&root).expect("the root"));
        assert_eq!(*machine.asked.borrow(), [Asked::Look(plain, 25_037)]);
        let logged = gate_lines(&root);
        assert_eq!(logged.len(), 1, "{logged:?}");
        assert!(
            logged[0].contains(" WARN adb_gate_not_standing adb_gate_trouble=absent"),
            "{logged:?}"
        );
    }
}

// An adb server the gate ended, here on another port than adb's own, is one line of the log with that port,
// however long the gate goes on saying so, and the next one it ends is another.
#[test]
fn an_adb_server_the_gate_ended_is_in_the_log_once() {
    let base = TempDir::new().expect("tempdir");
    let root = installation(base.path(), Some(json!({"server_port": 25_037})));
    let ended_at = |at_ms| Status {
        program: PathBuf::from("gate.exe"),
        program_sha256: String::new(),
        process_id: 12,
        port: 5037,
        server_port: 25_037,
        protected_adb: PathBuf::from("adb.exe"),
        protected_sha256: String::new(),
        began_ms: 1,
        mode: Mode::Enforce,
        allow: Vec::new(),
        stand: Place::Held { process_id: 12 },
        server: Place::Held { process_id: 25 },
        server_started: true,
        closed: Closed {
            count: at_ms,
            last: Some(ClosedServer {
                process_id: 9,
                program: PathBuf::from("other.exe"),
                sha256: None,
                port: 5038,
                at_ms,
            }),
        },
        left_servers: Vec::new(),
        protected_elsewhere: Vec::new(),
    };
    for (at_ms, lines) in [(1, 1), (1, 1), (2, 2)] {
        let machine = Machine::new(Kept {
            status: Some(ended_at(at_ms)),
            said: Vec::new(),
        });
        run_once_with(&machine, &root, true);
        let logged = gate_lines(&root);
        assert_eq!(logged.len(), lines, "{at_ms}: {logged:?}");
        let last = &logged[lines - 1];
        assert!(last.contains(" WARN adb_gate_server_closed "), "{last}");
        assert!(last.contains(" pid=9 program=other.exe"), "{last}");
        assert!(last.contains(" adb_port=5038"), "{last}");
    }
}
