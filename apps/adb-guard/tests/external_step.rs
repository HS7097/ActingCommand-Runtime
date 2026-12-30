// SPDX-License-Identifier: AGPL-3.0-only

//! Since 0.12.194 (`contracts/linear-steps.md`, "External steps", "The adb guard"): the whole way from
//! a package's external step to adb and back. A Runtime host runs a package whose second step hands
//! its instance to an external program (`actingcommand-adb-guard-fake-runner`), a real process in the
//! host's own process tree, over the line protocol; the program runs the adb it was handed, which is
//! the guard installed in a temporary install root, and the guard runs the instance's own, which is
//! `actingcommand-adb-guard-fake-adb`. The instance is the test's own, its screen a page that follows
//! what was done to it; the adb server is a socket the test listens on, read by the system's own
//! table, on the port the Runtime was told at its start (since 0.12.195, `adb_gate.server_port`). Since
//! 0.12.198 the Runtime keeps an adb gate, the test's own, which never answers. No adb, no device, no adb
//! server and no gate is reached.

#![cfg(windows)]

use actingcommand_adb_gate_link::{
    AdbGateTrouble, Answer, Ask, DeviceQueries, HeldLoan, KeptGate, Loan, Trouble,
};
use actingcommand_contract::external_adb::{ADB_GUARD_FILE, adb_guard_path};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    ApplicationLifecycleAction, BackendOpenEntry, CaptureExtent, CaptureFrameTransform,
    CaptureGeometry, CaptureGeometryObservation, CaptureGeometrySource, CaptureRotation,
    CaptureRotationObservation, CaptureRotationSource, CaptureWmSizeKind, ConfigParameter,
    ConfigParameterSource, ContainedTaskRequest, EventActor, EventSource, FactScalar, FencedWrite,
    IdentifierIssuer, InstanceId, RuntimeConfigManifest, RuntimeReceiptState,
};
use actingcommand_device::{
    CaptureBackend, CaptureBackendName, DeviceCloseAuthority, DeviceError,
    DeviceResourceCloseOutcome, DeviceResult, Frame, FrameMemoryBudget, InputBackend,
    OpenedBackend, PixelFormat, use_adb_server_port,
};
use actingcommand_runtime_client::{RuntimeChannel, RuntimeClient, RuntimeClientConfig};
use actingcommand_runtime_host::{
    ExecutionBackendProvider, ExternalRunnerDevice, ForegroundApplicationObservation,
    ResolvedExecutionInstance, RuntimeDaemonReporter, RuntimeHost, RuntimeHostConfig,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime};
use tempfile::TempDir;

const ALIAS: &str = "node.a";
const RUNNER: &str = "neutral_runner";
/// The device the step lends, as adb names it.
const LENT: &str = "127.0.0.1:16384";
const APPLICATION: &str = "neutral.application";
const FAKE_ADB: &str = env!("CARGO_BIN_EXE_actingcommand-adb-guard-fake-adb");
/// adb's variables as a person's shell may have left them to the Runtime's process.
const INHERITED: [(&str, &str); 5] = [
    ("ANDROID_SERIAL", "SERIAL01"),
    ("ADB_SERVER_SOCKET", "tcp:10.0.0.9:5037"),
    ("ANDROID_ADB_SERVER_ADDRESS", "10.0.0.9"),
    ("ANDROID_ADB_SERVER_PORT", "5038"),
    ("ADB_REJECT_KILL_SERVER", "0"),
];

/// The instance's screen: `home` (a red first pixel) until something was tapped, `list` (a white
/// one) from then on, and `done` (a blue one) once the external program wrote what it saw.
struct Screen {
    tapped: AtomicBool,
    seen: PathBuf,
}

impl Screen {
    fn first_pixel(&self) -> [u8; 3] {
        if self.seen.exists() {
            [0, 0, 255]
        } else if self.tapped.load(Ordering::Acquire) {
            [255, 255, 255]
        } else {
            [255, 0, 0]
        }
    }
}

struct Touch(Arc<Screen>);

impl InputBackend for Touch {
    fn tap(&mut self, _witness: &FencedWrite, _x: i32, _y: i32) -> DeviceResult<()> {
        self.0.tapped.store(true, Ordering::Release);
        Ok(())
    }

