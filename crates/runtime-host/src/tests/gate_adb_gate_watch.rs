// SPDX-License-Identifier: AGPL-3.0-only

// Since 0.12.197 (contracts/runtime-config.md, "What the Runtime records of the gate"): the host's watch
// of the adb gate the Runtime keeps, on a gate of the test's own that answers over no channel. Its ticks
// are the test's, on a clock the test moves; one test lets the watch run on its own thread. No gate, no
// pipe and no adb is touched.

use super::gate_369_s6c::{instance_scope, pause};
use super::*;
use actingcommand_adb_gate_link::{
    AdbGateRefusal, AdbGateTrouble, AllowedProgram, Answer, Ask, AskedDevice, Closed,
    ClosedProgram, ClosedServer, Counted, Counts, DeviceOwnership, DeviceQueries, HeldLoan,
    KeptGate, LeftServer, Loan, Mode, News, Place, ProtectedServer, Refused, Rules, Status,
    Trouble,
};
use actingcommand_contract::adb_request::AdbRequestClass;
use actingcommand_contract::external_adb::AdbRefusal;
use actingcommand_contract::outcome::{Category, Outcome};
use actingcommand_contract::{
    ConfigParameter, ConfigParameterSource, ConfigSettingChange, EmulatorRunningState, FactScalar,
    PublicEventPayload, RuntimeConfigManifest, RuntimeLifecyclePhase, RuntimePayload,
};
use serde_json::{Value, json};
use std::sync::Mutex;

/// One row of the fact.
type Row = BTreeMap<String, FactScalar>;

/// The bound of the positive waits here; it only ends a broken run.
const GATE_WAIT: Duration = Duration::from_secs(60);
const LOOK_MS: u64 = 10_000;
const HOUR_MS: u64 = 3_600_000;
const SPEAKER: &str = "C:/apps/speaker.exe";
const OTHER_KEY: &str = "frame_retention_evidence_max_age_days";

/// What the test's gate says of itself, and what it was told.
struct Said {
    status: Status,
    rows: Vec<Counted>,
    rest: Option<Counted>,
    news: Vec<News>,
    news_lost: u64,
    closed: Vec<ClosedProgram>,
    /// Why it does not answer.
    trouble: Option<AdbGateTrouble>,
    told: Vec<Rules>,
    asked: usize,
}

/// The loans the gate goes by now, and which gate it is: one that was started anew knows none.
#[derive(Default)]
struct Loans {
    gate: u32,
    lent: Vec<Loan>,
}

/// A loan on the line it was told on.
struct Told {
    loan: Loan,
    gate: u32,
    loans: Arc<Mutex<Loans>>,
}

impl HeldLoan for Told {
    fn stands(&mut self) -> bool {
        self.loans.lock().expect("the loans").gate == self.gate
    }
}

impl Drop for Told {
    fn drop(&mut self) {
        let mut loans = self.loans.lock().expect("the loans");
        if loans.gate == self.gate {
            loans.lent.retain(|loan| *loan != self.loan);
        }
    }
}

struct FakeGate {
    said: Mutex<Said>,
    loans: Arc<Mutex<Loans>>,
    devices: Mutex<VecDeque<Questions>>,
    /// Where each question is told.
    heard: Option<mpsc::Sender<()>>,
}

/// One gate's questions. Dropping the sender ends that gate's line.
struct Questions {
    asked: mpsc::Receiver<AskedDevice>,
    answers: mpsc::Sender<DeviceOwnership>,
}

impl DeviceQueries for Questions {
    fn next(&mut self, _until: Instant) -> Result<Option<AskedDevice>, Trouble> {
        self.asked
            .recv_timeout(GATE_WAIT)
            .map(Some)
            .map_err(|_| Trouble::of(AdbGateTrouble::Silent))
    }

    fn answer(&mut self, ownership: DeviceOwnership) -> Result<(), Trouble> {
        self.answers
            .send(ownership)
            .map_err(|_| Trouble::of(AdbGateTrouble::Silent))
    }
}

impl FakeGate {
    /// A gate that has its port and its server and goes by the rules of a file that names none.
    fn new() -> Self {
        Self {
            said: Mutex::new(Said {
                status: Status {
                    program: PathBuf::from("C:/ours/tools/gate.exe"),
                    program_sha256: "ab".repeat(32),
                    process_id: 12,
                    port: 5037,
                    server_port: 25_037,
                    protected_adb: PathBuf::from("C:/ours/tools/platform-tools/adb.exe"),
                    protected_sha256: "cd".repeat(32),
                    began_ms: 1_000,
                    mode: Mode::Enforce,
                    allow: Vec::new(),
                    check_device_registration: true,
                    stand: Place::Held { process_id: 12 },
                    server: Place::Held { process_id: 25 },
                    server_started: true,
                    closed: Closed::default(),
                    left_servers: Vec::new(),
                    protected_elsewhere: Vec::new(),
                },
                rows: Vec::new(),
                rest: None,
                news: Vec::new(),
                news_lost: 0,
                closed: Vec::new(),
                trouble: None,
                told: Vec::new(),
                asked: 0,
            }),
            loans: Arc::default(),
            devices: Mutex::default(),
            heard: None,
        }
    }

    fn said(&self) -> std::sync::MutexGuard<'_, Said> {
        self.said.lock().expect("the gate")
    }

    /// The loans the gate goes by now.
    fn lent(&self) -> Vec<Loan> {
        self.loans.lock().expect("the loans").lent.clone()
    }

    /// Another gate stands in place of this one from now on.
    fn started_anew(&self) {
        let mut loans = self.loans.lock().expect("the loans");
        loans.gate += 1;
        loans.lent.clear();
    }
}

impl KeptGate for FakeGate {
    fn ask(&self, ask: Ask) -> Result<Answer, Trouble> {
        if let Some(heard) = &self.heard {
            // The test ends once it heard one.
            let _ = heard.send(());
        }
        let mut said = self.said();
        said.asked += 1;
        if let Some(trouble) = said.trouble {
            return Err(Trouble::of(trouble));
        }
        match ask {
            Ask::Counts => {
                return Ok(Answer::Counts(Box::new(Counts {
                    rows: said.rows.clone(),
                    rest: said.rest.clone(),
                    news: said.news.clone(),
                    news_lost: said.news_lost,
                    closed: said.closed.clone(),
                })));
            }
            Ask::JudgeBy { rules } => {
                said.status.mode = rules.mode;
                said.status.allow.clone_from(&rules.allow);
                said.status.check_device_registration = rules.check_device_registration;
                said.told.push(rules);
            }
            Ask::Recorded { news, lost } => {
                let news = usize::try_from(news).expect("a count");
                said.news.drain(..news);
                said.news_lost -= lost;
            }
            Ask::Status => {}
            other => panic!("the Runtime asks no gate {other:?}"),
        }
        Ok(Answer::Status(Box::new(said.status.clone())))
    }

    fn lend(&self, loan: &Loan) -> Result<Box<dyn HeldLoan>, Trouble> {
        if let Some(trouble) = self.said().trouble {
            return Err(Trouble::of(trouble));
        }
        let mut loans = self.loans.lock().expect("the loans");
        loans.lent.push(loan.clone());
        Ok(Box::new(Told {
            loan: loan.clone(),
            gate: loans.gate,
            loans: Arc::clone(&self.loans),
        }))
    }

    fn device_queries(&self) -> Result<Box<dyn DeviceQueries>, Trouble> {
        let line = self
            .devices
            .lock()
            .expect("questions")
            .pop_front()
            .ok_or_else(|| Trouble::of(AdbGateTrouble::Absent))?;
        Ok(Box::new(line))
    }
}

/// The warnings of the gate the daemon's log takes.
#[derive(Default)]
struct DaemonLog(Mutex<Vec<String>>);

impl RuntimeDaemonReporter for DaemonLog {
    fn fatal_latched(&self, outcome: &Outcome) {
        panic!("the Runtime stopped: {outcome:?}");
    }

    fn step_skipped(&self, _outcome: &Outcome) {}

    fn warning_recorded(&self, outcome: &Outcome) {
        let code = outcome.code().as_str();
        if code.starts_with("adb_gate_") {
            self.0.lock().expect("the log").push(code.to_owned());
        }
    }
}

