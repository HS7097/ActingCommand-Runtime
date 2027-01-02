// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #479 G3 (0.12.116; brief rd-1123/brief-479-ios-group-g3g7.md; design
// rd-1123/design-ios-group-1201.md sections 1 and 4; contracts/device-binding.md, "An iOS
// handset", "The application in front"; contracts/device-group.md, "The switch before a run"):
// three bound iOS handsets A, B and D of one device group on one phone (one key), on the
// registry's own registrations, each of its own application; A has no startup package. The host
// is handed the member → device key map and the group's name as the assembly builds them. `acib`
// is scripted behind the one launcher the members share: every `acib front` answers the next
// scripted line, every other command answers itself as `acib` answers it on success. The scripted
// child's time is its own, so no clock is read here. The key is a neutral fake; no identifier of a
// phone exists anywhere here.
//
// - g3_h1: with A's application in front, the switch before A's run asks `acib front` of A's
//   bundle once, stops nothing and runs no startup package, though A has none; with it behind, the
//   switch fails at `startup_package` (`startup_package_missing`) before any stop.
// - g3_h2: B's launch with B behind stops A and D, then launches B; a tap on B after it reads the
//   interface's orientation before it presses, and (since 0.12.196) not what is in front.
// - g3_h3: B's launch when `acib front` cannot tell stops every other member, as the switch does
//   when an Android device reports no member's package in front; with B in front of the other
//   shape, a second read of the portrait shape tells it, and nothing is stopped.
// - g3_h4 (Workflow #437 LADDER-FRONT, 0.12.205): the look the recovery ladder takes before its
//   return-home package runs on a member: only `in_front`, of either shape, is its own application;
//   left behind is not in front, and no answer is told apart from it, neither a failure. It asks
//   nothing else of the phone.

use super::gate_369_s6c::send;
use super::gate_479_f3a::{SALT, answer, bound_ios, picture, probed};
use super::*;
use crate::codes::HostCode;
use crate::host::OwnFront;
use actingcommand_contract::{InputFrameReference, InstanceStuckRecovery};
use actingcommand_device::{
    AcibBounds, AcibCaptureSource, AcibCommand, AcibKeySalt, AcibLauncher, AcibProcess, AdbConfig,
    CaptureBackendChoice, CaptureBackendConfig, DeviceResourceCloseOutcome, DeviceSerial,
    DeviceTarget, IosFrontProblem, IosFrontUnknown, MaaTouchConfig, TouchBackendChoice,
    TouchBackendConfig,
};
use serde_json::json;
use std::io::Read;
use std::sync::Mutex;

const A: &str = "neutral.iphone-a";
const B: &str = "neutral.iphone-b";
const D: &str = "neutral.iphone-d";
const GROUP: &str = "device.iphone";
const APP_A: &str = "neutral.member.a";
const APP_B: &str = "neutral.member.b";
const APP_D: &str = "neutral.member.d";
/// The time the run asks to keep on the key after the switch.
const AFTER_MS: u64 = 60_000;

/// `acib front`'s answer `in_front`, the interface landscape with the home button on the right.
const IN_FRONT: &str = "{\"command\":\"front\",\"device\":3,\"front\":\"in_front\",\"interface\":{\"via\":\"springboard\",\"orientation\":\"landscape_right\"}}";
/// `acib front`'s answer `in_front`, the interface upright.
const IN_FRONT_PORTRAIT: &str = "{\"command\":\"front\",\"device\":3,\"front\":\"in_front\",\"interface\":{\"via\":\"springboard\",\"orientation\":\"portrait\"}}";
/// `acib front`'s answer of an application left behind another.
const SUSPENDED: &str =
    "{\"command\":\"front\",\"device\":3,\"front\":\"not_in_front\",\"mismatch\":\"suspended\"}";
/// `acib front`'s answer of an application that does not run.
const NOT_RUNNING: &str =
    "{\"command\":\"front\",\"device\":3,\"front\":\"not_in_front\",\"mismatch\":\"not_running\"}";
/// `acib front`'s answer of an interface of the other shape.
const OTHER_SHAPE: &str = "{\"command\":\"front\",\"device\":3,\"front\":\"not_in_front\",\"mismatch\":\"orientation_differs\"}";
/// `acib front`'s answer when the application's state was not heard (status 1).
const UNHEARD: &str =
    "{\"command\":\"front\",\"device\":3,\"front\":\"unknown\",\"problem\":\"state_not_heard\"}";
