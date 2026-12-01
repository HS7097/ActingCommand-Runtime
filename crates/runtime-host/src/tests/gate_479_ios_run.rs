// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #479 IOS-RUN (0.12.115; contracts/device-binding.md, "An iOS handset"; the
// coordinator's work order rd-1123/brief-479-ios-input.md): a bound iOS handset on the registry's
// own registration, `acib` scripted behind its launcher (`gate_479_f3a`'s, which answers an input's
// read-only probe itself). It is prepared at the start (its input's probe, one frame), passes its
// self-check and is available to policy; its capability table names its touch; a person's
// coordinate input asks `acib front` for its frame and presses on it with the orientation read; the
// gate's words are answered as they are; a coordinate input without a frame, a key, a text and a
// drill are refused; a gesture whose child is gone refuses every later coordinate input until the
// application was restarted, a release not enough; a run's capture is no longer refused. The
// scripted child's time is its own, so no clock is read here. The key is a neutral fake; no
// identifier of a phone exists anywhere here.

use super::gate_369_s6c::{instance_status, send};
use super::gate_398_rd1b::resolved_handset;
use super::gate_398_rd2::{fact, instance_facts};
use super::gate_479_f2::availabilities;
use super::gate_479_f3a::{
    Child, KEY, SALT, ScriptedAcib, after_preparation, answer, bound_ios, cause_of, count,
    events_of, host_of, ios_registration, names, picture, prepared,
};
use super::*;
use crate::codes::HostCode;
use actingcommand_contract::codes::{DeviceSelfCheckFailure, SharedCode};
use actingcommand_contract::{
    EmulatorCapability, EmulatorCapabilityAvailability, EmulatorCapabilityImplementation,
    InputFrameReference, RecoveryDrillMode,
};

const ALIAS: &str = "neutral.iphone";
/// The application the registration configures (`gate_479_f3a::stand_in_registration`).
const BUNDLE: &str = "neutral.application";

/// One frame of the scripted `acib`: a 2 x 1 picture, landscape.
fn frame() -> Child {
    Child::answering(answer(&picture([10, 20, 30, 40, 50, 60])), true)
}

/// `acib front`'s answer `in_front`, the interface landscape with the home button on the right.
fn in_front() -> Child {
    Child::answering(
        format!(
            "{{\"command\":\"front\",\"device\":3,\"bundle\":\"{BUNDLE}\",\"expect\":\"landscape\",\"front\":\"in_front\",\"interface\":{{\"via\":\"springboard\",\"orientation\":\"landscape_right\"}}}}\n"
        )
        .into_bytes(),
        true,
    )
}

/// `acib front`'s answer of a read that disagrees, or one that tells nothing.
fn front_answer(line: &str, success: bool) -> Child {
    Child::answering(format!("{line}\n").into_bytes(), success)
}

/// A gesture's answer: pressed and lifted.
fn touched() -> Child {
    Child::answering(
        b"{\"command\":\"tap\",\"device\":3,\"gesture\":{\"cleared\":true,\"pressed\":true,\"reports\":1,\"ended\":\"completed\",\"released\":true}}\n".to_vec(),
        true,
    )
}

/// A child that is gone: it ended otherwise than with its answer, and printed nothing.
fn gone() -> Child {
    Child::answering(Vec::new(), false)
}

/// `acib release`'s answer: the clearing sent and the stream stopped.
fn released() -> Child {
    Child::answering(
        b"{\"command\":\"release\",\"device\":3,\"cleared\":true,\"stream\":{\"start_sent\":true,\"stopped\":true}}\n".to_vec(),
        true,
    )
}

fn stopped() -> Child {
    Child::answering(
        format!(
            "{{\"command\":\"stop\",\"device\":3,\"bundle\":\"{BUNDLE}\",\"via\":\"archived\",\"installed\":true,\"was_running\":true,\"signalled\":[2357],\"remaining\":[],\"running\":false,\"extension_pids\":[],\"located\":181}}\n"
        )
        .into_bytes(),
        true,
    )
}

fn launched() -> Child {
    Child::answering(
        format!(
            "{{\"command\":\"launch\",\"device\":3,\"bundle\":\"{BUNDLE}\",\"relaunch\":false,\"installed\":true,\"pid\":2358}}\n"
        )
        .into_bytes(),
        true,
    )
}

/// The verbs of the children the scripted `acib` started, the probes of the input left out.
fn verbs(acib: &ScriptedAcib) -> Vec<String> {
    acib.arguments
        .lock()
        .expect("arguments")
        .iter()
        .filter_map(|arguments| arguments.first().cloned())
        .filter(|verb| verb != "hid-probe")
        .collect()
}