/// A Runtime whose adb server is on a port of its own, or on adb's own without a gate.
struct Runs {
    host: RuntimeHost,
    instance: InstanceId,
    state: Arc<FakeState>,
    clock: Arc<ManualRuntimeClock>,
    log: Arc<DaemonLog>,
}

fn started(
    root: &TempDir,
    gate: Option<Arc<FakeGate>>,
    instance: InstanceId,
    clock: Arc<ManualRuntimeClock>,
) -> Runs {
    let state = Arc::new(FakeState::default());
    let provider = FakeProvider::one("node.a", instance, Arc::clone(&state));
    started_with(root, gate, (instance, state, provider), clock)
}

/// The same with the instances of `provider`, "node.a" among them as `instance` with the device of `state`.
fn started_with(
    root: &TempDir,
    gate: Option<Arc<FakeGate>>,
    (instance, state, provider): (InstanceId, Arc<FakeState>, FakeProvider),
    clock: Arc<ManualRuntimeClock>,
) -> Runs {
    let port = if gate.is_some() { 25_037 } else { 5037 };
    let mut parameters = [
        ("adb_gate.server_port", FactScalar::Integer(port)),
        ("adb_gate.mode", FactScalar::String("enforce".to_owned())),
        ("adb_gate.allow", FactScalar::String("[]".to_owned())),
        (
            "adb_gate.check_device_registration",
            FactScalar::Boolean(true),
        ),
        (OTHER_KEY, FactScalar::Integer(15)),
    ]
    .into_iter()
    .map(|(key, value)| ConfigParameter {
        key: key.to_owned(),
        value,
        source: ConfigParameterSource::Default,
        settable: false,
    })
    .collect::<Vec<_>>();
    actingcommand_runtime_config::annotate_settable(&mut parameters)
        .expect("the keys are in the key table");
    let log = Arc::new(DaemonLog::default());
    let mut host = config(root)
        .with_runtime_clock(clock.clone())
        .with_daemon_reporter(log.clone())
        .with_config_manifest(RuntimeConfigManifest {
            subsystems: Vec::new(),
            parameters,
        });
    if let Some(gate) = gate {
        host = host.with_adb_gate(gate);
    }
    let host = RuntimeHost::start(host, Arc::new(provider)).expect("a Runtime");
    Runs {
        host,
        instance,
        state,
        clock,
        log,
    }
}

fn runs(root: &TempDir, gate: &Arc<FakeGate>) -> Runs {
    let clock = Arc::new(ManualRuntimeClock::new(1_800_000_000_000, 0));
    started(root, Some(Arc::clone(gate)), instance_id(), clock)
}

/// A Runtime with a gate, "node.a", of which nothing is known yet, and "node.b", the phone `serial` on USB.
fn beside_a_phone(root: &TempDir, serial: &str) -> Runs {
    let clock = Arc::new(ManualRuntimeClock::new(1_800_000_000_000, 0));
    let (instance, state) = (instance_id(), Arc::new(FakeState::default()));
    let provider = FakeProvider::from_entries([
        ("node.a".to_owned(), instance, Arc::clone(&state)),
        (
            "node.b".to_owned(),
            instance_id(),
            Arc::new(FakeState::default()),
        ),
    ]);
    let gate = Some(Arc::new(FakeGate::new()));
    let runtime = started_with(root, gate, (instance, state, provider), clock);
    let phone = ResolvedAdbEndpoint::new("127.0.0.1", 0, true)
        .with_handset(gate_398_rd1b::bound("node.b", serial));
    runtime
        .host
        .replace_instance_endpoint_for_test("node.b", Some(ResolvedInstanceEndpoint::Bound(phone)))
        .expect("the handset");
    runtime
}

impl Runs {
    /// What the Runtime answers the gate of the device `name`, and how long it paused before, while
    /// another has the registered set for the first `held_for` pauses.
    fn answered(&self, name: &str, held_for: u32) -> (DeviceOwnership, Duration) {
        let asked = AskedDevice::named(name).expect("a target");
        self.host
            .device_ownership_for_test(asked, held_for)
            .expect("an answer")
    }

    fn tick(&self) {
        self.host.adb_gate_tick_for_test().expect("a tick");
    }

    /// The next look, once it is due.
    fn look(&self) {
        self.clock.advance(LOOK_MS);
        self.tick();
    }

    fn configure(&self, changes: &[(&str, Option<Value>)]) {
        let ids = IdentifierIssuer::new().expect("identifier issuer");
        let changes = changes
            .iter()
            .map(|(key, value)| ConfigSettingChange {
                key: (*key).to_owned(),
                value: value.clone(),
            })
            .collect();
        let operation = RuntimeOperation::ConfigureSettings {
            changes,
            expected_version: None,
        };
        let receipt = self
            .host
            .process_request_for_test(
                &runtime_request(&ids, operation),
                ConnectionId::new(1_228).expect("connection"),
            )
            .expect("a receipt");
        assert_eq!(
            receipt.state(),
            RuntimeReceiptState::Completed,
            "{receipt:?}"
        );
    }

    /// The records of `event_type` that carry an outcome of the gate's, in order.
    fn of_the_gate(&self, event_type: EventType) -> Vec<PersistedEvent> {
        let mut events = self
            .host
            .query_persisted_events_for_test(EventQuery {
                event_type: Some(event_type),
                ..EventQuery::default()
            })
            .expect("the ledger's records");
        events.retain(|event| {
            let outcome = event.payload().outcome();
            outcome.is_some_and(|outcome| outcome.code().as_str().starts_with("adb_gate_"))
        });
        events
    }

    /// The records of the gate, in order, each what was observed of a device's state and of no instance.
    fn recorded(&self) -> Vec<(EventSeverity, Outcome)> {
        self.of_the_gate(EventType::RuntimeLifecycleObserved)
            .iter()
            .map(|event| {
                assert_eq!(event.links().instance_id(), None);
                let EventPayload::Runtime(RuntimePayload::LifecycleObserved(payload)) =
                    event.payload()
                else {
                    panic!("{event:?}");
                };
                let RuntimeLifecyclePhase::DeviceStateObserved { outcome } = payload.phase() else {
                    panic!("{event:?}");
                };
                (event.severity(), outcome)
            })
            .collect()
    }

    fn codes(&self) -> Vec<String> {
        self.recorded()
            .iter()
            .map(|(_, outcome)| outcome.code().as_str().to_owned())
            .collect()
    }

    /// The fact's rows: how the gate stands, and who was refused last.
    fn rows(&self) -> (Row, Vec<Row>) {
        let rows = self.host.adb_gate_rows_for_test().expect("the store");
        let mut rows = rows.expect("the fact").into_iter();
        (rows.next().expect("how it stands"), rows.collect())
    }

    /// How the gate stands.
    fn row(&self) -> Row {
        self.rows().0
    }

    /// The names of the files of those who were refused last, in the fact's order.
    fn named(&self) -> Vec<String> {
        let (_, refused) = self.rows();
        refused
            .iter()
            .map(|row| match &row["program"] {
                FactScalar::String(program) => {
                    let name = Path::new(program).file_name().expect("a file");
                    name.to_string_lossy().into_owned()
                }
                other => panic!("{other:?}"),
            })
            .collect()
    }

    fn close(self) {
        self.host.close().expect("it ends");
    }
}

fn text(text: &str) -> FactScalar {
    FactScalar::String(text.to_owned())
}

/// How often the program at `path`, whose digest repeats `byte`, was refused for being on no list, or
/// `passed` because the gate only observes.
fn counted(path: &str, byte: u8, passed: bool, count: u64) -> Counted {
    Counted {
        program: Some(PathBuf::from(path)),
        sha256: Some(format!("{byte:02x}").repeat(32)),
        class: Some(AdbRequestClass::Server),
        passed,
        refusal: Some(AdbGateRefusal::NotListed),
        count,
        first_ms: 1_000,
        last_ms: 1_000 + count,
        ..Counted::default()
    }
}

