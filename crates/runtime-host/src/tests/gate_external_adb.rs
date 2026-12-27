// SPDX-License-Identifier: AGPL-3.0-only

//! Since 0.12.194 (`contracts/linear-steps.md`, "External steps", "The adb guard"; the owner's ruling
//! of 12-27: an external program does not touch adb): the host's half. The process tree is a fake
//! that starts nothing and notes what it was asked to start; the adb server is a fake that answers
//! the processes a test gives it, in order; the guard is a file of a few bytes in a temporary
//! install root, listed with its digest as the Tools' manifest lists the real one. No adb, no
//! device, no program and no port of this machine is reached.

use super::instance_workers::all_events;
use super::*;
use crate::host::external_adb::{
    AdbServerEnd, AdbServerWatch, adb_server_untold, guard_environment, handed_device,
    read_refusals, settled_disposition, without_own_adb,
};
use crate::host::external_step::{
    Filled, LendDevice, LentEnd, LentStep, ProbeKeeper, ProbeWriter, ProxyDenied, ProxyFrame,
    ProxyService, ProxyStep, StepDisposition, fill_argument, run_lent_step, run_proxy_step,
};
use actingcommand_contract::external_adb::{
    ADB_GUARD_ADB_ENV, ADB_GUARD_DEVICE_ENV, ADB_GUARD_FILE, ADB_GUARD_REFUSALS_ENV,
    ADB_GUARD_SERVER_PORT_ENV, AdbRefusal, RefusedAdbCommand, adb_guard_path,
};
use actingcommand_contract::external_proxy::{
    self as proxy, DeviceAccess, Hello, ProbeLevel, ServerState,
};
use actingcommand_contract::outcome::{Code, FileState, Outcome};
use actingcommand_contract::{ExternalProbeLevel, RuntimePayload};
use actingcommand_device::{
    AdbServerProcess, AdbServerSystem, ProcessTreeChannelPipes, ProcessTreeStart,
    ProcessTreeStartError, ProcessTreeStartFailure, ProcessTreeSystem, StartedProcessTree,
};
use actingcommand_execution_kernel::{
    ExecutionKernelCode, ExternalArgument, ExternalRunStage, ExternalRunnerDevice,
    ExternalStepAnswer,
};
use serde_json::json;
use std::cell::RefCell;

const RUNNER: &str = "neutral_runner";
const ADDRESS: &str = "127.0.0.1:16384";
const NONCE: &str = "0123456789abcdef0123456789abcdef";

/// An install root under `root` whose Tools hold an adb guard and list it with its digest; its path.
pub(super) fn installed_adb_guard(root: &Path) -> PathBuf {
    let install_root = root.join("adb-guard-install");
    let tools = install_root.join("tools");
    fs::create_dir_all(&tools).expect("the tools' folder");
    let guard = b"no program";
    fs::write(tools.join(ADB_GUARD_FILE), guard).expect("the guard's file");
    let manifest = json!({"files": [
        {"path": "platform-tools/adb.exe", "size_bytes": 1, "sha256": "0".repeat(64)},
        {"path": ADB_GUARD_FILE, "size_bytes": guard.len(),
         "sha256": format!("{:x}", Sha256::digest(guard))},
    ]});
    fs::write(tools.join("BUILD-MANIFEST.json"), manifest.to_string()).expect("the manifest");
    install_root
}

/// The instance's own adb, an absolute path of no program, and its device.
fn own_device() -> ExternalRunnerDevice {
    let adb = std::env::temp_dir().join("own-tools").join("adb.exe");
    ExternalRunnerDevice {
        adb_path: adb.to_str().expect("a text path").to_owned(),
        address: ADDRESS.to_owned(),
    }
}

/// What a start was asked for: its arguments and its own variables.
type Asked = (Vec<String>, Vec<(String, String)>);

/// A system that starts nothing and notes what it was asked to start.
#[derive(Default)]
struct Noting(RefCell<Vec<Asked>>);