/// The arguments of the last child of `verb`.
fn last_of(acib: &ScriptedAcib, verb: &str) -> Vec<String> {
    acib.arguments
        .lock()
        .expect("arguments")
        .iter()
        .rev()
        .find(|arguments| arguments.first().map(String::as_str) == Some(verb))
        .cloned()
        .unwrap_or_else(|| panic!("a child {verb}"))
}

fn value_of<'a>(arguments: &'a [String], flag: &str) -> Option<&'a str> {
    arguments
        .windows(2)
        .find(|pair| pair[0] == flag)
        .map(|pair| pair[1].as_str())
}

/// A lease of a person on `ALIAS`.
fn lease(host: &RuntimeHost, ids: &IdentifierIssuer, connection: u64) -> LeaseToken {
    let lease = send(
        host,
        RuntimeOperation::acquire_lease(ALIAS, ids.mint_holder_id().expect("holder")),
        connection,
    );
    let Some(RuntimeResult::LeaseGranted { token }) = lease.result() else {
        panic!("a lease on the handset: {lease:?}");
    };
    token.clone()
}

/// One read-only observe of `ALIAS`: the reference of the frame it took, for a press on it.
fn observed_frame(host: &RuntimeHost, connection: u64) -> InputFrameReference {
    let observed = send(
        host,
        RuntimeOperation::ObserveReadonly {
            instance_alias: ALIAS.to_owned(),
        },
        connection,
    );
    let Some(RuntimeResult::ReadonlyObservationCompleted { observation }) = observed.result()
    else {
        panic!("a read-only observation: {observed:?}");
    };
    InputFrameReference {
        frame_id: observation
            .artifact()
            .frame_id
            .expect("an observed frame has its id"),
        width: observation.width(),
        height: observation.height(),
    }
}

fn input(
    host: &RuntimeHost,
    token: &LeaseToken,
    action: InputAction,
    frame: Option<InputFrameReference>,
    connection: u64,
) -> RuntimeReceipt {
    send(
        host,
        RuntimeOperation::Input {
            token: token.clone(),
            action,
            frame,
        },
        connection,
    )
}

/// The coordinator's ruling 5: a bound iOS handset, the configuration's policy instance, is
/// prepared at the start (its input's read-only `acib hid-probe`, under the key, `--timeout-ms
/// 10000`; then one frame), passes its self-check and is available to policy: no availability under
/// `device_system:ios` is written, its last is `true`. Its status's table names `acib_touch` for its
/// coordinate inputs and its reset, `acib_screen_capture` for its frame, `acib_application_lifecycle`
/// for its application, and keeps every other row, its key and its text among them, refused under
/// `device_system:ios`; its program facts still say its system.
#[test]
fn ios_run_h1_a_bound_ios_handset_is_prepared_self_checked_and_available() {
    const IPHONE: &str = POLICY_INSTANCE_ALIAS;
    let root = TempDir::new().expect("tempdir");
    let instance = instance_id();
    let acib = ScriptedAcib::with(prepared());
    let registry =
        ExecutionBackendRegistry::new([ios_registration(IPHONE, instance, Arc::clone(&acib))])
            .expect("the registry");
    let host = RuntimeHost::start(
        config(&root).with_policy_inputs(PolicyInputSnapshot::new(
            pending_policy_facts(),
            pending_policy_resources(),
        )),
        Arc::new(registry),
    )
    .expect("the start prepares the handset");
    let probe = acib.arguments.lock().expect("arguments")[0].clone();
    assert_eq!(probe[0], "hid-probe");
    assert_eq!(value_of(&probe, "--device-key"), Some(KEY));
    assert_eq!(value_of(&probe, "--timeout-ms"), Some("10000"));
    assert!(probe.iter().all(|argument| !argument.contains(SALT)));
    assert_eq!(verbs(&acib), ["screenshot"], "the preparation's frame");

    let table = instance_status(&host, IPHONE);
    let table = table.capabilities().expect("a capability table");
    for capability in EmulatorCapability::ALL {
        let row = table.evidence(capability);
        let supported = |evidence| {
            (
                evidence,
                EmulatorCapabilityAvailability::Unverified,
                Some(EmulatorCapabilityImplementation::Supported),
            )
        };
        let expected = match capability {
            EmulatorCapability::InputTap
            | EmulatorCapability::InputLongTap
            | EmulatorCapability::InputSwipe
            | EmulatorCapability::InputSegmentedSwipe
            | EmulatorCapability::InputReset => supported("acib_touch"),
            EmulatorCapability::CaptureFrame => supported("acib_screen_capture"),
            EmulatorCapability::ApplicationLaunch
            | EmulatorCapability::ApplicationStop
            | EmulatorCapability::ApplicationRestart => supported("acib_application_lifecycle"),
            _ => (
                "device_system:ios",
                EmulatorCapabilityAvailability::Unavailable,
                Some(EmulatorCapabilityImplementation::Unsupported),
            ),
        };
        assert_eq!(
            (row.evidence_ref(), row.availability(), row.implementation()),
            expected,
            "{capability:?}"
        );
    }
    let facts = instance_facts(&host, instance);
    assert_eq!(
        fact(&facts, "device.system"),
        Some(ContractFactValue::String("ios".to_owned()))
    );
    let events = events_of(&host);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
    let published = availabilities(&events, IPHONE);
    assert!(
        published
            .iter()
            .all(|(_, source)| source != "device_system:ios"),
        "{published:?}"
    );
    assert_eq!(
        published.last().map(|(value, _)| *value),
        Some(Some(true)),
        "available after its self-check: {published:?}"
    );
}