fn first_refusal(path: &str, byte: u8) -> News {
    News::Refused(Refused {
        program: Some(PathBuf::from(path)),
        sha256: Some(format!("{byte:02x}").repeat(32)),
        class: AdbRequestClass::Server,
        refusal: AdbGateRefusal::NotListed,
        adb_refusal: None,
        at_ms: 1_001,
    })
}

// The gate goes by the rules in effect: an instruction that changes the mode or the list is told it by
// the very next tick, whole, one that changes anything else is not, and a gate that goes by them already
// is told nothing. A program is put on the list by the digest just as the record of its refusal has it.
// A gate that was started anew, which begins with the file's rules, is told them at the next look; and
// with the instruction cleared the file's are in effect again.
#[test]
fn the_gate_is_told_the_rules_in_effect_at_once_and_after_it_was_started_anew() {
    let root = TempDir::new().expect("a state root");
    let gate = Arc::new(FakeGate::new());
    let runtime = runs(&root, &gate);
    runtime.tick();
    assert!(gate.said().told.is_empty());
    let asked = gate.said().asked;
    runtime.configure(&[(OTHER_KEY, Some(json!(30)))]);
    runtime.tick();
    assert_eq!(gate.said().asked, asked, "no look is due");

    runtime.configure(&[("adb_gate.mode", Some(json!("off")))]);
    runtime.tick();
    let off = Rules {
        mode: Mode::Off,
        allow: Vec::new(),
        check_device_registration: true,
    };
    assert_eq!(gate.said().told, std::slice::from_ref(&off));
    assert_eq!(runtime.row()["mode"], text("off"));

    let sha256 = "04".repeat(32);
    // As the record of its refusal writes the digest.
    let as_recorded = format!("sha256:{sha256}");
    let entry = json!({"program": SPEAKER, "sha256": as_recorded});
    runtime.configure(&[("adb_gate.allow", Some(json!([entry])))]);
    runtime.tick();
    let listed = Rules {
        allow: vec![AllowedProgram {
            program: PathBuf::from(SPEAKER),
            sha256,
        }],
        ..off.clone()
    };
    assert_eq!(gate.said().told, [off.clone(), listed.clone()]);
    runtime.look();
    assert_eq!(gate.said().told.len(), 2, "it goes by them");
    runtime.configure(&[("adb_gate.check_device_registration", Some(json!(false)))]);
    runtime.tick();
    let skipped = Rules {
        check_device_registration: false,
        ..listed.clone()
    };
    assert_eq!(gate.said().told.last(), Some(&skipped));
    assert_eq!(
        runtime.row()["check_device_registration"],
        FactScalar::Boolean(false)
    );

    {
        let mut said = gate.said();
        said.status.process_id = 13;
        said.status.began_ms = 2_000;
        said.status.mode = Mode::Enforce;
        said.status.allow.clear();
        said.status.check_device_registration = true;
    }
    runtime.look();
    assert_eq!(
        gate.said().told,
        [off, listed.clone(), skipped.clone(), skipped]
    );
    runtime.configure(&[("adb_gate.check_device_registration", None)]);
    runtime.tick();
    assert_eq!(gate.said().told.last(), Some(&listed));
    assert_eq!(
        runtime.row()["check_device_registration"],
        FactScalar::Boolean(true)
    );

    runtime.configure(&[("adb_gate.mode", None), ("adb_gate.allow", None)]);
    runtime.tick();
    assert_eq!(gate.said().told.last(), Some(&Rules::default()));
    assert_eq!(runtime.codes(), Vec::<String>::new());
    runtime.close();
}

// What the gate did is one record each, in its order, by a code of its own and with the severity of that,
// and the gate need not say it again; none of it is a failure of the Runtime's. The first refusal of a
// program is a warning in the ledger and in the daemon's log, with who it was, what it wanted, why it was
// refused and the adb it could have used; its public form, which a page for the console shows, keeps the
// code, the severity, the reason and the request, and says nothing of who it was. The same program from
// another place is not said once more, for another reason it is; and what the gate had no room for is said
// to be lost.
#[test]
fn what_the_gate_did_and_first_refused_is_recorded_once() {
    let root = TempDir::new().expect("a state root");
    let gate = Arc::new(FakeGate::new());
    let runtime = runs(&root, &gate);
    let server = |process_id, started| News::Server {
        process_id,
        started,
        at_ms: 1_002,
    };
    gate.said().news = vec![
        News::Relieved {
            process_id: Some(11),
            at_ms: 1_000,
        },
        News::Closed {
            server: ClosedServer {
                process_id: 9,
                program: PathBuf::from("C:/old/adb.exe"),
                sha256: None,
                port: 5037,
                at_ms: 1_001,
            },
            count: 1,
        },
        server(25, true),
        server(26, false),
        first_refusal(SPEAKER, 4),
    ];
    runtime.tick();
    assert!(gate.said().news.is_empty());
    let recorded = runtime.recorded();
    assert_eq!(
        recorded
            .iter()
            .map(|(severity, outcome)| (outcome.code().as_str(), *severity))
            .collect::<Vec<_>>(),
        [
            ("adb_gate_relieved", EventSeverity::Info),
            ("adb_gate_server_closed", EventSeverity::Warning),
            ("adb_gate_server_started", EventSeverity::Info),
            ("adb_gate_server_taken_on", EventSeverity::Info),
            ("adb_gate_program_refused", EventSeverity::Warning),
        ]
    );
    let speakers_digest = format!("sha256:{}", "04".repeat(32));
    for (at, key, value) in [
        (0, "pid", json!(12)),
        (0, "replaced_pid", json!(11)),
        (1, "pid", json!(9)),
        (1, "program", json!("C:/old/adb.exe")),
        (1, "adb_port", json!(5037)),
        (2, "pid", json!(25)),
        (2, "adb_port", json!(25_037)),
        (3, "pid", json!(26)),
        (4, "program", json!(SPEAKER)),
        (4, "actual_sha256", json!(speakers_digest)),
        (4, "adb_request", json!("asks_the_server")),
        (4, "adb_gate_refusal", json!("not_listed")),
        (4, "adb_path", json!("C:/ours/tools/platform-tools/adb.exe")),
        (4, "at_unix_ms", json!(1_001)),
    ] {
        assert_eq!(recorded[at].1.value(key), Some(&value), "{at} {key}");
    }
    let warnings = ["adb_gate_server_closed", "adb_gate_program_refused"];
    assert_eq!(*runtime.log.0.lock().expect("the log"), warnings);
    assert!(runtime.of_the_gate(EventType::RuntimeFailed).is_empty());

    let events = runtime.of_the_gate(EventType::RuntimeLifecycleObserved);
    let PublicEventPayload::Runtime(public) = events[4].payload().public_projection() else {
        panic!("a record of the Runtime's");
    };
    let shown = public.outcome().expect("its outcome");
    assert_eq!(shown.code().as_str(), "adb_gate_program_refused");
    assert_eq!(shown.category(), Category::Warning);
    for (key, value) in [
        ("adb_gate_refusal", Some(json!("not_listed"))),
        ("adb_request", Some(json!("asks_the_server"))),
        ("program", None),
        ("actual_sha256", None),
        ("adb_path", None),
    ] {
        assert_eq!(shown.value(key), value.as_ref(), "{key}");
    }

    let whole_server = News::Refused(Refused {
        program: Some(PathBuf::from(SPEAKER)),
        sha256: Some("04".repeat(32)),
        class: AdbRequestClass::WholeServer,
        refusal: AdbGateRefusal::WholeServer,
        adb_refusal: None,
        at_ms: 1_005,
    });
    {
        let mut said = gate.said();
        said.news = vec![
            first_refusal("C:/unpacked/1/Speaker.exe", 4),
            whole_server,
            first_refusal(SPEAKER, 5),
        ];
        said.news_lost = 3;
    }
    runtime.look();
    let later = &runtime.recorded()[recorded.len()..];
    let codes = later
        .iter()
        .map(|(_, outcome)| outcome.code().as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        codes,
        [
            "adb_gate_program_refused",
            "adb_gate_program_refused",
            "adb_gate_news_lost"
        ]
    );
    assert_eq!(
        later[0].1.value("adb_gate_refusal"),
        Some(&json!("whole_server"))
    );
    assert_eq!(later[2].1.value("count"), Some(&json!(3)));
    assert_eq!(gate.said().news_lost, 0);
    runtime.look();
    assert_eq!(runtime.recorded().len(), recorded.len() + later.len());
    runtime.close();
}