impl ProcessTreeSystem for Noting {
    fn may_leave_own_job(&self) -> bool {
        true
    }

    fn start(
        &self,
        start: &ProcessTreeStart<'_>,
    ) -> Result<StartedProcessTree, ProcessTreeStartError> {
        self.0
            .borrow_mut()
            .push((start.arguments.to_vec(), start.environment.to_vec()));
        Err(ProcessTreeStartError {
            failure: ProcessTreeStartFailure::Unsupported,
            process_left: false,
        })
    }

    fn channel(
        &self,
        _input: Box<dyn Write + Send>,
        _output: Box<dyn std::io::Read + Send>,
    ) -> Box<dyn ProcessTreeChannelPipes> {
        unreachable!("nothing started")
    }

    fn now(&self) -> Duration {
        Duration::ZERO
    }

    fn pause(&self, _duration: Duration) {}
}

struct NoLend;

impl LendDevice for NoLend {
    type Failure = ();

    fn lend(&mut self) -> Result<(), ()> {
        unreachable!("nothing started")
    }
}

struct NoRequests;

impl ProxyService for NoRequests {
    type Failure = ();

    fn capture(&mut self) -> Result<ProxyFrame, ProxyDenied<()>> {
        unreachable!("nothing started")
    }

    fn input(&mut self, _action: InputAction) -> Result<(), ProxyDenied<()>> {
        unreachable!("nothing started")
    }

    fn application(&mut self, _action: ApplicationLifecycleAction) -> Result<(), ProxyDenied<()>> {
        unreachable!("nothing started")
    }
}

struct NoLines;

impl ProbeWriter for NoLines {
    type Failure = ();

    fn line(&mut self, _line: &[u8]) -> Result<(), ()> {
        unreachable!("nothing started")
    }
}

fn greeting(device_access: DeviceAccess) -> (ServerState, proxy::WireFrame) {
    ServerState::open(Hello {
        protocol: proxy::PROTOCOL,
        nonce: NONCE.to_owned(),
        device_access,
        probe: ProbeLevel::Off,
        device: (device_access == DeviceAccess::Proxy).then(|| NONCE.to_owned()),
    })
    .expect("the greeting")
}

/// What one read of the adb server answers: its process, none, or the system's error.
pub(super) type ServerRead = Result<Option<AdbServerProcess>, u32>;

/// The adb server's process at each read of it, in order.
pub(super) struct Servers(std::sync::Mutex<VecDeque<ServerRead>>);

impl Servers {
    pub(super) fn reads(reads: impl IntoIterator<Item = ServerRead>) -> Self {
        Self(std::sync::Mutex::new(reads.into_iter().collect()))
    }
}

impl AdbServerSystem for Servers {
    fn listening(&self, port: u16) -> ServerRead {
        assert_eq!(port, 5037);
        self.0
            .lock()
            .expect("the reads")
            .pop_front()
            .expect("no more reads than the test gives")
    }
}

pub(super) fn server(process_id: u32, created: u64) -> Option<AdbServerProcess> {
    Some(AdbServerProcess {
        process_id,
        created: Some(created),
    })
}