/// The foreground gate and the press: a person's tap on the frame an observe took (2 x 1,
/// landscape) asks `acib front --expect landscape` for the configured bundle, then is one `acib
/// tap` with `--frame 2x1 --orientation landscape_right --at 1,0`, the orientation the gate read,
/// under the key and never the salt; the tap is committed.
#[test]
fn ios_run_h2_a_persons_tap_asks_acib_front_and_presses_on_its_frame() {
    let root = TempDir::new().expect("tempdir");
    let acib = ScriptedAcib::with(after_preparation(vec![frame(), in_front(), touched()]));
    let host = host_of(
        &root,
        vec![ios_registration(ALIAS, instance_id(), Arc::clone(&acib))],
    );
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let token = lease(&host, &ids, 4830);
    let frame = observed_frame(&host, 4831);
    assert_eq!((frame.width, frame.height), (2, 1));

    let tapped = input(
        &host,
        &token,
        InputAction::Tap { x: 1, y: 0 },
        Some(frame),
        4830,
    );
    assert_eq!(tapped.state(), RuntimeReceiptState::Completed, "{tapped:?}");
    assert_eq!(verbs(&acib), ["screenshot", "screenshot", "front", "tap"]);
    let front = last_of(&acib, "front");
    assert_eq!(value_of(&front, "--expect"), Some("landscape"));
    assert_eq!(value_of(&front, "--bundle"), Some(BUNDLE));
    let tap = last_of(&acib, "tap");
    assert_eq!(value_of(&tap, "--frame"), Some("2x1"));
    assert_eq!(value_of(&tap, "--orientation"), Some("landscape_right"));
    assert_eq!(value_of(&tap, "--at"), Some("1,0"));
    for arguments in [&front, &tap] {
        assert_eq!(value_of(arguments, "--device-key"), Some(KEY));
        assert!(arguments.iter().all(|argument| !argument.contains(SALT)));
    }
    send(&host, RuntimeOperation::ReleaseLease { token }, 4830);
    let events = events_of(&host);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
    assert_eq!(count(&events, EventType::InputCommitted), 1);
}

