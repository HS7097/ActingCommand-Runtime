// SPDX-License-Identifier: AGPL-3.0-only

// Since 0.12.205 (contracts/device-binding.md, "Unbound handset"): a configuration with an Android
// handset the private binding file binds no device to starts, so this refusal is the one thing between
// the Runtime and a phone nobody said is ours. Each way in is asked on the registry actingd registers
// such a handset in, against a fake phone that counts: its adb is a batch file that writes each command
// it is given to a list, and the port of the handset's target a listener that takes each connection.
// Every test ends each entry with no command and no connection. Nothing here is a device.
// - `s2_e1_...`: the backend table itself, for every pair of touch and capture a handset may name:
//   each open, command and read is refused at `device_endpoint_unbound`, or answers that there is
//   nothing to reach. The same fake phone counts one command and one connection when it is reached: the
//   same handset bound, and a client of its port.
// - `s2_e2_...`: a host of that handset alone, a new one for each entry: the start, the automatic
//   emulator start, a self-check, a frame, a sequence of frames, a press under a lease, an
//   application command, the read of what is in front, a live window, a preview and its control, a
//   pause and its resume; then the close. None leaves the handset fenced.
// - `s2_e3_...`: a drill of the stuck-recovery ladder on the device itself, with a startup package for
//   its application rung: it ends exhausted.
// - `s2_e4_...`: a standby action due on a manual clock: the handset rests nothing and its stretch is
//   given up, no claim waiting.

use super::gate_369_s6c::{instance_scope, instance_status, of_request, pause, resume, send};
use super::gate_398_rd1b::bound;
use super::gate_479_f2::business_step;
use super::gate_526_a2::manifest;
use super::gate_idle2_auto_host::packs;
use super::gate_live_view_s2::{assert_refused, longest_lease, recovery_off};
use super::instance_workers::{ladder_finished, wait_until};
use super::*;
use crate::codes::{HostCode, HostLocation};
use crate::idle_action::IdlePlan;
use actingcommand_contract::{
    ApplicationPayload, EmulatorInstanceAction, LiveViewControlAction, LiveViewRequest,
    RecoveryDrillMode, RecoveryLadderOutcome,
};
use actingcommand_device::{
    AdbConfig, CaptureBackendChoice, CaptureBackendConfig, DeviceSerial, DeviceTarget,
    DisplayStreamSettings, MaaTouchConfig, TouchBackendChoice, TouchBackendConfig,
};
use std::io::ErrorKind;
use std::net::{Ipv4Addr, SocketAddr, TcpListener};

const PHONE: &str = "s2.phone";
/// The serial of the same handset once it is bound, a neutral fake of this module's own.
const SERIAL: &str = "TESTSERIAL0513205";
/// The manual clock's first Unix reading.
const NOW_UNIX_MS: u64 = 1_800_000_000_000;
const DAY_MS: u64 = 24 * 60 * 60 * 1_000;

/// The touch and the capture backends a handset's entry may name.
const TOUCHES: [TouchBackendChoice; 4] = [
    TouchBackendChoice::MaaTouch,
    TouchBackendChoice::Minitouch,
    TouchBackendChoice::AdbShellInput,
    TouchBackendChoice::Acipb,
];
const CAPTURES: [CaptureBackendChoice; 4] = [
    CaptureBackendChoice::Adb,
    CaptureBackendChoice::DroidcastRaw,
    CaptureBackendChoice::Scrcpy,
    CaptureBackendChoice::Acipb,
];

/// A phone that counts what reaches it: the commands given to its adb and the connections made to its
/// port.
struct FakePhone {
    folder: TempDir,
    listener: TcpListener,
}

impl FakePhone {
    fn new() -> Self {
        let folder = TempDir::new().expect("tempdir");
        // Each command becomes one line of the list beside the program; it answers `device`, as adb
        // does for the state of a phone that is there.
        fs::write(
            folder.path().join("adb.cmd"),
            "@echo off\r\n>>\"%~dp0calls.txt\" echo %*\r\necho device\r\nexit /b 0\r\n",
        )
        .expect("the phone's adb");
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("the phone's port");
        listener
            .set_nonblocking(true)
            .expect("a listener that never waits");
        Self { folder, listener }
    }

    fn address(&self) -> SocketAddr {
        self.listener.local_addr().expect("the phone's address")
    }