/// Every adb a program is handed is the guard, never the instance's own: the placeholder
/// `{adb_path}`; an argument that is that path by itself or behind a `=`, in whatever case and
/// spelling, as the configuration's fixed ones may be. Everything else is handed as it is.
#[test]
fn every_adb_an_external_program_is_handed_is_the_guard() {
    let root = TempDir::new().expect("tempdir");
    let guard_path = adb_guard_path(&installed_adb_guard(root.path()));
    let guard = guard_path.to_str().expect("a text path");
    let own = own_device();
    let device = handed_device(&own, guard);
    let fill = |argument: &ExternalArgument| {
        fill_argument(argument, Some(&device), root.path(), &|_| None)
    };
    assert_eq!(
        fill(&ExternalArgument::AdbPath),
        Filled::Value(guard.to_owned())
    );
    assert_eq!(
        fill(&ExternalArgument::DeviceAddress),
        Filled::Value(ADDRESS.to_owned())
    );

    let handed = |argument: &str| without_own_adb(argument.to_owned(), &own.adb_path, guard);
    assert_eq!(handed(&own.adb_path), guard);
    assert_eq!(handed(&own.adb_path.to_ascii_uppercase()), guard);
    assert_eq!(handed(&own.adb_path.replace('\\', "/")), guard);
    assert_eq!(
        handed(&format!("--adb={}", own.adb_path)),
        format!("--adb={guard}")
    );
    for other in ["--fast", "adb", "", "stage_7"] {
        assert_eq!(handed(other), other);
    }
    // An adb the instance names without a folder is no path an argument could be.
    assert_eq!(without_own_adb("adb".to_owned(), "adb", guard), "adb");
}

/// The process a `lent` step starts has the guard's four variables, the instance's own adb among
/// them, and the guard as its adb argument; the one a `proxy` step starts has none.
#[test]
fn a_lent_program_starts_with_the_guards_variables_and_a_proxy_one_with_none() {
    let own = own_device();
    let folder = std::env::temp_dir().join("external-step");
    let program = folder.join("runner.exe");
    let now_unix_ms = || 0_u64;
    let mut keeper = ProbeKeeper::new(
        ExternalProbeLevel::Off,
        1,
        1 << 20,
        NoLines,
        &now_unix_ms,
        None,
    );
    let second = Duration::from_secs(1);
    let environment = guard_environment(&own, 5037, "refusals.txt");
    let system = Noting::default();

    let (server, hello) = greeting(DeviceAccess::Lent);
    let lent = run_lent_step(
        &system,
        LentStep {
            program: &program,
            arguments: &["guard".to_owned()],
            directory: &folder,
            environment: &environment,
            limit: second,
            handshake: second,
            server,
            greeting: hello,
        },
        &|| false,
        &mut NoLend,
        &mut keeper,
        (),
    );
    assert!(matches!(lent.end, LentEnd::SpawnFailed(_)));
    let (server, hello) = greeting(DeviceAccess::Proxy);
    let proxied = run_proxy_step(
        &system,
        ProxyStep {
            program: &program,
            arguments: &[],
            directory: &folder,
            limit: second,
            handshake: second,
            capture_interval: second,
            server,
            greeting: hello,
        },
        &|| false,
        &mut NoRequests,
        &mut keeper,
        (),
    );
    assert!(matches!(proxied.end, LentEnd::SpawnFailed(_)));

    let asked = system.0.into_inner();
    let [(_, lent), (_, proxied)] = asked.as_slice() else {
        panic!("two starts: {asked:?}");
    };
    let of = |name: &str| {
        lent.iter()
            .find(|(given, _)| given == name)
            .map(|(_, value)| value.as_str())
    };
    assert_eq!(lent.len(), 4);
    assert_eq!(of(ADB_GUARD_ADB_ENV), Some(own.adb_path.as_str()));
    assert_eq!(of(ADB_GUARD_DEVICE_ENV), Some(ADDRESS));
    assert_eq!(of(ADB_GUARD_SERVER_PORT_ENV), Some("5037"));
    assert_eq!(of(ADB_GUARD_REFUSALS_ENV), Some("refusals.txt"));
    assert!(proxied.is_empty(), "{proxied:?}");
}

/// The daemon's log: the outcomes the host hands its reporter.
#[derive(Default)]
pub(super) struct DaemonLines(std::sync::Mutex<Vec<Outcome>>);

impl RuntimeDaemonReporter for DaemonLines {
    fn fatal_latched(&self, _outcome: &Outcome) {}

    fn step_skipped(&self, _outcome: &Outcome) {}