    fn long_tap(
        &mut self,
        _witness: &FencedWrite,
        _x: i32,
        _y: i32,
        _duration_ms: u64,
    ) -> DeviceResult<()> {
        Err(DeviceError::fatal("the package taps alone"))
    }

    fn swipe(
        &mut self,
        _witness: &FencedWrite,
        _x1: i32,
        _y1: i32,
        _x2: i32,
        _y2: i32,
        _duration_ms: u64,
    ) -> DeviceResult<()> {
        Err(DeviceError::fatal("the package taps alone"))
    }

    fn key(&mut self, _witness: &FencedWrite, _key: &str) -> DeviceResult<()> {
        Err(DeviceError::fatal("the package taps alone"))
    }

    fn text(&mut self, _witness: &FencedWrite, _text: &str) -> DeviceResult<()> {
        Err(DeviceError::fatal("the package taps alone"))
    }

    fn reset(&mut self, _witness: &FencedWrite) -> DeviceResult<()> {
        Ok(())
    }

    fn close_once(
        &mut self,
        _authority: DeviceCloseAuthority,
    ) -> DeviceResult<DeviceResourceCloseOutcome> {
        Ok(DeviceResourceCloseOutcome::confirmed(1))
    }
}

struct Capture(Arc<Screen>);

/// The display of the test's instance, two pixels wide; `frame_transform` for a frame of it.
fn geometry(frame_transform: Option<CaptureFrameTransform>) -> CaptureGeometryObservation {
    let extent = CaptureExtent::new(2, 1).expect("a positive extent");
    CaptureGeometryObservation::Observed(CaptureGeometry {
        backend: CaptureBackendName::AdbScreencap,
        source: CaptureGeometrySource::AdbDefaultDisplay {
            serial: LENT.to_owned(),
            wm_extent: extent,
            wm_size_kind: CaptureWmSizeKind::Unlabelled,
        },
        logical_display_extent: extent,
        rotation: CaptureRotationObservation::Observed {
            rotation: CaptureRotation::R0,
            source: CaptureRotationSource::DumpsysDisplayOrientation,
        },
        sampled_at: SystemTime::now(),
        frame_transform,
        safe_insets: None,
    })
}

impl CaptureBackend for Capture {
    fn capture(&mut self) -> DeviceResult<Frame> {
        let pixels = [self.0.first_pixel(), [0, 255, 0]].concat();
        let mut frame = Frame::from_pixels(
            2,
            1,
            pixels,
            PixelFormat::Rgb8,
            CaptureBackendName::AdbScreencap,
        )?;
        frame.geometry = geometry(Some(CaptureFrameTransform::Identity));
        Ok(frame)
    }

    fn observe_geometry(&mut self, _deadline: Instant) -> DeviceResult<CaptureGeometryObservation> {
        Ok(geometry(None))
    }

    fn close_once(
        &mut self,
        _authority: DeviceCloseAuthority,
    ) -> DeviceResult<DeviceResourceCloseOutcome> {
        Ok(DeviceResourceCloseOutcome::confirmed(1))
    }
}

/// The provider of the one instance, whose own adb is the fake one.
struct Provider {
    instance_id: InstanceId,
    screen: Arc<Screen>,
}

impl ExecutionBackendProvider for Provider {
    fn instance_aliases(&self) -> Vec<String> {
        vec![ALIAS.to_owned()]
    }

    fn resolve(&self, instance_alias: &str) -> Option<ResolvedExecutionInstance> {
        (instance_alias == ALIAS).then(|| ResolvedExecutionInstance::new(self.instance_id, LENT))
    }

    fn open_input(
        &self,
        _instance_alias: &str,
    ) -> DeviceResult<OpenedBackend<Box<dyn InputBackend>>> {
        let touch: Box<dyn InputBackend> = Box::new(Touch(Arc::clone(&self.screen)));
        Ok(OpenedBackend::unobserved(touch, BackendOpenEntry::Input))
    }

    fn open_capture(
        &self,
        _instance_alias: &str,
        _memory: Option<&FrameMemoryBudget>,
    ) -> DeviceResult<OpenedBackend<Box<dyn CaptureBackend>>> {
        let capture: Box<dyn CaptureBackend> = Box::new(Capture(Arc::clone(&self.screen)));
        Ok(OpenedBackend::unobserved(
            capture,
            BackendOpenEntry::Capture,
        ))
    }