// A program that is refused over and over is one record an hour with how often by then, not one a time:
// its copies at other places count with it, one that was refused once has its record already, and one
// nothing became of since has none. Those the gate let through because it only observes have a code of
// their own. Past twenty programs the ones that grew least are one record together.
#[test]
fn who_is_refused_again_is_counted_in_one_record_an_hour() {
    let root = TempDir::new().expect("a state root");
    let gate = Arc::new(FakeGate::new());
    let runtime = runs(&root, &gate);
    gate.said().rows = vec![
        counted(SPEAKER, 4, false, 40),
        counted("C:/unpacked/1/speaker.exe", 4, false, 2),
        counted("C:/apps/once.exe", 6, false, 1),
        counted("C:/apps/observed.exe", 7, true, 3),
        Counted {
            refusal: None,
            ..counted("C:/apps/passes.exe", 8, true, 900)
        },
    ];
    runtime.tick();
    runtime.look();
    assert_eq!(runtime.codes(), Vec::<String>::new());
    runtime.clock.advance(HOUR_MS);
    runtime.tick();
    let recorded = runtime.recorded();
    let of = |outcome: &Outcome| {
        (
            outcome.code().as_str().to_owned(),
            outcome.value("program").cloned(),
            outcome.value("count").cloned(),
        )
    };
    assert_eq!(
        recorded
            .iter()
            .map(|(_, outcome)| of(outcome))
            .collect::<Vec<_>>(),
        [
            (
                "adb_gate_refusals_counted".to_owned(),
                Some(json!(SPEAKER)),
                Some(json!(42))
            ),
            (
                "adb_gate_refusals_observed".to_owned(),
                Some(json!("C:/apps/observed.exe")),
                Some(json!(3))
            ),
        ]
    );
    assert!(
        recorded
            .iter()
            .all(|(severity, _)| *severity == EventSeverity::Info)
    );

    runtime.clock.advance(HOUR_MS);
    runtime.tick();
    assert_eq!(runtime.recorded().len(), 2, "nothing was refused since");

    for number in 0..22_u8 {
        let path = format!("C:/apps/{number}.exe");
        let count = 100 + u64::from(number);
        gate.said()
            .rows
            .push(counted(&path, 20 + number, false, count));
    }
    runtime.clock.advance(HOUR_MS);
    runtime.tick();
    let later = &runtime.recorded()[2..];
    assert_eq!(later.len(), 21);
    assert_eq!(
        later[0].1.value("program"),
        Some(&json!("C:/apps/21.exe")),
        "the one that grew most"
    );
    let together = &later[20].1;
    assert_eq!(of(together).1, None);
    assert_eq!(together.value("adb_gate_refusal"), None);
    assert_eq!(together.value("count"), Some(&json!(100 + 101)));
    runtime.close();
}

// A gate whose tables are full goes on refusing programs it can keep nothing of: that it lost what it had
// to say is a warning at the look that first hears of it, not one at each look while it goes on, and one an
// hour later with all it lost since; and the row says from the first on that its counts are not whole.
// The news there are beside it are recorded and need not wait.
#[test]
fn what_the_gate_had_no_room_for_is_told_and_the_counts_say_that_they_are_not_whole() {
    let root = TempDir::new().expect("a state root");
    let gate = Arc::new(FakeGate::new());
    let runtime = runs(&root, &gate);
    runtime.tick();
    assert_eq!(
        runtime.row()["counts_incomplete"],
        FactScalar::Boolean(false)
    );
    let lost = || {
        runtime
            .recorded()
            .iter()
            .filter(|(_, outcome)| outcome.code().as_str() == "adb_gate_news_lost")
            .map(|(severity, outcome)| (*severity, outcome.value("count").cloned()))
            .collect::<Vec<_>>()
    };
    let warning = |count: u64| (EventSeverity::Warning, Some(json!(count)));
    {
        let mut said = gate.said();
        said.rest = Some(Counted {
            count: 2,
            first_ms: 1_000,
            last_ms: 1_001,
            ..Counted::default()
        });
        said.news_lost = 2;
    }
    runtime.look();
    assert_eq!(lost(), [warning(2)]);
    assert_eq!(gate.said().news_lost, 0);
    assert_eq!(
        runtime.row()["counts_incomplete"],
        FactScalar::Boolean(true)
    );

    for more in 1..=3 {
        {
            let mut said = gate.said();
            said.news_lost += more;
            said.news.push(first_refusal(SPEAKER, 4));
        }
        runtime.look();
        assert!(gate.said().news.is_empty());
    }
    assert_eq!(lost(), [warning(2)]);
    assert_eq!(gate.said().news_lost, 6);
    runtime.clock.advance(HOUR_MS);
    runtime.tick();
    assert_eq!(lost(), [warning(2), warning(6)]);
    assert_eq!(gate.said().news_lost, 0);
    runtime.close();
}

// A gate that does not answer is no gate that refused nobody: once it has not answered for half a minute
// that is one warning, with why, and the row says so; it is not said again while it lasts, and is when it
// comes back after the gate answered. One that is away for shorter, as one that is replaced, is not said.
// The same goes for a gate that answers and has not its port, and for its server.
#[test]
fn a_gate_that_does_not_answer_is_recorded_once_it_has_lasted() {
    let root = TempDir::new().expect("a state root");
    let gate = Arc::new(FakeGate::new());
    let runtime = runs(&root, &gate);
    runtime.tick();
    assert_eq!(runtime.row()["answers"], FactScalar::Boolean(true));
    for (away, expected) in [(2, 0), (6, 1), (6, 2)] {
        gate.said().trouble = Some(AdbGateTrouble::Absent);
        for _ in 0..away {
            runtime.look();
        }
        let recorded = runtime.recorded();
        assert_eq!(recorded.len(), expected);
        let answers = FactScalar::Boolean(expected == 0);
        assert_eq!(runtime.row()["answers"], answers);
        if let Some((severity, outcome)) = recorded.last() {
            assert_eq!(*severity, EventSeverity::Warning);
            assert_eq!(outcome.code().as_str(), "adb_gate_not_standing");
            assert_eq!(outcome.value("adb_gate_trouble"), Some(&json!("absent")));
            let row = runtime.row();
            assert_eq!(row["stand"], text("trouble"));
            assert_eq!(row["stand_trouble"], text("absent"));
            assert_eq!(row["server_port"], FactScalar::Integer(25_037));
            assert!(!row.contains_key("refused_programs"), "nobody can say");
        }
        gate.said().trouble = None;
        runtime.look();
        assert_eq!(runtime.row()["answers"], FactScalar::Boolean(true));
    }

    {
        let mut said = gate.said();
        let trouble = Trouble::of(AdbGateTrouble::PortOtherProgram).with_process(7);
        said.status.stand = Place::Trouble(trouble);
        said.status.server = Place::Trouble(Trouble::of(AdbGateTrouble::ServerWithheld));
    }
    for _ in 0..6 {
        runtime.look();
    }
    let recorded = runtime.recorded();
    assert_eq!(
        runtime.codes()[2..],
        ["adb_gate_not_standing", "adb_gate_server_unready"]
    );
    assert_eq!(recorded[2].1.value("pid"), Some(&json!(7)));
    let row = runtime.row();
    assert_eq!(row["stand_trouble"], text("port_other_program"));
    assert_eq!(row["stand_process_id"], FactScalar::Integer(7));
    assert_eq!(row["server_trouble"], text("server_withheld"));
    runtime.close();
}