    /// The commands its adb was given so far, one line each.
    fn commands(&self) -> Vec<String> {
        match fs::read_to_string(self.folder.path().join("calls.txt")) {
            Ok(calls) => calls.lines().map(str::to_owned).collect(),
            Err(error) if error.kind() == ErrorKind::NotFound => Vec::new(),
            Err(error) => panic!("the list of commands: {error}"),
        }
    }

    /// How many connections were made to its port since the last look.
    fn connections(&self) -> usize {
        let mut taken = 0;
        loop {
            match self.listener.accept() {
                Ok(_) => taken += 1,
                Err(error) if error.kind() == ErrorKind::WouldBlock => return taken,
                Err(error) => panic!("the phone's port: {error}"),
            }
        }
    }

    #[track_caller]
    fn assert_untouched(&self, entry: &str) {
        assert_eq!(self.commands(), Vec::<String>::new(), "{entry}: commands");
        assert_eq!(self.connections(), 0, "{entry}: connections");
    }

    /// The registration of [`PHONE`] as `handset`, its adb and its target this phone's, as actingd
    /// registers a handset: an unbound one under the stand-in serial.
    fn registration(
        &self,
        id: InstanceId,
        handset: HandsetEndpoint,
        touch: TouchBackendChoice,
        capture: CaptureBackendChoice,
    ) -> ExecutionBackendRegistration {
        let serial = handset.binding().map_or_else(
            || DeviceSerial::unbound_handset(PHONE),
            |binding| binding.serial().clone(),
        );
        let target = DeviceTarget {
            host: Ipv4Addr::LOCALHOST.to_string(),
            serial: Some(serial),
            port: self.address().port(),
            connect: false,
        };
        let adb = AdbConfig {
            adb_path: self.folder.path().join("adb.cmd").display().to_string(),
            ..AdbConfig::default()
        };
        ExecutionBackendRegistration::new(
            PHONE,
            id,
            "neutral.application",
            TouchBackendConfig::new(adb.clone(), target.clone(), MaaTouchConfig::default())
                .with_requested(touch),
            CaptureBackendConfig::new(adb, target).with_requested(capture),
        )
        .expect("handset registration")
        .with_handset(handset)
    }

    /// The registry of [`PHONE`] alone, bound to nothing, on adb's own touch and capture.
    fn unbound(&self, id: InstanceId) -> ExecutionBackendRegistry {
        ExecutionBackendRegistry::new([self.registration(
            id,
            HandsetEndpoint::Unbound,
            TouchBackendChoice::AdbShellInput,
            CaptureBackendChoice::Adb,
        )])
        .expect("the registry")
    }
}

/// `answered` is the refusal of a handset bound to nothing, by its stage.
#[track_caller]
fn assert_unbound<T>(answered: DeviceResult<T>, entry: &str) {
    let Err(refused) = answered else {
        panic!("{entry}: went through");
    };
    assert_eq!(
        refused.diagnostic().map(|diagnostic| diagnostic.stage()),
        Some(HostLocation::DeviceEndpointUnbound.location()),
        "{entry}: {refused:?}"
    );
}