    fn observe_foreground_application(
        &self,
        _instance_alias: &str,
    ) -> DeviceResult<ForegroundApplicationObservation> {
        Ok(ForegroundApplicationObservation {
            foreground: Some(APPLICATION.to_owned()),
            foreground_user: None,
            assigned: APPLICATION.to_owned(),
            assigned_user: None,
        })
    }

    fn assigned_application_id(&self, _instance_alias: &str) -> Option<String> {
        Some(APPLICATION.to_owned())
    }

    fn external_runner_device(&self, _instance_alias: &str) -> Option<ExternalRunnerDevice> {
        Some(ExternalRunnerDevice {
            adb_path: FAKE_ADB.to_owned(),
            address: LENT.to_owned(),
        })
    }

    fn control_application(
        &self,
        _witness: &FencedWrite,
        _instance_alias: &str,
        _action: ApplicationLifecycleAction,
    ) -> DeviceResult<()> {
        Err(DeviceError::fatal("the package controls no application"))
    }
}

/// The daemon's log: the warnings the host hands it.
#[derive(Default)]
struct DaemonLog(Mutex<Vec<Outcome>>);

impl RuntimeDaemonReporter for DaemonLog {
    fn fatal_latched(&self, _outcome: &Outcome) {}

    fn step_skipped(&self, _outcome: &Outcome) {}

    fn warning_recorded(&self, outcome: &Outcome) {
        self.0
            .lock()
            .expect("the daemon's log")
            .push(outcome.clone());
    }
}

impl DaemonLog {
    /// The lines whose code begins with `external_`, each its code and its values.
    fn external(&self) -> Vec<(String, Value)> {
        self.of("external_")
    }

    /// The lines whose code begins with `family`, each its code and its values.
    fn of(&self, family: &str) -> Vec<(String, Value)> {
        self.0
            .lock()
            .expect("the daemon's log")
            .iter()
            .filter(|outcome| outcome.code().as_str().starts_with(family))
            .map(|outcome| {
                (
                    outcome.code().as_str().to_owned(),
                    Value::Object(outcome.values().clone()),
                )
            })
            .collect()
    }
}

/// The gate the Runtime keeps, which gives no answer; what it was to be told of each step.
#[derive(Default)]
struct SilentGate(Mutex<Vec<Loan>>);

impl KeptGate for SilentGate {
    fn ask(&self, _ask: Ask) -> Result<Answer, Trouble> {
        Err(Trouble::of(AdbGateTrouble::Silent))
    }

    fn lend(&self, loan: &Loan) -> Result<Box<dyn HeldLoan>, Trouble> {
        self.0.lock().expect("the loans").push(loan.clone());
        Err(Trouble::of(AdbGateTrouble::Silent))
    }

    fn device_queries(&self) -> Result<Box<dyn DeviceQueries>, Trouble> {
        Err(Trouble::of(AdbGateTrouble::Silent))
    }
}

/// An install root under `root` whose Tools hold the guard this test was built with, listed with its
/// digest as the Tools' manifest lists it.
fn install_guard(root: &Path) -> PathBuf {
    let install_root = root.join("install");
    let guard = adb_guard_path(&install_root);
    let tools = guard.parent().expect("the tools' folder");
    fs::create_dir_all(tools).expect("the tools' folder");
    fs::copy(env!("CARGO_BIN_EXE_actingcommand-adb-guard"), &guard).expect("the guard");
    let bytes = fs::read(&guard).expect("the guard's bytes");
    let manifest = json!({"files": [{
        "path": ADB_GUARD_FILE,
        "size_bytes": bytes.len(),
        "sha256": format!("{:x}", Sha256::digest(&bytes)),
    }]});
    fs::write(tools.join("BUILD-MANIFEST.json"), manifest.to_string()).expect("the manifest");
    install_root
}