    fn warning_recorded(&self, outcome: &Outcome) {
        self.0.lock().expect("daemon log").push(outcome.clone());
    }
}

impl DaemonLines {
    /// How many of the lines say `code`.
    pub(super) fn count(&self, code: impl Into<Code>) -> usize {
        let code = code.into();
        self.0
            .lock()
            .expect("daemon log")
            .iter()
            .filter(|outcome| outcome.is(code))
            .count()
    }
}

/// The host's records of code `code`: each its severity and its outcome.
fn told(host: &RuntimeHost, code: HostCode) -> Vec<(EventSeverity, Outcome)> {
    all_events(host)
        .iter()
        .filter_map(|event| match event.payload() {
            EventPayload::Runtime(RuntimePayload::Failed(record))
                if record.outcome().code().as_str() == code.as_str() =>
            {
                Some((event.severity(), record.outcome().clone()))
            }
            _ => None,
        })
        .collect()
}

/// A host whose daemon's log is `log`.
fn host_with_log(root: &TempDir, log: &Arc<DaemonLines>) -> RuntimeHost {
    RuntimeHost::start(
        config(root).with_daemon_reporter(Arc::clone(log) as Arc<dyn RuntimeDaemonReporter>),
        Arc::new(FakeProvider::one(
            "node.a",
            instance_id(),
            Arc::new(FakeState::default()),
        )),
    )
    .expect("runtime host")
}

/// What the guard refused is told once the step ended: one warning for each command and class with
/// how often, in the ledger and in the daemon's log, and its file is taken away. A line that is none
/// of the guard's counts for nothing. The step's own end stays as it was; one of which nothing was
/// refused, over the same adb server, tells nothing at all.
#[test]
fn what_the_guard_refused_is_told_with_its_count_and_fails_nothing() {
    let root = TempDir::new().expect("tempdir");
    let log = Arc::new(DaemonLines::default());
    let host = host_with_log(&root, &log);
    let refusals = root.path().join("adb-guard-nonce.txt");
    let refused = |word, refusal| RefusedAdbCommand { word, refusal };
    let kill = refused("kill-server", AdbRefusal::CommandNotAllowed);
    let shell = refused("shell", AdbRefusal::DeviceNotLent);
    fs::write(
        &refusals,
        [
            kill.line(),
            shell.line(),
            "a program's own text\n".to_owned(),
            kill.line(),
        ]
        .concat(),
    )
    .expect("the guard's file");
    assert_eq!(
        read_refusals(&refusals).expect("the file"),
        BTreeMap::from([(kill, 2), (shell, 1)])
    );

    let own = StepDisposition::Answer(ExternalStepAnswer::Exited { exit_code: 0 });
    let servers = Servers::reads([Ok(server(7, 1)), Ok(server(7, 1))]);
    let watch = AdbServerWatch::begin(&servers, 5037).expect("the server");
    let settled = host
        .settle_step_adb_for_test(RUNNER, own, &watch, &refusals)
        .expect("settle the step");
    assert_eq!(settled, (own, None), "a refusal fails nothing");
    assert!(!refusals.exists(), "the step's file is taken away");

    let warnings = told(&host, HostCode::ExternalAdbCommandRefused);
    let values = warnings
        .iter()
        .map(|(severity, outcome)| {
            assert_eq!(*severity, EventSeverity::Warning);
            assert_eq!(outcome.value("external_runner"), Some(&json!(RUNNER)));
            ["subcommand", "adb_refusal", "count"].map(|key| outcome.value(key).cloned())
        })
        .collect::<Vec<_>>();
    assert_eq!(
        values,
        [
            [
                Some(json!("kill-server")),
                Some(json!("command_not_allowed")),
                Some(json!(2)),
            ],
            [
                Some(json!("shell")),
                Some(json!("device_not_lent")),
                Some(json!(1)),
            ],
        ]
    );
    assert_eq!(log.count(HostCode::ExternalAdbCommandRefused), 2);

    let servers = Servers::reads([Ok(server(7, 1)), Ok(server(7, 1))]);
    let watch = AdbServerWatch::begin(&servers, 5037).expect("the server");
    let settled = host
        .settle_step_adb_for_test(RUNNER, own, &watch, &refusals)
        .expect("settle the step");
    assert_eq!(settled, (own, None));
    assert_eq!(told(&host, HostCode::ExternalAdbCommandRefused).len(), 2);
    assert!(told(&host, HostCode::ExternalAdbServerChanged).is_empty());
    assert_eq!(log.count(HostCode::ExternalAdbCommandRefused), 2);
    assert_eq!(log.count(HostCode::ExternalAdbServerChanged), 0);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close runtime host");
}