// Who was refused last is named behind how the gate stands: where the program lies and its digest, just as
// an entry of the list takes them, why it was refused, what it asked last, when first and last and how
// often. One that is refused again, from another place too, stays one row, whose time, count and place are
// recorded with the counts and not at each look; one the gate only observes is none of them. Somebody new
// is recorded at once, the last one refused first, and past twenty the one refused longest ago goes; one
// that went and is refused again comes back with the counts.
#[test]
fn who_was_refused_last_is_named_behind_how_the_gate_stands() {
    let root = TempDir::new().expect("a state root");
    let gate = Arc::new(FakeGate::new());
    let runtime = runs(&root, &gate);
    gate.said().rows = vec![
        counted(SPEAKER, 4, false, 1),
        counted("C:/apps/observed.exe", 7, true, 3),
    ];
    runtime.tick();
    let speaker = |program: &str, request: &str, count: i64, last_ms: u64| {
        let row = [
            ("program", text(program)),
            ("sha256", text(&format!("sha256:{}", "04".repeat(32)))),
            ("refusal", text("not_listed")),
            ("request", text(request)),
            ("first_refused_at_unix_ms", FactScalar::TimestampMs(1_000)),
            ("last_refused_at_unix_ms", FactScalar::TimestampMs(last_ms)),
            ("refused_requests", FactScalar::Integer(count)),
        ];
        Row::from(row.map(|(member, value)| (member.to_owned(), value)))
    };
    let once = speaker(SPEAKER, "asks_the_server", 1, 1_001);
    assert_eq!(runtime.rows().1, std::slice::from_ref(&once));

    let elsewhere = "C:/unpacked/1/speaker.exe";
    gate.said().rows.push(Counted {
        class: Some(AdbRequestClass::Devices),
        first_ms: 1_002,
        ..counted(elsewhere, 4, false, 6)
    });
    runtime.look();
    assert_eq!(runtime.rows().1, [once], "the count alone is no news");
    runtime.clock.advance(HOUR_MS);
    runtime.tick();
    let devices = AdbRequestClass::Devices.as_str();
    let again = speaker(elsewhere, devices, 7, 1_006);
    assert_eq!(runtime.rows().1, [again]);

    let other = |number: u8, count: u64| {
        let path = format!("C:/apps/{number}.exe");
        counted(&path, 20 + number, false, count)
    };
    for number in 0..20_u8 {
        gate.said()
            .rows
            .push(other(number, 100 + u64::from(number)));
    }
    runtime.look();
    let newest_first = |numbers: std::ops::Range<u8>| {
        numbers
            .rev()
            .map(|number| format!("{number}.exe"))
            .collect::<Vec<_>>()
    };
    assert_eq!(runtime.named(), newest_first(0..20), "the first one went");
    assert_eq!(
        runtime.row()["refused_programs"],
        FactScalar::Integer(21),
        "it is counted still"
    );
    gate.said().rows.push(other(20, 120));
    runtime.look();
    assert_eq!(runtime.named(), newest_first(1..21));

    gate.said().rows[0] = counted(SPEAKER, 4, false, 200);
    runtime.look();
    assert_eq!(runtime.named(), newest_first(1..21));
    runtime.clock.advance(HOUR_MS);
    runtime.tick();
    let mut back = vec!["speaker.exe".to_owned()];
    back.extend(newest_first(2..21));
    assert_eq!(runtime.named(), back);
    runtime.close();
}

// How the gate stands is the first row of a fact: that it answers, by which mode and how many programs on
// its list, who has its port and its server and whether it started that one, and how many programs it
// refused and servers it ended. A program that goes on being refused alone does not record it anew before
// the counts are due. In a Runtime that keeps no gate, as with the adb server on adb's own port, there is
// no row, of a refused program neither, no question and no record; what an earlier start recorded of one is
// recorded empty.
#[test]
fn how_the_gate_stands_is_one_row_and_there_is_none_without_a_gate() {
    let root = TempDir::new().expect("a state root");
    let gate = Arc::new(FakeGate::new());
    let runtime = runs(&root, &gate);
    gate.said().rows = vec![
        counted(SPEAKER, 4, false, 5),
        counted("C:/apps/observed.exe", 7, true, 3),
    ];
    gate.said().status.closed = Closed {
        count: 2,
        last: Some(ClosedServer {
            process_id: 9,
            program: PathBuf::from("C:/old/adb.exe"),
            sha256: None,
            port: 5037,
            at_ms: 1_500,
        }),
    };
    runtime.tick();
    let row = BTreeMap::from(
        [
            ("answers", FactScalar::Boolean(true)),
            ("server_port", FactScalar::Integer(25_037)),
            ("mode", text("enforce")),
            ("check_device_registration", FactScalar::Boolean(true)),
            ("allowed_programs", FactScalar::Integer(0)),
            ("began_at_unix_ms", FactScalar::TimestampMs(1_000)),
            ("stand", text("held")),
            ("stand_process_id", FactScalar::Integer(12)),
            ("server", text("held")),
            ("server_process_id", FactScalar::Integer(25)),
            ("server_started", FactScalar::Boolean(true)),
            ("refused_programs", FactScalar::Integer(1)),
            ("refused_requests", FactScalar::Integer(5)),
            ("counts_incomplete", FactScalar::Boolean(false)),
            ("last_refused_at_unix_ms", FactScalar::TimestampMs(1_005)),
            ("closed_servers", FactScalar::Integer(2)),
            ("last_closed_at_unix_ms", FactScalar::TimestampMs(1_500)),
            ("left_servers", FactScalar::Integer(0)),
        ]
        .map(|(member, value)| (member.to_owned(), value)),
    );
    assert_eq!(runtime.row(), row);
    gate.said().rows[0] = counted(SPEAKER, 4, false, 9);
    runtime.look();
    assert_eq!(runtime.row(), row, "the count alone is no news");
    runtime.clock.advance(HOUR_MS);
    runtime.tick();
    assert_eq!(runtime.row()["refused_requests"], FactScalar::Integer(9));

    let (clock, instance) = (Arc::clone(&runtime.clock), runtime.instance);
    runtime.close();
    let without = started(&root, None, instance, clock);
    let rows = |runtime: &Runs| runtime.host.adb_gate_rows_for_test().expect("the store");
    let before = without.recorded().len();
    assert!(rows(&without).is_some_and(|rows| rows.len() == 2));
    without.host.start_adb_gate_watch().expect("no watch");
    assert_eq!(rows(&without), Some(Vec::new()));
    without.configure(&[("adb_gate.mode", Some(json!("off")))]);
    without.look();
    assert_eq!(rows(&without), Some(Vec::new()));
    assert_eq!(without.recorded().len(), before);
    without.close();

    let fresh = TempDir::new().expect("a state root");
    let clock = Arc::new(ManualRuntimeClock::new(1_800_000_000_000, 0));
    let without = started(&fresh, None, instance_id(), clock);
    without.host.start_adb_gate_watch().expect("no watch");
    without.look();
    assert_eq!(rows(&without), None);
    assert!(without.recorded().is_empty());
    without.close();
}

// Since 0.12.198 (contracts/linear-steps.md, "The adb gate"): the gate goes by the job and the device of
// an external step while the step runs, by those of two while two run, and of none once they ended. A gate
// that was started anew meanwhile knows none and is told at the very next tick, once. One that does not
// answer as the step begins is said with why and stops nothing, and is told as soon as it answers.
#[test]
fn an_external_step_is_known_to_the_gate_for_as_long_as_it_runs() {
    let root = TempDir::new().expect("a state root");
    let gate = Arc::new(FakeGate::new());
    let runtime = runs(&root, &gate);
    let loan = |job| Loan {
        job,
        device: Some("127.0.0.1:16384".to_owned()),
    };
    let step = |job, during: &dyn Fn(Option<AdbGateTrouble>)| {
        runtime
            .host
            .lend_at_gate_for_test(loan(job), during)
            .expect("a step");
    };
    step(3, &|trouble| {
        assert_eq!(trouble, None);
        assert_eq!(gate.lent(), [loan(3)]);
        runtime.tick();
        assert_eq!(gate.lent(), [loan(3)], "it is told once");
        gate.started_anew();
        assert!(gate.lent().is_empty());
        runtime.tick();
        runtime.tick();
        assert_eq!(gate.lent(), [loan(3)]);
        step(4, &|_| assert_eq!(gate.lent(), [loan(3), loan(4)]));
        assert_eq!(gate.lent(), [loan(3)]);
    });
    assert!(gate.lent().is_empty());

    gate.said().trouble = Some(AdbGateTrouble::Silent);
    step(5, &|trouble| {
        assert_eq!(trouble, Some(AdbGateTrouble::Silent));
        runtime.tick();
        assert!(gate.lent().is_empty());
        gate.said().trouble = None;
        runtime.tick();
        assert_eq!(gate.lent(), [loan(5)]);
    });
    runtime.tick();
    assert!(gate.lent().is_empty());
    runtime.close();
}