#[test]
fn s2_e1_no_entry_of_the_backend_table_reaches_a_handset_nothing_binds() {
    let phone = FakePhone::new();
    let id = instance_id();
    for touch in TOUCHES {
        for capture in CAPTURES {
            let pair = format!("{} with {}", touch.as_str(), capture.as_str());
            let registry = ExecutionBackendRegistry::new([phone.registration(
                id,
                HandsetEndpoint::Unbound,
                touch,
                capture,
            )])
            .expect("the registry");
            assert_unbound(registry.open_input(PHONE), &pair);
            assert_unbound(registry.open_capture(PHONE, None), &pair);
            assert!(
                matches!(registry.open_nemu_session(PHONE, None), Ok(None)),
                "{pair}: no paired session"
            );
            let witness = business_step(id);
            for action in [
                ApplicationLifecycleAction::Launch,
                ApplicationLifecycleAction::Stop,
                ApplicationLifecycleAction::Restart,
            ] {
                assert_unbound(registry.control_application(&witness, PHONE, action), &pair);
            }
            assert_unbound(registry.probe_adb_baseline(PHONE), &pair);
            assert_unbound(
                registry.probe_adb_baseline_until(PHONE, unreached_deadline(), &|| false),
                &pair,
            );
            assert_unbound(registry.observe_foreground_application(PHONE), &pair);
            assert_unbound(registry.observe_window_focus(PHONE), &pair);
            assert!(registry.reconnect_handset(PHONE).is_err(), "{pair}");
            let mut given = false;
            let shelled = registry
                .with_handset_state(PHONE, &mut |_, _| given = true)
                .expect("no device state to read");
            assert!(!shelled && !given, "{pair}: a shell on the handset");
            assert!(
                registry.external_runner_device(PHONE).is_none(),
                "{pair}: an external program is given nothing to reach"
            );
            let settings = DisplayStreamSettings {
                video_bit_rate: 1_000_000,
                max_fps: 30,
            };
            assert!(
                matches!(
                    registry.open_display_stream(PHONE, None, &settings, &|| false),
                    Ok(None)
                ),
                "{pair}: a stream for the live views"
            );
            assert!(
                matches!(registry.open_device_link_watch(), Ok(None)),
                "{pair}: a watch of the phones' links"
            );
            assert!(
                registry
                    .control_instance(PHONE, EmulatorInstanceAction::Start)
                    .is_err(),
                "{pair}"
            );
            assert!(registry.read_instance_state(PHONE).is_err(), "{pair}");
            phone.assert_untouched(&pair);
        }
    }

    // The same phone counts what does reach it.
    let registry = ExecutionBackendRegistry::new([phone.registration(
        id,
        bound(PHONE, SERIAL),
        TouchBackendChoice::AdbShellInput,
        CaptureBackendChoice::Adb,
    )])
    .expect("the registry");
    registry
        .probe_adb_baseline(PHONE)
        .expect("the bound phone answers its state");
    let commands = phone.commands();
    assert_eq!(commands.len(), 1, "{commands:?}");
    assert!(
        commands[0].contains(SERIAL) && commands[0].contains("get-state"),
        "{commands:?}"
    );
    let _client = TcpStream::connect(phone.address()).expect("a client of the port");
    assert_eq!(phone.connections(), 1);
}

/// Whether a record of `receipt`'s request says that its failure arose at the refusal of a handset
/// bound to nothing.
fn recorded_unbound(host: &RuntimeHost, receipt: &RuntimeReceipt) -> bool {
    of_request(host, receipt.request_id()).iter().any(|event| {
        let detail = match event.payload() {
            EventPayload::Capture(CapturePayload::Failed(failed))
            | EventPayload::Input(InputPayload::Failed(failed))
            | EventPayload::Application(ApplicationPayload::Failed(failed)) => failed.detail(),
            _ => None,
        };
        detail.is_some_and(|detail| detail.stage() == HostLocation::DeviceEndpointUnbound.as_str())
    })
}

/// One entry of a started host: it asks it of [`PHONE`] and checks the answer.
type Ask = fn(&RuntimeHost);

fn automatic_start(host: &RuntimeHost) {
    assert_eq!(
        host.enqueue_emulator_autostart()
            .expect("the configured starts"),
        0,
        "a handset has no emulator to start"
    );
}

fn self_check(host: &RuntimeHost) {
    let checked = send(
        host,
        RuntimeOperation::SelfCheckInstance {
            instance_alias: PHONE.to_owned(),
            accept_name: None,
        },
        5_131,
    );
    let Some(RuntimeResult::InstanceSelfChecked { selfcheck, .. }) = checked.result() else {
        panic!("a self-check: {checked:?}");
    };
    assert!(
        !selfcheck.capture.ok && !selfcheck.touch.ok,
        "{selfcheck:?}"
    );
}

fn one_frame(host: &RuntimeHost) {
    let observed = send(
        host,
        RuntimeOperation::ObserveReadonly {
            instance_alias: PHONE.to_owned(),
        },
        5_132,
    );
    assert!(observed.result().is_none(), "{observed:?}");
    assert!(recorded_unbound(host, &observed), "{observed:?}");
}

fn frames(host: &RuntimeHost) {
    let captured = send(
        host,
        RuntimeOperation::CaptureSequence {
            instance_alias: PHONE.to_owned(),
            spec: CaptureSequenceSpec::new(2, 0).expect("a sequence of two"),
        },
        5_133,
    );
    assert!(captured.result().is_none(), "{captured:?}");
}