/// Another process where the adb server was, one of the same id made later, and none: the step
/// fails with `external_adb_server_changed`, an error in the ledger and in the daemon's log naming
/// the process it was and the one there now, and the Runtime goes on. A step that a stop of its run
/// ended keeps that end; the change is told all the same.
#[test]
fn another_adb_server_after_the_step_fails_it() {
    let root = TempDir::new().expect("tempdir");
    let log = Arc::new(DaemonLines::default());
    let host = host_with_log(&root, &log);
    let refusals = root.path().join("adb-guard-nonce.txt");
    let exited = StepDisposition::Answer(ExternalStepAnswer::Exited { exit_code: 0 });
    let changed = HostCode::ExternalAdbServerChanged;
    for (told_so_far, (own, after, process_id)) in [
        (exited, server(8, 2), Some(8)),
        (exited, server(7, 2), Some(7)),
        (exited, None, None),
        (
            StepDisposition::Answer(ExternalStepAnswer::TimedOut),
            None,
            None,
        ),
        (StepDisposition::Stopped, None, None),
    ]
    .into_iter()
    .enumerate()
    {
        let servers = Servers::reads([Ok(server(7, 1)), Ok(after)]);
        let watch = AdbServerWatch::begin(&servers, 5037).expect("the server");
        let settled = host
            .settle_step_adb_for_test(RUNNER, own, &watch, &refusals)
            .expect("settle the step");
        if own == StepDisposition::Stopped {
            assert_eq!(settled, (own, None));
        } else {
            assert_eq!(
                settled,
                (
                    StepDisposition::AdbServerChanged {
                        replaced: 7,
                        process_id,
                    },
                    Some(changed.as_str())
                )
            );
        }
        let records = told(&host, changed);
        assert_eq!(records.len(), told_so_far + 1);
        let (severity, outcome) = &records[told_so_far];
        assert_eq!(*severity, EventSeverity::Error);
        assert_eq!(outcome.value("external_runner"), Some(&json!(RUNNER)));
        assert_eq!(outcome.value("replaced_pid"), Some(&json!(7)));
        assert_eq!(
            outcome.value("pid"),
            process_id.map(|process_id| json!(process_id)).as_ref()
        );
        assert_eq!(log.count(changed), told_so_far + 1);
    }
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close runtime host");
}