// What an external step's program was refused is recorded with what the step does not lend it, in the adb
// guard's words, each of them once: in the warning, in the count of an hour later and in the fact's row.
#[test]
fn what_a_step_does_not_lend_is_recorded_in_the_guards_words() {
    let root = TempDir::new().expect("a state root");
    let gate = Arc::new(FakeGate::new());
    let runtime = runs(&root, &gate);
    let words = [AdbRefusal::DeviceNotLent, AdbRefusal::CommandNotAllowed];
    let sha256 = "04".repeat(32);
    {
        let mut said = gate.said();
        said.news = words
            .map(|word| {
                News::Refused(Refused {
                    program: Some(PathBuf::from(SPEAKER)),
                    sha256: Some(sha256.clone()),
                    class: AdbRequestClass::Choice,
                    refusal: AdbGateRefusal::ExternalStep,
                    adb_refusal: Some(word),
                    at_ms: 1_001,
                })
            })
            .to_vec();
        said.rows = words
            .map(|word| Counted {
                refusal: Some(AdbGateRefusal::ExternalStep),
                adb_refusal: Some(word),
                ..counted(SPEAKER, 4, false, 2)
            })
            .to_vec();
    }
    runtime.tick();
    runtime.clock.advance(HOUR_MS);
    runtime.tick();
    let mut recorded = runtime
        .recorded()
        .iter()
        .map(|(_, outcome)| {
            assert_eq!(
                outcome.value("adb_gate_refusal"),
                Some(&json!("external_step"))
            );
            (
                outcome.code().as_str().to_owned(),
                outcome.value("adb_refusal").cloned(),
            )
        })
        .collect::<Vec<_>>();
    recorded.sort_by_key(|(code, word)| (code.clone(), word.as_ref().map(Value::to_string)));
    let told = |code: &str, word: &str| (code.to_owned(), Some(json!(word)));
    assert_eq!(
        recorded,
        [
            told("adb_gate_program_refused", "command_not_allowed"),
            told("adb_gate_program_refused", "device_not_lent"),
            told("adb_gate_refusals_counted", "command_not_allowed"),
            told("adb_gate_refusals_counted", "device_not_lent"),
        ]
    );
    let shown = runtime
        .rows()
        .1
        .iter()
        .map(|row| row["adb_refusal"].clone())
        .collect::<Vec<_>>();
    assert_eq!(shown.len(), 2);
    for word in words {
        assert!(shown.contains(&text(word.as_str())), "{shown:?}");
    }
    runtime.close();
}

// Another program's adb server on another port than adb's own is one record when the gate ended it, with
// that port, and one warning when it left it, with why; that one stands there still is in how the gate
// stands, which names the one that is another program's for sure before one nobody can tell, and it is gone
// from there with the server. What the gate did not say again is not recorded again.
#[test]
fn another_programs_server_that_was_left_is_recorded_and_shown_for_as_long_as_it_stands() {
    let root = TempDir::new().expect("a state root");
    let gate = Arc::new(FakeGate::new());
    let runtime = runs(&root, &gate);
    runtime.tick();
    let left = |kind, process_id, program: &str, port, os_error| LeftServer {
        trouble: Trouble::of(kind)
            .with_process(process_id)
            .with_program(Path::new(program))
            .with_os_error(os_error),
        port: Some(port),
    };
    let (untold, refused) = (
        AdbGateTrouble::ElsewhereUntold,
        AdbGateTrouble::ElsewhereCloseRefused,
    );
    let nobody_can_tell = left(untold, 8, "C:/emulator/bridge.exe", 5039, None);
    let not_let_go = left(refused, 9, "C:/old/adb.exe", 5038, Some(5));
    {
        let mut said = gate.said();
        said.status.left_servers = vec![nobody_can_tell, not_let_go.clone()];
        said.news = vec![
            News::Closed {
                server: ClosedServer {
                    process_id: 7,
                    program: PathBuf::from("C:/emulator/adb.exe"),
                    sha256: None,
                    port: 5040,
                    at_ms: 1_001,
                },
                count: 1,
            },
            News::Left {
                server: not_let_go,
                at_ms: 1_002,
            },
        ];
    }
    runtime.look();
    let recorded = runtime.recorded();
    let codes = ["adb_gate_server_closed", "adb_gate_server_left"];
    assert_eq!(runtime.codes(), codes);
    assert_eq!(*runtime.log.0.lock().expect("the log"), codes);
    for (at, key, value) in [
        (0, "adb_port", json!(5040)),
        (1, "adb_gate_trouble", json!("elsewhere_close_refused")),
        (1, "pid", json!(9)),
        (1, "program", json!("C:/old/adb.exe")),
        (1, "adb_port", json!(5038)),
        (1, "os_error", json!(5)),
        (1, "at_unix_ms", json!(1_002)),
    ] {
        assert_eq!(recorded[at].0, EventSeverity::Warning);
        assert_eq!(recorded[at].1.value(key), Some(&value), "{at} {key}");
    }
    let row = runtime.row();
    assert_eq!(row["left_servers"], FactScalar::Integer(2));
    assert_eq!(row["left_server_trouble"], text("elsewhere_close_refused"));
    assert_eq!(row["left_server_program"], text("C:/old/adb.exe"));
    assert_eq!(row["left_server_port"], FactScalar::Integer(5038));

    gate.said().status.left_servers.pop();
    runtime.look();
    let row = runtime.row();
    assert_eq!(row["left_servers"], FactScalar::Integer(1));
    assert_eq!(row["left_server_trouble"], text("elsewhere_untold"));
    gate.said().status.left_servers.clear();
    runtime.look();
    let row = runtime.row();
    assert_eq!(row["left_servers"], FactScalar::Integer(0));
    assert!(!row.contains_key("left_server_trouble"));
    assert_eq!(runtime.codes(), codes);
    runtime.close();
}

/// The adb server of the program at `path`, whose digest repeats `byte`, that the gate ended on another port
/// than adb's own at `at_ms`.
fn ended(path: &str, byte: u8, at_ms: u64) -> ClosedServer {
    ClosedServer {
        process_id: 7,
        program: PathBuf::from(path),
        sha256: Some(format!("{byte:02x}").repeat(32)),
        port: 5038,
        at_ms,
    }
}