fn press(host: &RuntimeHost) {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let lease = send(
        host,
        RuntimeOperation::acquire_lease(PHONE, ids.mint_holder_id().expect("holder")),
        5_134,
    );
    let Some(RuntimeResult::LeaseGranted { token }) = lease.result() else {
        panic!("a lease: {lease:?}");
    };
    let pressed = send(
        host,
        RuntimeOperation::Input {
            token: token.clone(),
            action: InputAction::Tap { x: 1, y: 1 },
            frame: None,
        },
        5_134,
    );
    assert_eq!(pressed.state(), RuntimeReceiptState::Failed, "{pressed:?}");
    assert!(recorded_unbound(host, &pressed), "{pressed:?}");
}

fn application(host: &RuntimeHost) {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let launched = send(
        host,
        RuntimeOperation::application_lifecycle(
            PHONE,
            ids.mint_holder_id().expect("holder"),
            ApplicationLifecycleAction::Launch,
        ),
        5_135,
    );
    assert!(launched.result().is_none(), "{launched:?}");
    assert!(recorded_unbound(host, &launched), "{launched:?}");
}

fn front(host: &RuntimeHost) {
    let read = send(
        host,
        RuntimeOperation::ForegroundView {
            instance_alias: PHONE.to_owned(),
        },
        5_136,
    );
    assert_eq!(
        (read.state(), read.outcome().code().as_str()),
        (
            RuntimeReceiptState::Failed,
            HostCode::ApplicationForegroundUnknown.as_str()
        ),
        "{read:?}"
    );
}

/// An open of a view of [`PHONE`]'s device of `request`.
fn open_view(host: &RuntimeHost, request: LiveViewRequest) -> RuntimeReceipt {
    send(
        host,
        RuntimeOperation::OpenLiveView {
            instance_alias: PHONE.to_owned(),
            request,
        },
        5_137,
    )
}

fn live_window(host: &RuntimeHost) {
    let window = LiveViewRequest {
        window_for: Some(instance_status(host, PHONE).instance_id()),
        ..longest_lease()
    };
    assert_refused(&open_view(host, window), "live_view_unsupported");
}

/// A preview shows the frames others take, so it opens; nothing is taken for it, and no person gets
/// the phone through it.
fn preview(host: &RuntimeHost) {
    let opened = open_view(host, longest_lease());
    let Some(RuntimeResult::LiveViewOpened { opened }) = opened.result() else {
        panic!("a preview: {opened:?}");
    };
    let view_id = opened.view_id;
    let taken = send(
        host,
        RuntimeOperation::LiveViewControl {
            instance_alias: PHONE.to_owned(),
            view_id,
            action: LiveViewControlAction::TakeOver {},
        },
        5_137,
    );
    assert_refused(&taken, "live_view_control_invalid");
    let closed = send(host, RuntimeOperation::CloseLiveView { view_id }, 5_137);
    assert_eq!(closed.state(), RuntimeReceiptState::Completed, "{closed:?}");
}

fn pause_and_resume(host: &RuntimeHost) {
    let paused = pause(host, instance_scope(PHONE), 5_138);
    assert_eq!(paused.state(), RuntimeReceiptState::Completed, "{paused:?}");
    let resumed = resume(host, instance_scope(PHONE), 5_138);
    let Some(RuntimeResult::SchedulingResumed {
        selfcheck: Some(selfcheck),
        ..
    }) = resumed.result()
    else {
        panic!("a resume with its reconnect: {resumed:?}");
    };
    assert!(
        !selfcheck.capture.ok && !selfcheck.touch.ok,
        "{selfcheck:?}"
    );
}

#[test]
fn s2_e2_no_request_reaches_a_handset_nothing_binds() {
    let entries: [(&str, Ask); 10] = [
        ("the automatic emulator start", automatic_start),
        ("a self-check", self_check),
        ("one frame", one_frame),
        ("a sequence of frames", frames),
        ("a press", press),
        ("an application command", application),
        ("what is in front", front),
        ("a live window", live_window),
        ("a preview and its control", preview),
        ("a pause and its resume", pause_and_resume),
    ];
    for (entry, ask) in entries {
        // A host of its own, so that no entry is refused for what the one before it left.
        let phone = FakePhone::new();
        let root = TempDir::new().expect("tempdir");
        let host = RuntimeHost::start(
            config(&root)
                .with_emulator_autostart(vec![PHONE.to_owned()])
                .with_stuck_recovery(recovery_off(&[PHONE])),
            Arc::new(phone.unbound(instance_id())),
        )
        .expect("the start goes on without the phone");
        phone.assert_untouched("the start");
        ask(&host);
        phone.assert_untouched(entry);
        assert!(
            instance_status(&host, PHONE).resource_fence().is_none(),
            "{entry}: a refusal fences nothing"
        );
        assert!(
            host.fatal_error().expect("runtime health").is_none(),
            "{entry}"
        );
        host.close().expect("close host");
        phone.assert_untouched(&format!("{entry}, then the close"));
    }
}