/// The configuration that names the external runner, attached to the one instance, its adb and its
/// device the step's arguments.
fn configuration() -> RuntimeConfigManifest {
    let program = Path::new(env!("CARGO_BIN_EXE_actingcommand-adb-guard-fake-runner"));
    let runners = json!({RUNNER: {
        "home": program.parent().expect("the program's folder"),
        "instance": ALIAS,
        "program": program,
        "max_ms": 30_000,
        "device_access": "lent",
    }});
    RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters: vec![ConfigParameter {
            key: "external_runners".to_owned(),
            value: FactScalar::String(runners.to_string()),
            source: ConfigParameterSource::Explicit,
            settable: false,
        }],
    }
}

/// Writes at `directory` a `linear_steps` source package of three pages: `open` taps from `home`
/// into `list`, and `run` hands the instance to the external runner, which leaves it on `done`.
fn write_package(directory: &Path) {
    let size = json!({"width": 2, "height": 1});
    let control = json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": "neutral.adb.guard",
        "execution_mode": "linear_steps",
        "game": "neutral",
        "server": "test",
        "resolution": size,
        "entry_task_id": "task",
        "capture_interval_ms": 50,
        "step_timeout_ms": 5_000,
        "timeout_ms": 50_000,
        "max_steps": 2
    });
    let probe = |id: &str, expected: [u8; 3]| {
        json!({"id": id,
               "region": {"mode": "rect", "rect": {"x": 0, "y": 0, "width": 1, "height": 1}},
               "expected": expected})
    };
    let after = |page: &str| json!({"page_id": page, "timeout_ms": 2_000});
    let task = json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "locale": "en-US",
        "goal": "the adb of an external step",
        "coordinate_space": size,
        "defaults": {"template_threshold": 0.9, "color_max_distance": 0.0},
        "color_probes": [
            probe("first_red", [255, 0, 0]),
            probe("first_white", [255, 255, 255]),
            probe("first_blue", [0, 0, 255])
        ],
        "page_rules": {
            "home": {"required": ["first_red"]},
            "list": {"required": ["first_white"]},
            "done": {"required": ["first_blue"]}
        },
        "entry_page": "home",
        "target_page": "done",
        "max_steps": 2,
        "scheduling_outcome": {"mappings": [
            {"outcome_key": "task_done", "effect": "no_designated_effect",
             "terminal_pages": ["done"]}
        ]},
        "operations": [
            {"id": "open", "from": "home", "to": "list",
             "click": {"kind": "point", "x": 1, "y": 0},
             "unguarded_trusted_coordinate": true,
             "expect_after": after("list")},
            {"id": "run", "from": "list", "to": "done",
             "external": {"runner": RUNNER, "max_ms": 30_000,
                          "args": ["{adb_path}", "{device_address}", "{work_dir}"]},
             "expect_after": after("done")}
        ]
    });
    for (path, value) in [
        ("control.json", control),
        (
            "resources/operations/resources.json",
            json!({"schema_version": "1.0", "resources": [], "resource_count": 0}),
        ),
        ("resources/operations/task/task.json", task),
    ] {
        let path = directory.join(path);
        fs::create_dir_all(path.parent().expect("a file's folder")).expect("the package's folder");
        fs::write(path, value.to_string()).expect("the package's file");
    }
}