// A program that starts its adb server again each time the gate ends it does not fill the ledger. The first
// one is a warning, in the daemon's log too, and in the fact at once; however often one is ended from then
// on, nothing is recorded before the hour is over, and then it is one record, no warning, with how often by
// then, the last one's place, port and time, and the fact says the same. The same adb at another place is
// the same program, and an hour in which none was ended has no record. Past twenty programs the ones that
// grew least are one record together.
#[test]
fn a_program_whose_server_is_ended_over_and_over_is_one_record_and_then_one_an_hour() {
    const THEIRS: &str = "C:/emulator/adb.exe";
    const COPY: &str = "C:/unpacked/1/adb.exe";
    let (first, counted) = ("adb_gate_server_closed", "adb_gate_closes_counted");
    let root = TempDir::new().expect("a state root");
    let gate = Arc::new(FakeGate::new());
    let runtime = runs(&root, &gate);
    {
        let mut said = gate.said();
        let server = ended(THEIRS, 2, 1_001);
        said.status.closed = Closed {
            count: 1,
            last: Some(server.clone()),
        };
        said.closed = vec![ClosedProgram {
            count: 1,
            first_ms: 1_001,
            last: server.clone(),
        }];
        said.news = vec![News::Closed { server, count: 1 }];
    }
    let shows = |program: &str, count: i64, at_ms: u64| {
        let row = runtime.row();
        for (member, value) in [
            ("closed_servers", FactScalar::Integer(count)),
            ("last_closed_at_unix_ms", FactScalar::TimestampMs(at_ms)),
            ("closed_elsewhere_program", text(program)),
            ("closed_elsewhere_servers", FactScalar::Integer(count)),
            ("closed_elsewhere_port", FactScalar::Integer(5038)),
            (
                "closed_elsewhere_at_unix_ms",
                FactScalar::TimestampMs(at_ms),
            ),
        ] {
            assert_eq!(row.get(member), Some(&value), "{member}");
        }
    };
    runtime.tick();
    assert_eq!(runtime.codes(), [first]);
    shows(THEIRS, 1, 1_001);

    for look in 1..=5 {
        {
            let mut said = gate.said();
            said.status.closed.count += 2;
            said.closed[0].count += 2;
            said.closed[0].last = ended(THEIRS, 2, 1_001 + look);
        }
        runtime.look();
    }
    {
        let mut said = gate.said();
        let server = ended(COPY, 2, 1_010);
        said.status.closed.count += 1;
        said.closed.push(ClosedProgram {
            count: 1,
            first_ms: 1_010,
            last: server.clone(),
        });
        said.news = vec![News::Closed { server, count: 12 }];
    }
    runtime.look();
    assert!(gate.said().news.is_empty());
    assert_eq!(runtime.codes(), [first]);
    shows(THEIRS, 1, 1_001);

    runtime.clock.advance(HOUR_MS);
    runtime.tick();
    assert_eq!(runtime.codes(), [first, counted]);
    let (severity, outcome) = &runtime.recorded()[1];
    assert_eq!(*severity, EventSeverity::Info);
    for (key, value) in [
        ("program", json!(COPY)),
        ("adb_port", json!(5038)),
        ("count", json!(12)),
        ("at_unix_ms", json!(1_010)),
    ] {
        assert_eq!(outcome.value(key), Some(&value), "{key}");
    }
    shows(COPY, 12, 1_010);
    assert_eq!(*runtime.log.0.lock().expect("the log"), [first]);
    runtime.clock.advance(HOUR_MS);
    runtime.tick();
    assert_eq!(runtime.codes().len(), 2, "none was ended since");

    for number in 0..22_u8 {
        let path = format!("C:/apps/{number}/adb.exe");
        gate.said().closed.push(ClosedProgram {
            count: 100 + u64::from(number),
            first_ms: 1_000,
            last: ended(&path, 20 + number, 2_000),
        });
    }
    runtime.clock.advance(HOUR_MS);
    runtime.tick();
    let later = &runtime.recorded()[2..];
    assert_eq!(later.len(), 21);
    let together = &later[20].1;
    assert_eq!(together.code().as_str(), counted);
    assert_eq!(together.value("program"), None);
    assert_eq!(together.value("count"), Some(&json!(100 + 101)));
    runtime.close();
}

// A server of the protected adb on another port than the configured one is nothing the gate does anything
// about, and it is shown in how the gate stands for as long as it runs, with how many there are and the port
// and the process of one: it is none of the servers of other programs, and no record of its own.
#[test]
fn another_server_of_the_protected_adb_is_shown_with_its_port_while_it_runs() {
    let root = TempDir::new().expect("a state root");
    let gate = Arc::new(FakeGate::new());
    let runtime = runs(&root, &gate);
    let shown = || {
        let mut row = runtime.row();
        row.retain(|member, _| member.starts_with("protected_elsewhere"));
        row
    };
    runtime.tick();
    assert!(shown().is_empty());

    let server = |process_id, port| ProtectedServer { process_id, port };
    gate.said().status.protected_elsewhere = vec![server(31, 5038), server(32, 5040)];
    runtime.look();
    let row = [
        ("protected_elsewhere", 2),
        ("protected_elsewhere_port", 5038),
        ("protected_elsewhere_process_id", 31),
    ];
    let row = row.map(|(member, number)| (member.to_owned(), FactScalar::Integer(number)));
    assert_eq!(shown(), Row::from(row));
    assert_eq!(runtime.row()["left_servers"], FactScalar::Integer(0));

    gate.said().status.protected_elsewhere.clear();
    runtime.look();
    assert!(shown().is_empty());
    assert_eq!(runtime.codes(), Vec::<String>::new());
    runtime.close();
}

// An emulator the Runtime cannot place now (the start's discovery resolved none for its entry, nobody knows
// whether it runs, or it runs and reported no port) leaves undecided whatever may be a port of this machine,
// an address elsewhere too. It says nothing of a phone on USB, which is judged beside it as ever: one the
// Runtime manages is managed, any other is not. An instance nothing at all is known of may be that phone.
#[test]
fn an_emulator_that_cannot_be_placed_leaves_phones_on_usb_decided() {
    const PHONE: &str = "TESTGATEPHONE1";
    const OTHER: &str = "TESTGATEPHONE2";
    let root = TempDir::new().expect("a state root");
    let runtime = beside_a_phone(&root, PHONE);
    let answered = |name: &str| runtime.answered(name, 0).0;
    let emulator = |endpoint, state| {
        runtime
            .host
            .set_emulator_for_test("node.a", endpoint, state)
            .expect("the emulator");
    };
    let found = |port| {
        fake_discovered_instance(runtime.instance, port)
            .adb_endpoint()
            .cloned()
    };
    let refused = ResolvedInstanceEndpoint::Unresolved(
        Outcome::relayed("instance_discovery_no_match").alias("node.a"),
    );
    for (why, endpoint, state) in [
        (
            "its entry is not resolved",
            Some(refused),
            EmulatorRunningState::Unknown,
        ),
        (
            "nobody knows whether it runs",
            found(None),
            EmulatorRunningState::Unknown,
        ),
        (
            "it runs without a port",
            found(None),
            EmulatorRunningState::observed(true, 1),
        ),
    ] {
        emulator(endpoint, state);
        assert_eq!(answered(PHONE), DeviceOwnership::Managed, "{why}");
        assert_eq!(answered(OTHER), DeviceOwnership::Unmanaged, "{why}");
        for name in [
            "127.0.0.1:16512",
            "[::1]:16512",
            "emulator-16511",
            "192.0.2.7:5555",
            "phone.example:5555",
        ] {
            assert_eq!(answered(name), DeviceOwnership::Unknown, "{why}: {name}");
        }
    }

    emulator(found(Some(16_512)), EmulatorRunningState::observed(true, 2));
    assert_eq!(answered("emulator-16511"), DeviceOwnership::Managed);
    assert_eq!(answered("127.0.0.1:16513"), DeviceOwnership::Unmanaged);
    assert_eq!(answered(OTHER), DeviceOwnership::Unmanaged);

    emulator(None, EmulatorRunningState::Unknown);
    assert_eq!(answered(PHONE), DeviceOwnership::Managed);
    assert_eq!(answered(OTHER), DeviceOwnership::Unknown);
    runtime.close();
}

// The port of a managed device says enough to refuse it under every name of a host: this machine's own in
// each spelling are that device, and a name or an address that is not known to be this machine's may be one
// of its own, so nothing is decided of it. The same of a managed device that is at an address elsewhere. A
// target on a port no managed device has is none the Runtime manages, whatever its host, and neither is
// another phone on USB.
#[test]
fn a_managed_devices_port_is_not_let_through_under_another_name_of_a_host() {
    const PHONE: &str = "TESTGATEPHONE1";
    let root = TempDir::new().expect("a state root");
    let runtime = beside_a_phone(&root, PHONE);
    let all_are = |ownership: DeviceOwnership, names: &[&str]| {
        for name in names {
            assert_eq!(runtime.answered(name, 0).0, ownership, "{name}");
        }
    };
    let placed = fake_discovered_instance(runtime.instance, Some(16_512))
        .adb_endpoint()
        .cloned();
    runtime
        .host
        .set_emulator_for_test("node.a", placed, EmulatorRunningState::observed(true, 1))
        .expect("the emulator");
    all_are(
        DeviceOwnership::Managed,
        &[
            "127.0.0.1:16512",
            "127.0.0.2:16512",
            "tcp:127.0.0.1:016512",
            "localhost:16512",
            "LOCALHOST.:16512",
            "[::1]:16512",
            "[::ffff:127.0.0.1]:16512",
            "emulator-16511",
            PHONE,
        ],
    );
    all_are(
        DeviceOwnership::Unknown,
        &[
            "workstation:16512",
            "tcp:workstation:16512",
            "phone.example:16512",
            "192.0.2.7:16512",
            "0.0.0.0:16512",
            "[2001:db8::7]:016512",
        ],
    );
    all_are(
        DeviceOwnership::Unmanaged,
        &[
            "127.0.0.1:5555",
            "emulator-5554",
            "workstation:5555",
            "phone.example:5555",
            "192.0.2.7:16513",
            "TESTGATEPHONE2",
        ],
    );

    let elsewhere = ResolvedAdbEndpoint::new("192.0.2.7", 5555, false);
    runtime
        .host
        .replace_instance_endpoint_for_test(
            "node.a",
            Some(ResolvedInstanceEndpoint::Bound(elsewhere)),
        )
        .expect("the device elsewhere");
    all_are(DeviceOwnership::Managed, &["192.0.2.7:5555"]);
    all_are(
        DeviceOwnership::Unknown,
        &["phone.example:5555", "127.0.0.1:5555"],
    );
    all_are(
        DeviceOwnership::Unmanaged,
        &["192.0.2.7:16512", "127.0.0.1:16512", "TESTGATEPHONE2"],
    );
    runtime.close();
}