/// A startup package of the neutral game, written into `root`.
fn startup_package(root: &TempDir) -> BTreeMap<String, ContainedTaskRequest> {
    let path = root.path().join("s2-startup-package.zip");
    fs::write(&path, neutral_contained_task_package(true)).expect("write startup package");
    let request = ContainedTaskRequest::new(path.to_string_lossy().into_owned())
        .and_then(|request| request.with_response_deadline_ms(60_000))
        .expect("startup package request");
    BTreeMap::from([(PHONE.to_owned(), request)])
}

#[test]
fn s2_e3_a_recovery_ladder_does_not_reach_a_handset_nothing_binds() {
    let phone = FakePhone::new();
    let root = TempDir::new().expect("tempdir");
    let host = RuntimeHost::start(
        config(&root).with_startup_packages(startup_package(&root)),
        Arc::new(phone.unbound(instance_id())),
    )
    .expect("the start goes on without the phone");
    phone.assert_untouched("the start");

    let drilled = send(
        &host,
        RuntimeOperation::DrillRecoveryLadder {
            instance_alias: PHONE.to_owned(),
            mode: RecoveryDrillMode::Device,
        },
        5_139,
    );
    let Some(RuntimeResult::RecoveryLadderDrillQueued { drill }) = drilled.result() else {
        panic!("a drill: {drilled:?}");
    };
    wait_until("the ladder's end and its release", || {
        ladder_finished(&of_request(&host, drill.ladder_request_id)).is_some()
            && host
                .instance_claims_for_test(PHONE)
                .expect("instance claims")
                .0
                .is_none()
    });
    let records = of_request(&host, drill.ladder_request_id);
    let (_, ladder_result, _) = ladder_finished(&records).expect("the ladder's end");
    assert_eq!(ladder_result, RecoveryLadderOutcome::Exhausted);
    phone.assert_untouched("the recovery ladder");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
    phone.assert_untouched("the close");
}

#[test]
fn s2_e4_a_standby_action_does_not_reach_a_handset_nothing_binds() {
    let phone = FakePhone::new();
    let root = TempDir::new().expect("tempdir");
    let id = instance_id();
    let host = RuntimeHost::start(
        config(&root)
            .with_runtime_clock(Arc::new(ManualRuntimeClock::new(NOW_UNIX_MS, 0)))
            .with_stuck_recovery(recovery_off(&[PHONE]))
            .with_startup_packages(startup_package(&root))
            .with_standard_packs_root(Some(packs(root.path(), true)))
            .with_config_manifest(manifest(id, "return_home", &serde_json::json!({}))),
        Arc::new(phone.unbound(id)),
    )
    .expect("the start goes on without the phone");

    // Its next task a day away, the handset would rest now.
    host.check_idle_instances_with_identities_for_test(
        &BTreeMap::from([(
            PHONE.to_owned(),
            IdlePlan {
                evaluated_at_unix_ms: NOW_UNIX_MS,
                due_now: false,
                next_wake_unix_ms: Some(NOW_UNIX_MS + DAY_MS),
                reading_due_unix_ms: None,
            },
        )]),
        &BTreeMap::from([(PHONE.to_owned(), ("neutral".to_owned(), "test".to_owned()))]),
    )
    .expect("the idle check");
    assert!(
        host.idle_rested_for_test(PHONE).expect("the idle planner"),
        "the stretch is given up"
    );
    assert_eq!(
        host.instance_claims_for_test(PHONE)
            .expect("instance claims"),
        (None, Vec::new()),
        "no claim of a rest"
    );
    phone.assert_untouched("the standby action");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
    phone.assert_untouched("the close");
}