const STOPPED: &str = "{\"command\":\"stop\",\"device\":3,\"via\":\"appservice\",\"signal\":\"kill\",\"installed\":true,\"was_running\":true,\"running\":false}";
const LAUNCHED: &str = "{\"command\":\"launch\",\"device\":3,\"via\":\"appservice\",\"relaunch\":false,\"installed\":true,\"pid\":2358}";
const TURNED: &str = "{\"command\":\"orientation\",\"device\":3,\"candidates\":[{\"via\":\"springboard\",\"orientation\":\"landscape_right\"}]}";
const TAPPED: &str = "{\"command\":\"tap\",\"device\":3,\"gesture\":{\"cleared\":true,\"pressed\":true,\"reports\":1,\"ended\":\"completed\",\"released\":true}}";
const RELEASED: &str = "{\"command\":\"release\",\"device\":3,\"cleared\":true,\"stream\":{\"start_sent\":true,\"stopped\":true}}";

/// `text` as `acib`'s one line.
fn line(text: &str) -> Vec<u8> {
    format!("{text}\n").into_bytes()
}

/// The value of `flag` in `arguments`.
fn value_of<'a>(arguments: &'a [String], flag: &str) -> Option<&'a str> {
    arguments
        .windows(2)
        .find(|pair| pair[0] == flag)
        .map(|pair| pair[1].as_str())
}

/// The scripted `acib` of the one phone the members share.
#[derive(Default)]
struct Phone {
    /// The answers of `acib front`, in turn, each with whether it ended with status 0.
    fronts: Mutex<VecDeque<(Vec<u8>, bool)>>,
    /// The arguments of every child, in turn.
    arguments: Mutex<Vec<Vec<String>>>,
}

impl Phone {
    fn with(fronts: Vec<(&str, bool)>) -> Arc<Self> {
        Arc::new(Self {
            fronts: Mutex::new(
                fronts
                    .into_iter()
                    .map(|(text, success)| (line(text), success))
                    .collect(),
            ),
            ..Self::default()
        })
    }

    /// Each child but the screenshots, the input's probes and the releases, in turn: its verb, then
    /// its `--bundle` and its `--expect` where it names them.
    fn steps(&self) -> Vec<String> {
        self.arguments
            .lock()
            .expect("arguments")
            .iter()
            .filter(|arguments| {
                !matches!(
                    arguments.first().map(String::as_str),
                    Some("screenshot" | "hid-probe" | "release")
                )
            })
            .map(|arguments| {
                let mut step = arguments.first().cloned().unwrap_or_default();
                for flag in ["--bundle", "--expect"] {
                    if let Some(value) = value_of(arguments, flag) {
                        step.push(' ');
                        step.push_str(value);
                    }
                }
                step
            })
            .collect()
    }
}

impl AcibLauncher for Phone {
    fn launch(&self, command: &AcibCommand) -> std::io::Result<Box<dyn AcibProcess>> {
        self.arguments
            .lock()
            .expect("arguments")
            .push(command.arguments.clone());
        let verb = command
            .arguments
            .first()
            .map(String::as_str)
            .unwrap_or_default();
        let (output, success) = match verb {
            "front" => self
                .fronts
                .lock()
                .expect("fronts")
                .pop_front()
                .expect("a scripted answer for every acib front"),
            "screenshot" => (answer(&picture([10, 20, 30, 40, 50, 60])), true),
            "hid-probe" => (probed().output, true),
            "stop" => (line(STOPPED), true),
            "launch" => (line(LAUNCHED), true),
            "orientation" => (line(TURNED), true),
            "tap" => (line(TAPPED), true),
            "release" => (line(RELEASED), true),
            other => panic!("no acib {other} is expected"),
        };
        Ok(Box::new(Answered { output, success }))
    }
}

/// A child that ended at once with its answer.
struct Answered {
    output: Vec<u8>,
    success: bool,
}

impl AcibProcess for Answered {
    fn output(&mut self) -> Option<Box<dyn Read + Send>> {
        Some(Box::new(Cursor::new(std::mem::take(&mut self.output))))
    }

    fn errors(&mut self) -> Option<Box<dyn Read + Send>> {
        Some(Box::new(Cursor::new(Vec::new())))
    }