// While another thread has the registered set, a question waits for it and is answered by it once it is let
// go. The wait has an end, far before the gate gives the answer up after a second: then nobody can say
// whose the device is, be it one that is managed or a phone that is not.
#[test]
fn a_question_waits_for_the_registered_set_and_never_for_long() {
    const PHONE: &str = "TESTGATEPHONE1";
    let root = TempDir::new().expect("a state root");
    let runtime = beside_a_phone(&root, PHONE);
    runtime
        .host
        .set_emulator_for_test(
            "node.a",
            fake_discovered_instance(runtime.instance, None)
                .adb_endpoint()
                .cloned(),
            EmulatorRunningState::observed(false, 1),
        )
        .expect("a stopped emulator");
    for (name, ownership) in [
        (PHONE, DeviceOwnership::Managed),
        ("TESTGATEPHONE2", DeviceOwnership::Unmanaged),
    ] {
        let (after_a_while, waited) = runtime.answered(name, 3);
        assert_eq!(after_a_while, ownership, "{name}");
        assert!(!waited.is_zero(), "{name}");

        let (never_let_go, waited) = runtime.answered(name, u32::MAX);
        assert_eq!(never_let_go, DeviceOwnership::Unknown, "{name}");
        assert!(!waited.is_zero(), "{name}");
        assert!(waited < Duration::from_millis(100), "{name}: {waited:?}");
    }
    runtime.close();
}

// The watch asks the gate without being told to. On its other line an answer follows the current
// registration, including a phone bound anew and a stopped emulator, without waiting for a look.
// A lost line is reported once and replaced. Both threads end with the Runtime.
#[test]
fn the_watch_asks_the_gate_by_itself_and_ends_with_the_runtime() {
    let root = TempDir::new().expect("a state root");
    let (heard, asked) = mpsc::channel();
    let line = || {
        let (ask, asked) = mpsc::channel();
        let (answers, receive) = mpsc::channel();
        (Questions { asked, answers }, ask, receive)
    };
    let (first, ask, receive) = line();
    let (second, again, after) = line();
    let gate = Arc::new(FakeGate {
        heard: Some(heard),
        devices: Mutex::new(VecDeque::from([first, second])),
        ..FakeGate::new()
    });
    let runtime = runs(&root, &gate);
    runtime.host.start_adb_gate_watch().expect("a watch");
    asked.recv_timeout(GATE_WAIT).expect("a question");
    runtime.host.start_adb_gate_watch().expect("the same one");
    let opens = || {
        runtime.state.open_count.load(Ordering::Acquire)
            + runtime.state.capture_open_count.load(Ordering::Acquire)
    };
    let before = opens();

    let query = |name: &str| {
        ask.send(AskedDevice::named(name).expect("a target"))
            .expect("a question");
        receive.recv_timeout(GATE_WAIT).expect("an answer")
    };
    const PHONE: &str = "TESTGATEPHONE1";
    const OTHER: &str = "TESTGATEPHONE2";
    let emulator = |port, state| {
        let resolved = fake_discovered_instance(runtime.instance, port);
        runtime
            .host
            .set_emulator_for_test("node.a", resolved.adb_endpoint().cloned(), state)
            .expect("the emulator");
    };
    assert_eq!(
        query(PHONE),
        DeviceOwnership::Unknown,
        "physical registration without an endpoint"
    );
    let paused = pause(&runtime.host, instance_scope("node.a"), 1_229);
    assert_eq!(paused.state(), RuntimeReceiptState::Completed, "{paused:?}");
    emulator(Some(16_512), EmulatorRunningState::observed(true, 1));
    assert_eq!(query("localhost:16512"), DeviceOwnership::Managed);
    assert_eq!(query(PHONE), DeviceOwnership::Unmanaged);
    emulator(Some(16_513), EmulatorRunningState::observed(true, 2));
    assert_eq!(query("127.0.0.1:16512"), DeviceOwnership::Unmanaged);
    assert_eq!(query("[::1]:16513"), DeviceOwnership::Managed);
    emulator(None, EmulatorRunningState::Unknown);
    assert_eq!(query("127.0.0.1:16513"), DeviceOwnership::Unknown);
    assert_eq!(query(PHONE), DeviceOwnership::Unmanaged);
    emulator(None, EmulatorRunningState::observed(false, 3));
    assert_eq!(query("127.0.0.1:16513"), DeviceOwnership::Unmanaged);

    let bind = |phone| {
        let endpoint = ResolvedAdbEndpoint::new("127.0.0.1", 0, true).with_handset(phone);
        runtime
            .host
            .replace_instance_endpoint_for_test(
                "node.a",
                Some(ResolvedInstanceEndpoint::Bound(endpoint)),
            )
            .expect("the handset");
    };
    bind(HandsetEndpoint::Unbound);
    assert_eq!(query(PHONE), DeviceOwnership::Unmanaged);
    bind(gate_398_rd1b::bound("node.a", PHONE));
    assert_eq!(query(PHONE), DeviceOwnership::Managed);
    assert_eq!(query(OTHER), DeviceOwnership::Unmanaged);
    bind(gate_398_rd1b::bound("node.a", OTHER));
    assert_eq!(query(PHONE), DeviceOwnership::Unmanaged);
    assert_eq!(query(OTHER), DeviceOwnership::Managed);
    bind(HandsetEndpoint::Ios(None));
    assert_eq!(query(OTHER), DeviceOwnership::Unmanaged);

    // A serial set directly in an entry takes precedence over its host and port.
    let serial = ResolvedAdbEndpoint::new("127.0.0.1", 16_512, true);
    runtime
        .host
        .replace_instance_endpoint_for_test("node.a", Some(ResolvedInstanceEndpoint::Bound(serial)))
        .expect("the explicit entry");
    assert_eq!(
        query(PHONE),
        DeviceOwnership::Unknown,
        "no address from the provider"
    );
    let explicit = ExternalRunnerDevice {
        adb_path: "neutral-adb".to_owned(),
        address: PHONE.to_owned(),
    };
    *runtime
        .state
        .external_runner_device
        .lock()
        .expect("a target") = Some(explicit);
    assert_eq!(query("127.0.0.1:16512"), DeviceOwnership::Unmanaged);
    assert_eq!(query(PHONE), DeviceOwnership::Managed);

    drop(ask);
    again
        .send(AskedDevice::named(PHONE).expect("a target"))
        .expect("a new line");
    assert_eq!(
        after.recv_timeout(GATE_WAIT).expect("an answer"),
        DeviceOwnership::Managed
    );
    let recorded = runtime.recorded();
    let [(severity, outcome)] = recorded.as_slice() else {
        panic!("one warning: {recorded:?}");
    };
    assert_eq!(*severity, EventSeverity::Warning);
    assert_eq!(outcome.code().as_str(), "adb_gate_registry_unavailable");
    assert_eq!(
        Value::Object(outcome.values().clone()),
        json!({"adb_gate_trouble": "silent"})
    );
    assert_eq!(opens(), before);
    drop(again);
    runtime.close();
}