// The run completes over its external step. The program was handed the guard, never the instance's
// own adb; the command the guard allows reached that adb, with the Runtime's server's port, and its
// answer and exit code came back to the program; the two `kill-server` never did, and ended with 1;
// and what was refused is one warning in the daemon's log with the command, its class and its count,
// the guard's file taken away. The adb server is the same process throughout, so nothing else is
// said. Since 0.12.195: the port the Runtime uses, another than adb's own, reaches the guard's adb
// alone; of adb's variables the external program is given none, whatever the Runtime's process
// inherited, and that process's own are as they were. Since 0.12.198: the gate was to be told the one
// device the step lends and the job its program runs in, which is the job the system says it runs in, asked
// as the gate asks; and that the gate does not answer stops nothing of all this: it is one warning of the
// step's, with why.
#[test]
fn an_external_step_runs_adb_through_the_guard_and_its_refusals_come_back() {
    for (name, value) in INHERITED {
        // SAFETY: the one test of this program, before it starts any thread.
        unsafe { std::env::set_var(name, value) };
    }
    let folder = TempDir::new().expect("a temporary folder");
    let state_root = folder.path().join("state");
    let work_dir = state_root
        .join("private")
        .join("external-runners")
        .join(RUNNER);
    let install_root = install_guard(folder.path());
    let package = folder.path().join("package");
    write_package(&package);
    let server = TcpListener::bind(("127.0.0.1", 0)).expect("a local listener");
    let port = server.local_addr().expect("its address").port();
    use_adb_server_port(port);
    let log = Arc::new(DaemonLog::default());
    let gate = Arc::new(SilentGate::default());
    let instance_id = *IdentifierIssuer::new()
        .expect("an identifier issuer")
        .mint_instance_id()
        .expect("an instance id")
        .transport();
    let host = RuntimeHost::start(
        RuntimeHostConfig::new(&state_root, b"adb-guard-external-step-salt")
            .with_config_manifest(configuration())
            .with_adb_guard_root(&install_root)
            .with_adb_gate(Arc::clone(&gate) as Arc<dyn KeptGate>)
            .with_daemon_reporter(Arc::clone(&log) as Arc<dyn RuntimeDaemonReporter>),
        Arc::new(Provider {
            instance_id,
            screen: Arc::new(Screen {
                tapped: AtomicBool::new(false),
                seen: work_dir.join("seen.txt"),
            }),
        }),
    )
    .expect("the Runtime host starts");
    let client = RuntimeClient::connect(RuntimeClientConfig::new(
        &state_root,
        RuntimeChannel::Cli,
        EventActor::Cli,
        EventSource::Cli,
    ))
    .expect("the client connects");
    let request = ContainedTaskRequest::new(package.to_str().expect("a text path"))
        .expect("the run's request");
    let ran = client
        .run_contained_task(ALIAS, request)
        .unwrap_or_else(|error| panic!("the run fails: {error:#?}\n{:#?}", log.external()));
    assert_eq!(ran.receipt().state(), RuntimeReceiptState::Completed);

    let lent = gate.0.lock().expect("the loans").clone();
    let [Loan { job, device }] = lent.as_slice() else {
        panic!("one step: {lent:?}");
    };
    assert_eq!(device.as_deref(), Some(LENT));
    let guard = adb_guard_path(&install_root);
    let allowed = format!("-s {LENT} shell getprop tool");
    assert_eq!(
        fs::read_to_string(work_dir.join("seen.txt")).expect("what the program saw"),
        format!(
            "handed {}\ngiven []\nin the step's job Ok(Some({job}))\n\
             kill-server ended Some(1) said \"\"\n\
             {allowed} ended Some(0) said {:?}\nkill-server ended Some(1) said \"\"\n",
            guard.display(),
            format!("ran {allowed}\n"),
        )
    );
    assert_eq!(
        fs::read_to_string(work_dir.join("adb.log")).expect("the instance's own adb ran"),
        format!(
            "{allowed} | ANDROID_SERIAL= ADB_SERVER_SOCKET= ANDROID_ADB_SERVER_ADDRESS= \
             ANDROID_ADB_SERVER_PORT={port} ADB_REJECT_KILL_SERVER=1\n"
        )
    );
    for (name, value) in INHERITED {
        assert_eq!(std::env::var(name).as_deref(), Ok(value), "{name}");
    }
    let told = log.external();
    let [(code, values)] = told.as_slice() else {
        panic!("one line of the external step: {told:#?}");
    };
    assert_eq!(code, "external_adb_command_refused");
    assert_eq!(
        *values,
        json!({
            "pack_operation_id": "run",
            "external_runner": RUNNER,
            "subcommand": "kill-server",
            "adb_refusal": "command_not_allowed",
            "count": 2,
        })
    );
    assert_eq!(
        log.of("adb_gate_"),
        [(
            "adb_gate_step_untold".to_owned(),
            json!({
                "adb_gate_trouble": "silent",
                "pack_operation_id": "run",
                "external_runner": RUNNER,
            })
        )]
    );
    let left = fs::read_dir(&work_dir)
        .expect("the working directory")
        .map(|entry| entry.expect("its entry").file_name())
        .filter(|name| name.to_string_lossy().starts_with("adb-guard-"))
        .collect::<Vec<_>>();
    assert!(left.is_empty(), "the guard's file is taken away: {left:?}");

    drop(client);
    assert!(host.fatal_error().expect("the host's health").is_none());
    host.close().expect("the host closes");
}