    fn ended(&mut self) -> std::io::Result<Option<bool>> {
        Ok(Some(self.success))
    }

    fn elapsed(&self) -> Duration {
        Duration::ZERO
    }

    fn pause(&mut self, _span: Duration) -> std::io::Result<()> {
        Ok(())
    }

    fn end(&mut self) -> DeviceResult<DeviceResourceCloseOutcome> {
        Ok(DeviceResourceCloseOutcome::confirmed(1))
    }
}

/// The registration of the bound iOS handset `alias` of `application`, as actingd registers one
/// (stand-in backends that open nothing), on the phone's key, its `acib` the phone's.
fn member(
    alias: &str,
    instance: InstanceId,
    application: &str,
    phone: &Arc<Phone>,
) -> ExecutionBackendRegistration {
    let target = DeviceTarget {
        serial: Some(DeviceSerial::unbound_handset(alias)),
        port: 0,
        connect: false,
        ..DeviceTarget::default()
    };
    let adb = AdbConfig {
        adb_path: "neutral-adb".to_owned(),
        ..AdbConfig::default()
    };
    let launcher: Arc<Phone> = Arc::clone(phone);
    let source = AcibCaptureSource::new(
        Some(std::env::current_exe().expect("an existing file as the program")),
        AcibKeySalt::new(SALT),
    )
    .with_bounds(AcibBounds {
        wait: Duration::from_millis(100),
        ..AcibBounds::runtime()
    })
    .with_launcher(launcher);
    ExecutionBackendRegistration::new(
        alias,
        instance,
        application,
        TouchBackendConfig::new(adb.clone(), target.clone(), MaaTouchConfig::default())
            .with_requested(TouchBackendChoice::AdbShellInput),
        CaptureBackendConfig::new(adb, target).with_requested(CaptureBackendChoice::Adb),
    )
    .expect("handset registration")
    .with_handset(bound_ios())
    .with_ios_capture(source)
}

/// The host of the group A, B and D on one phone whose `acib front` answers `fronts` in turn; no
/// stuck-recovery ladder climbs.
fn group(root: &TempDir, fronts: Vec<(&str, bool)>) -> (RuntimeHost, Arc<Phone>) {
    let phone = Phone::with(fronts);
    let members = [(A, APP_A), (B, APP_B), (D, APP_D)];
    let ids = members.map(|_| instance_id());
    let device = ids.iter().copied().min().expect("three members");
    let registry = ExecutionBackendRegistry::new(
        members
            .iter()
            .zip(ids)
            .map(|((alias, application), id)| member(alias, id, application, &phone)),
    )
    .expect("the registry");
    let host = RuntimeHost::start(
        config(root)
            .with_stuck_recovery(
                members
                    .iter()
                    .map(|(alias, _)| {
                        (
                            (*alias).to_owned(),
                            InstanceStuckRecovery {
                                enabled: false,
                                cooldown_secs: 600,
                            },
                        )
                    })
                    .collect(),
            )
            .with_device_keys(ids.iter().map(|id| (*id, device)).collect())
            .with_device_group_names(
                members
                    .iter()
                    .map(|(alias, _)| ((*alias).to_owned(), GROUP.to_owned()))
                    .collect(),
            ),
        Arc::new(registry),
    )
    .expect("the group's host");
    (host, phone)
}

/// A person's launch of `alias`'s application on `connection`, completed.
fn launch(host: &RuntimeHost, alias: &str, connection: u64) {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let launched = send(
        host,
        RuntimeOperation::application_lifecycle(
            alias,
            ids.mint_holder_id().expect("holder"),
            ApplicationLifecycleAction::Launch,
        ),
        connection,
    );
    assert_eq!(
        launched.state(),
        RuntimeReceiptState::Completed,
        "{launched:?}"
    );
}

/// `steps` are `before`, then a stop of A's and of D's application in either order (the members'
/// id order), then `after`.
#[track_caller]
fn assert_others_stopped(steps: &[String], before: &[String], after: &[String]) {
    assert_eq!(steps.len(), before.len() + 2 + after.len(), "{steps:?}");
    assert_eq!(&steps[..before.len()], before, "{steps:?}");
    let stopped = steps[before.len()..before.len() + 2]
        .iter()
        .cloned()
        .collect::<BTreeSet<_>>();
    assert_eq!(
        stopped,
        BTreeSet::from([format!("stop {APP_A}"), format!("stop {APP_D}")]),
        "{steps:?}"
    );
    assert_eq!(&steps[before.len() + 2..], after, "{steps:?}");
}