/// The gate answers `acib front`'s words as they are: `not_in_front` with `suspended` denies the
/// tap `application_not_foreground` with `ios_front_mismatch` `ios_suspended`; `unknown` with
/// `state_not_heard` denies it `application_foreground_unknown` with `ios_front_problem`
/// `ios_state_unheard`; neither presses anything.
#[test]
fn ios_run_h3_the_gate_answers_the_words_of_acib_front() {
    let root = TempDir::new().expect("tempdir");
    let acib = ScriptedAcib::with(after_preparation(vec![
        frame(),
        front_answer(
            "{\"command\":\"front\",\"device\":3,\"front\":\"not_in_front\",\"mismatch\":\"suspended\"}",
            true,
        ),
        front_answer(
            "{\"command\":\"front\",\"device\":3,\"front\":\"unknown\",\"problem\":\"state_not_heard\"}",
            false,
        ),
    ]));
    let host = host_of(
        &root,
        vec![ios_registration(ALIAS, instance_id(), Arc::clone(&acib))],
    );
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let token = lease(&host, &ids, 4840);
    let frame = observed_frame(&host, 4841);

    let behind = input(
        &host,
        &token,
        InputAction::Tap { x: 1, y: 0 },
        Some(frame),
        4840,
    );
    assert_eq!(behind.state(), RuntimeReceiptState::Denied, "{behind:?}");
    assert_eq!(
        behind.outcome().code().as_str(),
        HostCode::ApplicationNotForeground.as_str()
    );
    assert_eq!(
        behind.outcome().values().get("ios_front_mismatch"),
        Some(&serde_json::json!("ios_suspended"))
    );
    let unknown = input(
        &host,
        &token,
        InputAction::Tap { x: 1, y: 0 },
        Some(frame),
        4840,
    );
    assert_eq!(unknown.state(), RuntimeReceiptState::Denied, "{unknown:?}");
    assert_eq!(
        unknown.outcome().code().as_str(),
        HostCode::ApplicationForegroundUnknown.as_str()
    );
    assert_eq!(
        unknown.outcome().values().get("ios_front_problem"),
        Some(&serde_json::json!("ios_state_unheard"))
    );
    assert_eq!(verbs(&acib), ["screenshot", "screenshot", "front", "front"]);
    send(&host, RuntimeOperation::ReleaseLease { token }, 4840);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

/// What stays refused, each before anything is sent: a tap and a swipe that name no frame
/// (`input_ios_frame_required`), a key and a text (`input_backend_open_failed` caused by
/// `device_system_backend_missing`, as before: `acib` sends neither), and a drill of the recovery
/// ladder (`recovery_ladder_drill_unsupported`, the same cause). No child is started.
#[test]
fn ios_run_h4_a_frameless_press_a_key_a_text_and_a_drill_are_refused() {
    let root = TempDir::new().expect("tempdir");
    let acib = ScriptedAcib::with(prepared());
    let host = host_of(
        &root,
        vec![ios_registration(ALIAS, instance_id(), Arc::clone(&acib))],
    );
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let token = lease(&host, &ids, 4850);
    for action in [
        InputAction::Tap { x: 1, y: 0 },
        InputAction::Swipe {
            x1: 0,
            y1: 0,
            x2: 1,
            y2: 0,
            duration_ms: 300,
        },
    ] {
        let refused = input(&host, &token, action, None, 4850);
        assert_eq!(refused.state(), RuntimeReceiptState::Denied, "{refused:?}");
        assert_eq!(
            refused.outcome().code().as_str(),
            HostCode::InputIosFrameRequired.as_str()
        );
    }
    for action in [
        InputAction::Key {
            key: "back".to_owned(),
        },
        InputAction::Text {
            text: "neutral".to_owned(),
        },
    ] {
        let refused = input(&host, &token, action, None, 4850);
        assert_eq!(refused.state(), RuntimeReceiptState::Denied, "{refused:?}");
        assert_eq!(
            refused.outcome().code().as_str(),
            DeviceSelfCheckFailure::InputBackendOpenFailed
                .code()
                .as_str()
        );
        assert!(
            cause_of(&refused, HostCode::DeviceSystemBackendMissing.as_str()).is_some(),
            "{refused:?}"
        );
    }
    send(&host, RuntimeOperation::ReleaseLease { token }, 4850);
    let drilled = send(
        &host,
        RuntimeOperation::DrillRecoveryLadder {
            instance_alias: ALIAS.to_owned(),
            mode: RecoveryDrillMode::Plan,
        },
        4851,
    );
    assert_eq!(drilled.state(), RuntimeReceiptState::Denied, "{drilled:?}");
    assert_eq!(
        drilled.outcome().code().as_str(),
        HostCode::RecoveryLadderDrillUnsupported.as_str()
    );
    assert!(
        cause_of(&drilled, HostCode::DeviceSystemBackendMissing.as_str()).is_some(),
        "{drilled:?}"
    );
    assert_eq!(
        verbs(&acib),
        ["screenshot"],
        "nothing but the preparation's"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

/// The coordinator's fixed rule: a tap whose child is gone fails `input_backend_operation_failed`
/// caused by `input_ios_failed` (`acib_answer_incomplete`), its result unknown; every later
/// coordinate input is denied `input_ios_press_unsettled` before anything is asked or sent; a reset
/// (one `acib release`) completes and lifts nothing of that; a restart of the application (a stop,
/// then a launch) does, and the next tap asks the gate and presses again.
#[test]
fn ios_run_h5_a_gone_gesture_refuses_coordinate_inputs_until_a_restart() {
    let root = TempDir::new().expect("tempdir");
    let acib = ScriptedAcib::with(after_preparation(vec![
        frame(),
        in_front(),
        gone(),
        frame(),
        released(),
        stopped(),
        launched(),
        frame(),
        in_front(),
        touched(),
    ]));
    let host = host_of(
        &root,
        vec![ios_registration(ALIAS, instance_id(), Arc::clone(&acib))],
    );
    let ids = IdentifierIssuer::new().expect("identifier issuer");

    let token = lease(&host, &ids, 4860);
    let first = observed_frame(&host, 4861);
    let lost = input(
        &host,
        &token,
        InputAction::Tap { x: 1, y: 0 },
        Some(first),
        4860,
    );
    assert_eq!(lost.state(), RuntimeReceiptState::Failed, "{lost:?}");
    assert_eq!(
        lost.outcome().code().as_str(),
        SharedCode::InputBackendOperationFailed.code().as_str()
    );
    let cause = cause_of(&lost, HostCode::InputIosFailed.as_str())
        .unwrap_or_else(|| panic!("input_ios_failed: {lost:?}"));
    assert_eq!(
        cause.values().get("ios_input_problem"),
        Some(&serde_json::json!("acib_answer_incomplete"))
    );
    // A failed input of a person's lease may end that lease; a new one is taken either way.
    send(&host, RuntimeOperation::ReleaseLease { token }, 4860);
    let token = lease(&host, &ids, 4862);
    let second = observed_frame(&host, 4863);
    let unsettled = |token: &LeaseToken| {
        let refused = input(
            &host,
            token,
            InputAction::Tap { x: 1, y: 0 },
            Some(second),
            4862,
        );
        assert_eq!(refused.state(), RuntimeReceiptState::Denied, "{refused:?}");
        assert_eq!(
            refused.outcome().code().as_str(),
            HostCode::InputIosPressUnsettled.as_str()
        );
    };
    unsettled(&token);
    let reset = input(&host, &token, InputAction::Reset, None, 4862);
    assert_eq!(reset.state(), RuntimeReceiptState::Completed, "{reset:?}");
    unsettled(&token);
    send(&host, RuntimeOperation::ReleaseLease { token }, 4862);

    let restarted = send(
        &host,
        RuntimeOperation::application_lifecycle(
            ALIAS,
            ids.mint_holder_id().expect("holder"),
            ApplicationLifecycleAction::Restart,
        ),
        4864,
    );
    assert_eq!(
        restarted.state(),
        RuntimeReceiptState::Completed,
        "{restarted:?}"
    );
    let token = lease(&host, &ids, 4865);
    let third = observed_frame(&host, 4866);
    let tapped = input(
        &host,
        &token,
        InputAction::Tap { x: 1, y: 0 },
        Some(third),
        4865,
    );
    assert_eq!(tapped.state(), RuntimeReceiptState::Completed, "{tapped:?}");
    send(&host, RuntimeOperation::ReleaseLease { token }, 4865);
    assert_eq!(
        verbs(&acib),
        [
            "screenshot",
            "screenshot",
            "front",
            "tap",
            "screenshot",
            "release",
            "stop",
            "launch",
            "screenshot",
            "front",
            "tap",
        ],
        "neither unsettled tap asked the gate or pressed"
    );
    assert!(
        instance_status(&host, ALIAS).resource_fence().is_none(),
        "nothing fenced"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

/// A run's capture on a bound iOS handset is no longer refused (F-3a fix round 1's h6, adapted): the
/// run's capture is requested, and nothing of the run names `device_system_backend_missing`. On the
/// host's fake provider, whose frames the run takes.
#[test]
fn ios_run_h6_a_runs_capture_on_a_bound_ios_handset_is_no_longer_refused() {
    let root = TempDir::new().expect("tempdir");
    let instance = instance_id();
    let state = Arc::new(FakeState::default());
    let package = super::gate_369s5::direct_run_package(&root, &state);
    let host = RuntimeHost::start(
        config(&root),
        Arc::new(
            FakeProvider::one(ALIAS, instance, Arc::clone(&state))
                .with_resolved_for(ALIAS, resolved_handset(ALIAS, instance, bound_ios())),
        ),
    )
    .expect("runtime host");
    let ids = IdentifierIssuer::new().expect("identifier issuer");

    let run = send(
        &host,
        RuntimeOperation::run_contained_task(
            ALIAS,
            ids.mint_holder_id().expect("holder"),
            ContainedTaskRequest::new(package).expect("task request"),
        ),
        4870,
    );
    assert!(
        !names(run.outcome(), HostCode::DeviceSystemBackendMissing.as_str()),
        "{run:?}"
    );
    let events = events_of(&host);
    let request_id = run.request_id();
    assert!(
        events
            .iter()
            .filter(|event| event.links().request_id() == Some(&request_id))
            .any(|event| event.event_type() == EventType::CaptureRequested),
        "the run's capture was requested: {run:?}"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}