/// The reads of the server: the same process is no change, whatever its creation time says when it
/// was not read; a read that fails before the step is its caller's to refuse, after it the step's
/// failure, which names the stage and the error; a step with no server before it watches nothing.
/// A failure at that stage, before the program or after it, is one that holds the task; at another
/// stage, or without one, it is none.
#[test]
fn a_server_that_cannot_be_read_is_said() {
    let exited = StepDisposition::Answer(ExternalStepAnswer::Exited { exit_code: 0 });
    let end = |before, after| {
        let servers = Servers::reads([Ok(before), after]);
        AdbServerWatch::begin(&servers, 5037)
            .expect("the first read")
            .end()
    };
    let unread = Some(AdbServerProcess {
        process_id: 7,
        created: None,
    });
    assert_eq!(end(server(7, 1), Ok(server(7, 1))), AdbServerEnd::Same);
    assert_eq!(end(server(7, 1), Ok(unread)), AdbServerEnd::Same);
    assert_eq!(settled_disposition(exited, AdbServerEnd::Same), exited);

    let failed = end(server(7, 1), Err(5));
    assert_eq!(failed, AdbServerEnd::Unread { os_error: 5 });
    assert_eq!(
        settled_disposition(exited, failed),
        StepDisposition::Answer(ExternalStepAnswer::WaitFailed {
            stage: ExternalRunStage::AdbServer,
            os_error: Some(5),
            io_kind: None,
        })
    );
    assert_eq!(
        AdbServerWatch::begin(&Servers::reads([Err(5)]), 5037).err(),
        Some(5)
    );
    let none = Servers::reads([Ok(None)]);
    let watch = AdbServerWatch::begin(&none, 5037).expect("the first read");
    assert!(!watch.found());
    assert_eq!(watch.end(), AdbServerEnd::Same);

    for code in [
        ExecutionKernelCode::ExternalRunSpawnFailed,
        ExecutionKernelCode::ExternalRunWaitFailed,
    ] {
        let at = |stage: ExternalRunStage| {
            adb_server_untold(&Outcome::new(code).external_run_stage(stage))
        };
        assert!(at(ExternalRunStage::AdbServer), "{code:?}");
        assert!(!at(ExternalRunStage::AdbGuard), "{code:?}");
        assert!(!at(ExternalRunStage::Create), "{code:?}");
        assert!(!adb_server_untold(&Outcome::new(code)), "{code:?}");
    }
}

/// The guard as a run's question and the step read it, each time anew: the installed one passes
/// and is handed without the `\\?\` of a canonical path; one of other bytes is `sha256_mismatch`,
/// a manifest that does not list it `unreadable`, a guard that is gone `missing`, and so it is for a
/// Runtime that runs from no install root. (That each of these refuses the run before any layer is
/// the kernel's `a_missing_adb_guard_refuses_the_run_before_any_capture`.)
#[test]
fn the_guard_is_ready_only_as_the_tools_list_it() {
    let root = TempDir::new().expect("tempdir");
    let other = TempDir::new().expect("tempdir");
    let install_root = installed_adb_guard(other.path());
    let canonical = fs::canonicalize(&install_root).expect("the install root");
    let host = |config: RuntimeHostConfig| {
        RuntimeHost::start(
            config,
            Arc::new(FakeProvider::one(
                "node.a",
                instance_id(),
                Arc::new(FakeState::default()),
            )),
        )
        .expect("runtime host")
    };
    let running = host(config(&root).with_adb_guard_root(&canonical));
    let guard = || running.adb_guard_for_test().expect("the host");
    let ready = guard().expect("the installed guard");
    assert!(ready.ends_with(ADB_GUARD_FILE), "{ready}");
    assert!(!ready.starts_with(r"\\?\"), "{ready}");
    assert!(Path::new(&ready).is_file());

    let file = adb_guard_path(&install_root);
    fs::write(&file, b"another").expect("another guard");
    assert_eq!(guard(), Err(FileState::Sha256Mismatch));
    fs::write(&file, b"no program").expect("the guard again");
    assert_eq!(guard().as_deref(), Ok(ready.as_str()));
    let manifest = install_root.join("tools").join("BUILD-MANIFEST.json");
    fs::write(&manifest, json!({"files": []}).to_string()).expect("a manifest without it");
    assert_eq!(guard(), Err(FileState::Unreadable));
    fs::rename(&file, file.with_extension("aside")).expect("the guard gone");
    assert_eq!(guard(), Err(FileState::Missing));
    running.close().expect("close runtime host");

    let elsewhere = TempDir::new().expect("tempdir");
    let without = host(config(&elsewhere));
    assert_eq!(
        without.adb_guard_for_test().expect("the host"),
        Err(FileState::Missing)
    );
    without.close().expect("close runtime host");
}