/// The contract's step 1 on iOS: A's application in front, the switch before A's run reads `acib
/// front` of A's bundle once (`--expect landscape`) and does nothing more, though A has no startup
/// package: no stop, no launch, no startup run. Behind, the switch needs A's startup package and
/// fails at `startup_package` with `startup_package_missing` before any stop.
#[test]
fn g3_h1_a_member_in_front_switches_nothing_and_needs_no_startup_package() {
    let root = TempDir::new().expect("tempdir");
    let (host, phone) = group(&root, vec![(IN_FRONT, true), (SUSPENDED, true)]);
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let connection = ConnectionId::new(4910).expect("connection");
    let acquire = runtime_request(
        &ids,
        RuntimeOperation::acquire_lease(A, ids.mint_holder_id().expect("holder")),
    );
    let granted = host
        .process_request_for_test(&acquire, connection)
        .expect("A's lease");
    let Some(RuntimeResult::LeaseGranted { token }) = granted.result() else {
        panic!("A's lease: {granted:?}");
    };
    let token = token.clone();

    let switched = host
        .switch_application(&acquire, &token, connection, AFTER_MS)
        .expect("no Runtime failure")
        .expect("A in front");
    assert_eq!(
        switched,
        ApplicationSwitch {
            front: Some(APP_A.to_owned()),
            stopped: Vec::new(),
            started: false,
        }
    );
    assert_eq!(phone.steps(), [format!("front {APP_A} landscape")]);

    let failed = host
        .switch_application(&acquire, &token, connection, AFTER_MS)
        .expect("no Runtime failure")
        .expect_err("behind, A's switch needs its startup package");
    assert_eq!(
        failed.code(),
        HostCode::ApplicationSwitchFailed.as_str(),
        "{failed:?}"
    );
    let outcome = failed.outcome();
    assert_eq!(outcome.value("alias"), Some(&json!(A)), "{outcome:?}");
    assert_eq!(
        outcome.value("application_switch_step"),
        Some(&json!("startup_package")),
        "{outcome:?}"
    );
    assert_eq!(
        outcome.value("failure_code"),
        Some(&json!(HostCode::StartupPackageMissing.as_str())),
        "{outcome:?}"
    );
    assert_eq!(
        outcome.value("application_id"),
        Some(&json!(APP_A)),
        "{outcome:?}"
    );
    assert_eq!(
        phone.steps(),
        [
            format!("front {APP_A} landscape"),
            format!("front {APP_A} landscape"),
        ],
        "nothing stopped or started"
    );
    let released = send(&host, RuntimeOperation::ReleaseLease { token }, 4910);
    assert_eq!(released.state(), RuntimeReceiptState::Completed);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

/// B behind A (`suspended`): B's launch reads `acib front` of B's bundle, stops A's and D's
/// applications (no member's package is known in front), then launches B's. A tap on B after it
/// reads the interface's orientation for its frame before it presses, and asks nothing of B's bundle
/// again (since 0.12.196): the switch's reading is not the input's.
#[test]
fn g3_h2_a_member_behind_stops_the_others_then_starts_and_only_then_takes_input() {
    let root = TempDir::new().expect("tempdir");
    let (host, phone) = group(&root, vec![(SUSPENDED, true)]);
    launch(&host, B, 4920);
    assert_others_stopped(
        &phone.steps(),
        &[format!("front {APP_B} landscape")],
        &[format!("launch {APP_B}")],
    );

    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let leased = send(
        &host,
        RuntimeOperation::acquire_lease(B, ids.mint_holder_id().expect("holder")),
        4921,
    );
    let Some(RuntimeResult::LeaseGranted { token }) = leased.result() else {
        panic!("B's lease: {leased:?}");
    };
    let token = token.clone();
    let observed = send(
        &host,
        RuntimeOperation::ObserveReadonly {
            instance_alias: B.to_owned(),
        },
        4922,
    );
    let Some(RuntimeResult::ReadonlyObservationCompleted { observation }) = observed.result()
    else {
        panic!("a read-only observation of B: {observed:?}");
    };
    let frame = InputFrameReference {
        frame_id: observation
            .artifact()
            .frame_id
            .expect("an observed frame has its id"),
        width: observation.width(),
        height: observation.height(),
    };
    let tapped = send(
        &host,
        RuntimeOperation::Input {
            token: token.clone(),
            action: InputAction::Tap { x: 1, y: 0 },
            frame: Some(frame),
        },
        4921,
    );
    assert_eq!(tapped.state(), RuntimeReceiptState::Completed, "{tapped:?}");
    assert_others_stopped(
        &phone.steps(),
        &[format!("front {APP_B} landscape")],
        &[
            format!("launch {APP_B}"),
            "orientation".to_owned(),
            "tap".to_owned(),
        ],
    );
    send(&host, RuntimeOperation::ReleaseLease { token }, 4921);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

/// A read that tells nothing (`unknown`, `state_not_heard`) is the front unknown: B's launch stops
/// every other member, A and D, then launches B, as the switch does when an Android device reports
/// no member's package in front. B in front of the other shape: the landscape read answers
/// `orientation_differs`, a second read of the portrait shape answers `in_front`, and B's launch
/// stops nothing.
#[test]
fn g3_h3_a_read_that_tells_nothing_stops_every_other_member_and_either_shape_is_in_front() {
    let root = TempDir::new().expect("tempdir");
    let (host, phone) = group(
        &root,
        vec![
            (UNHEARD, false),
            (OTHER_SHAPE, true),
            (IN_FRONT_PORTRAIT, true),
        ],
    );
    launch(&host, B, 4930);
    assert_others_stopped(
        &phone.steps(),
        &[format!("front {APP_B} landscape")],
        &[format!("launch {APP_B}")],
    );
    launch(&host, B, 4931);
    assert_others_stopped(
        &phone.steps(),
        &[format!("front {APP_B} landscape")],
        &[
            format!("launch {APP_B}"),
            format!("front {APP_B} landscape"),
            format!("front {APP_B} portrait"),
            format!("launch {APP_B}"),
        ],
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

/// Workflow #437 LADDER-FRONT (`contracts/device-group.md`, "Where the switch runs"): a handset that
/// answers that A is left behind, or does not run, has A's application not in front; one that cannot
/// tell, with why, or whose interface turned between the two shapes asked about, does not say, which
/// the ladder tells apart; A in front, in either shape, lets its return-home package run. Each look is
/// `acib front` of A's bundle and nothing more. (A drill is refused on a handset of this system, so
/// the climb itself is `gate_ladder_front`'s, on a fake.)
#[test]
fn g3_h4_the_ladders_look_before_its_return_home_package_takes_only_in_front_for_it() {
    let root = TempDir::new().expect("tempdir");
    let (host, phone) = group(
        &root,
        vec![
            (SUSPENDED, true),
            (NOT_RUNNING, true),
            (UNHEARD, false),
            (OTHER_SHAPE, true),
            (OTHER_SHAPE, true),
            (OTHER_SHAPE, true),
            (IN_FRONT_PORTRAIT, true),
            (IN_FRONT, true),
        ],
    );
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let leased = send(
        &host,
        RuntimeOperation::acquire_lease(A, ids.mint_holder_id().expect("holder")),
        4940,
    );
    let Some(RuntimeResult::LeaseGranted { token }) = leased.result() else {
        panic!("A's lease: {leased:?}");
    };
    let connection = ConnectionId::new(4940).expect("connection");
    let unheard = IosFrontUnknown::of(IosFrontProblem::IosStateUnheard);
    for (answer, front) in [
        ("left behind", OwnFront::NotInFront),
        ("not running", OwnFront::NotInFront),
        ("no answer", OwnFront::Untold(Some(unheard))),
        ("turned between the two shapes", OwnFront::Untold(None)),
        ("in front of the other shape", OwnFront::InFront),
        ("in front", OwnFront::InFront),
    ] {
        let look = host
            .own_application_in_front_for_test(token, connection)
            .expect("no Runtime failure")
            .expect("no failed read");
        assert_eq!(look, front, "{answer}");
    }
    let landscape = format!("front {APP_A} landscape");
    let portrait = format!("front {APP_A} portrait");
    assert_eq!(
        phone.steps(),
        [
            landscape.clone(),
            landscape.clone(),
            landscape.clone(),
            landscape.clone(),
            portrait.clone(),
            landscape.clone(),
            portrait,
            landscape,
        ]
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}
