// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #479 IOS-RUN (0.12.116; contracts/device-binding.md, "An iOS handset"; the
// coordinator's work order rd-1123/brief-479-ios-input.md): a bound iOS handset on the registry's
// own registration, `acib` scripted behind its launcher (`gate_479_f3a`'s, which answers an input's
// read-only probe itself). It is prepared at the start (its input's probe, one frame), passes its
// self-check and is available to policy; its capability table names its touch; a person's
// coordinate input reads the interface's orientation for its frame (since 0.12.196 `acib orientation`,
// not what is in front) and presses on it in that orientation; a frame the interface is not turned as,
// or an orientation not read, sends nothing; a coordinate input without a frame, a key, a text and a
// drill are refused; a gesture whose child is gone refuses every later coordinate input until the
// application was restarted, a release not enough; a run's capture is no longer refused. The
// scripted child's time is its own, so no clock is read here. The key is a neutral fake; no
// identifier of a phone exists anywhere here.
//
// Fix round 2 (the review's coverage of the tests IOS-RUN retired; the coordinator's rulings): a
// release follows a gone gesture, its failure the cause's `cleanup` link (h5); a person's pause
// then resume reconnects the handset with a probe and a frame (h7); a person's self-check does
// the same (h8); a run's frame through the scripted `acib` writes its geometry record of the
// source `acib_screenshot` (h9); an emulator beside an iOS handset whose preparation fails is
// prepared and available (h10); a probe that never ends holds the start no longer than its bound,
// and an iOS handset beside it is prepared and available (h11).
//
// Since 0.12.196 (the owner's decision of 12-24; the coordinator's rulings of 12-25 on the foreground
// gate, ruling 2): the last section; no `acib front` is scripted for an input, so one asked fails the
// test.

use super::gate_369_s6c::{instance_scope, instance_status, pause, resume, send};
use super::gate_398_rd1b::resolved_handset;
use super::gate_398_rd2::{fact, instance_facts};
use super::gate_479_f2::availabilities;
use super::gate_479_f3a::{
    Child, KEY, SALT, ScriptedAcib, after_preparation, answer, bound_ios, cause_of, count,
    events_of, host_of, ios_registration, ios_registration_as, names, picture, portrait_picture,
    prepared,
};
use super::gate_hs5::lab_tap_verified;
use super::instance_workers::phases;
use super::*;
use crate::codes::HostCode;
use actingcommand_contract::codes::{DeviceSelfCheckFailure, SharedCode};
use actingcommand_contract::{
    CaptureExtent, CaptureFrameShape, CaptureGeometryObservation, CaptureGeometrySource,
    CaptureRotation, CaptureRotationObservation, CaptureRotationSource, DeviceBoundVia,
    EmulatorCapability, EmulatorCapabilityAvailability, EmulatorCapabilityImplementation,
    InputFrameReference, InstanceStuckRecovery, LabOperationStage, RecoveryDrillMode,
    RecoveryTriggerStage, RuntimeLifecyclePhase, SchedulingResumeSelfCheck, Sha256Fingerprint,
    TaskGeometryConclusion, TaskGeometryPhase,
};

// The handset's alias, its frame, its orientation, its press and a lease on it are shared with
// `gate_535_ios_window` (`pub(super)`).
pub(super) const ALIAS: &str = "neutral.iphone";
/// The application the registration configures (`gate_479_f3a::stand_in_registration`).
const BUNDLE: &str = "neutral.application";

/// One frame of the scripted `acib`: a 2 x 1 picture, landscape.
pub(super) fn frame() -> Child {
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

/// `line`, `acib`'s one line, of a child that ended with status 0 when `success`.
pub(super) fn line_answer(line: &str, success: bool) -> Child {
    Child::answering(format!("{line}\n").into_bytes(), success)
}

/// Since 0.12.196: `acib orientation --via springboard`'s answer, the interface in `orientation`.
pub(super) fn turned(orientation: &str) -> Child {
    line_answer(
        &format!(
            "{{\"command\":\"orientation\",\"device\":3,\"candidates\":[{{\"via\":\"springboard\",\"orientation\":\"{orientation}\"}}]}}"
        ),
        true,
    )
}

/// The interface landscape with the home button on the right, as [`frame`] shows it.
fn turned_right() -> Child {
    turned("landscape_right")
}

/// `acib orientation`'s answer whose one reader could not read the orientation.
fn orientation_failed() -> Child {
    line_answer(
        "{\"command\":\"orientation\",\"device\":3,\"candidates\":[{\"via\":\"springboard\",\"problem\":\"orientation_failed\"}]}",
        false,
    )
}

/// A gesture's answer: pressed and lifted.
pub(super) fn touched() -> Child {
    Child::answering(
        b"{\"command\":\"tap\",\"device\":3,\"gesture\":{\"cleared\":true,\"pressed\":true,\"reports\":1,\"ended\":\"completed\",\"released\":true}}\n".to_vec(),
        true,
    )
}

/// A child that is gone: it ended otherwise than with its answer, and printed nothing.
fn gone() -> Child {
    Child::answering(Vec::new(), false)
}

/// Fix round 2: `acib release`'s answer when the stream's stop was not answered.
fn release_unanswered() -> Child {
    Child::answering(
        b"{\"command\":\"release\",\"device\":3,\"cleared\":true,\"stream\":{\"start_sent\":true,\"stopped\":false},\"problem\":\"stream_stop_unanswered\"}\n".to_vec(),
        false,
    )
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
            "{{\"command\":\"stop\",\"device\":3,\"bundle\":\"{BUNDLE}\",\"via\":\"appservice\",\"signal\":\"kill\",\"installed\":true,\"was_running\":true,\"signalled\":[2357],\"replies\":[{{\"pid\":2357,\"reply\":\"answered\"}}],\"remaining\":[],\"running\":false,\"extension_pids\":[],\"located\":181,\"reached\":{{\"kill_requests\":true,\"look_connection\":true,\"looks_after_kills\":true}}}}\n"
        )
        .into_bytes(),
        true,
    )
}

fn launched() -> Child {
    Child::answering(
        format!(
            "{{\"command\":\"launch\",\"device\":3,\"bundle\":\"{BUNDLE}\",\"via\":\"appservice\",\"relaunch\":false,\"installed\":true,\"pid\":2358}}\n"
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
pub(super) fn last_of(acib: &ScriptedAcib, verb: &str) -> Vec<String> {
    acib.arguments
        .lock()
        .expect("arguments")
        .iter()
        .rev()
        .find(|arguments| arguments.first().map(String::as_str) == Some(verb))
        .cloned()
        .unwrap_or_else(|| panic!("a child {verb}"))
}

pub(super) fn value_of<'a>(arguments: &'a [String], flag: &str) -> Option<&'a str> {
    arguments
        .windows(2)
        .find(|pair| pair[0] == flag)
        .map(|pair| pair[1].as_str())
}

/// A lease of a person on `ALIAS`.
pub(super) fn lease(host: &RuntimeHost, ids: &IdentifierIssuer, connection: u64) -> LeaseToken {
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

/// `receipt` is of an input denied `code` before its intent: one `command.rejected` of effect
/// `not_performed` among its request's records, and nothing of an input. Its outcome.
#[track_caller]
fn assert_refused_unsent<'a>(
    host: &RuntimeHost,
    receipt: &'a RuntimeReceipt,
    code: &str,
) -> &'a actingcommand_contract::outcome::Outcome {
    assert_eq!(receipt.state(), RuntimeReceiptState::Denied, "{receipt:?}");
    assert_eq!(receipt.outcome().code().as_str(), code, "{receipt:?}");
    let records = host
        .query_persisted_events_for_test(EventQuery {
            request_id: Some(receipt.request_id()),
            ..EventQuery::default()
        })
        .expect("the request's records");
    let rejected = records
        .iter()
        .filter(|event| event.event_type() == EventType::CommandRejected)
        .map(|event| event.payload().effect_disposition())
        .collect::<Vec<_>>();
    assert_eq!(
        rejected,
        [Some(EffectDisposition::NotPerformed)],
        "{receipt:?}"
    );
    for of_an_input in [
        EventType::InputIntent,
        EventType::InputCommitted,
        EventType::InputFailed,
    ] {
        assert_eq!(count(&records, of_an_input), 0, "{receipt:?}");
    }
    receipt.outcome()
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

/// The read and the press: a person's tap on the frame an observe took (2 x 1, landscape) is one
/// `acib orientation --via springboard`, that one reader and no application named, then one `acib
/// tap` with `--frame 2x1 --orientation landscape_right --at 1,0`, the orientation read, under the key
/// and never the salt; a swipe on the next frame the same way, its orientation read once more. Both
/// are committed; what is in front is not asked, so the application may be anywhere.
#[test]
fn ios_run_h2_a_persons_press_reads_the_orientation_once_and_goes_on_its_frame() {
    let root = TempDir::new().expect("tempdir");
    let acib = ScriptedAcib::with(after_preparation(vec![
        frame(),
        turned_right(),
        touched(),
        frame(),
        turned("landscape_left"),
        touched(),
    ]));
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
    assert_eq!(
        verbs(&acib),
        ["screenshot", "screenshot", "orientation", "tap"]
    );
    let read = last_of(&acib, "orientation");
    assert_eq!(value_of(&read, "--via"), Some("springboard"));
    assert!(!read.iter().any(|argument| argument == "--bundle"));
    let tap = last_of(&acib, "tap");
    assert_eq!(value_of(&tap, "--frame"), Some("2x1"));
    assert_eq!(value_of(&tap, "--orientation"), Some("landscape_right"));
    assert_eq!(value_of(&tap, "--at"), Some("1,0"));
    for arguments in [&read, &tap] {
        assert_eq!(value_of(arguments, "--device-key"), Some(KEY));
        assert!(arguments.iter().all(|argument| !argument.contains(SALT)));
    }

    let next = observed_frame(&host, 4831);
    let swiped = input(
        &host,
        &token,
        InputAction::Swipe {
            x1: 0,
            y1: 0,
            x2: 1,
            y2: 0,
            duration_ms: 300,
        },
        Some(next),
        4830,
    );
    assert_eq!(swiped.state(), RuntimeReceiptState::Completed, "{swiped:?}");
    assert_eq!(
        verbs(&acib)[4..],
        ["screenshot", "orientation", "swipe"],
        "one read for each input"
    );
    assert_eq!(
        value_of(&last_of(&acib, "swipe"), "--orientation"),
        Some("landscape_left")
    );
    send(&host, RuntimeOperation::ReleaseLease { token }, 4830);
    let events = events_of(&host);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
    assert_eq!(count(&events, EventType::InputCommitted), 2);
    assert_eq!(count(&events, EventType::CommandRejected), 0);
}

/// A tap on a frame the interface is no longer turned as is denied `capture_frame_stale`
/// (`ios_front_mismatch` `ios_orientation_differs`), nothing pressed and no intent written, one
/// `command.rejected` of effect `not_performed`: a landscape frame with the interface upright (a home
/// screen), and a portrait frame with the interface landscape.
#[test]
fn ios_run_h3_a_frame_of_the_other_shape_is_stale_and_sends_nothing() {
    let root = TempDir::new().expect("tempdir");
    let upright = Child::answering(answer(&portrait_picture([10, 20, 30, 40, 50, 60])), true);
    let acib = ScriptedAcib::with(after_preparation(vec![
        frame(),
        turned("portrait"),
        upright,
        turned_right(),
    ]));
    let host = host_of(
        &root,
        vec![ios_registration(ALIAS, instance_id(), Arc::clone(&acib))],
    );
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let token = lease(&host, &ids, 4840);
    for extent in [(2, 1), (1, 2)] {
        let frame = observed_frame(&host, 4841);
        assert_eq!((frame.width, frame.height), extent);
        let stale = input(
            &host,
            &token,
            InputAction::Tap { x: 0, y: 0 },
            Some(frame),
            4840,
        );
        let refused = assert_refused_unsent(&host, &stale, "capture_frame_stale");
        assert_eq!(
            refused.value("ios_front_mismatch"),
            Some(&serde_json::json!("ios_orientation_differs"))
        );
    }
    assert_eq!(
        verbs(&acib),
        [
            "screenshot",
            "screenshot",
            "orientation",
            "screenshot",
            "orientation"
        ],
        "one read for each, nothing pressed"
    );
    send(&host, RuntimeOperation::ReleaseLease { token }, 4840);
    assert!(instance_status(&host, ALIAS).resource_fence().is_none());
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
/// then a launch) does, and the next tap reads the orientation and presses again. Fix round 2: one `acib
/// release` follows the gone tap at once; its failure (`stream_stop_unanswered`) is that cause's
/// `cleanup` link, `input_ios_failed` with `ios_stream_stop_failed`, and changes nothing else.
#[test]
fn ios_run_h5_a_gone_gesture_refuses_coordinate_inputs_until_a_restart() {
    let root = TempDir::new().expect("tempdir");
    let acib = ScriptedAcib::with(after_preparation(vec![
        frame(),
        turned_right(),
        gone(),
        release_unanswered(),
        frame(),
        released(),
        stopped(),
        launched(),
        frame(),
        turned_right(),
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
    let cleanup = cause
        .causes()
        .iter()
        .find(|link| link.relation().as_str() == "cleanup")
        .map(|link| link.outcome())
        .unwrap_or_else(|| panic!("the release's failure beside it: {lost:?}"));
    assert_eq!(cleanup.code().as_str(), HostCode::InputIosFailed.as_str());
    assert_eq!(
        cleanup.values().get("ios_input_problem"),
        Some(&serde_json::json!("ios_stream_stop_failed"))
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
            "orientation",
            "tap",
            "release",
            "screenshot",
            "release",
            "stop",
            "launch",
            "screenshot",
            "orientation",
            "tap",
        ],
        "neither unsettled tap read the orientation or pressed"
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

// ---- Workflow #479 IOS-RUN fix round 2 ----

/// A second key, of another phone, as the private file would hold it.
const OTHER_KEY: &str = "sha256:479f3a00000000000000000000000000000000000000000000000000000f3a03";

/// An iOS handset bound by [`OTHER_KEY`].
fn other_ios() -> HandsetEndpoint {
    HandsetEndpoint::Ios(Some(KeyedHandsetBinding::new(
        Sha256Fingerprint::stored(OTHER_KEY).expect("a key of the fingerprint's form"),
        1_700_000_000_479,
        DeviceBoundVia::Cli,
    )))
}

/// How many read-only probes of the input the scripted `acib` was asked.
fn probes(acib: &ScriptedAcib) -> usize {
    acib.arguments
        .lock()
        .expect("arguments")
        .iter()
        .filter(|arguments| arguments.first().map(String::as_str) == Some("hid-probe"))
        .count()
}

/// No stuck-recovery ladder for `aliases`, as `host_of` keeps none: a failed preparation climbs
/// none.
fn no_ladder(aliases: &[&str]) -> BTreeMap<String, InstanceStuckRecovery> {
    aliases
        .iter()
        .map(|alias| {
            (
                (*alias).to_owned(),
                InstanceStuckRecovery {
                    enabled: false,
                    cooldown_secs: 600,
                },
            )
        })
        .collect()
}

/// Whether the start's preparation of `instance` finished without a failure.
fn prepared_at_start(events: &[PersistedEvent], instance: InstanceId) -> bool {
    phases(events).into_iter().any(|(event, phase)| {
        event.links().instance_id() == Some(&instance)
            && matches!(
                phase,
                RuntimeLifecyclePhase::InstancePreparationFinished {
                    stage: RecoveryTriggerStage::StartupPreparation,
                    outcome: None,
                    ..
                }
            )
    })
}

/// The self-check of a bound iOS handset whose probe found its touchscreen and whose frame was
/// taken: its capture `acib_screen_capture` on the 2 x 1 frame and its touch `acib_touch`, both
/// ok, no bounds (the probe reads none), nothing sent, no failure.
#[track_caller]
fn assert_passing_ios_selfcheck(selfcheck: &SchedulingResumeSelfCheck) {
    assert!(selfcheck.capture.ok, "{selfcheck:?}");
    assert_eq!(
        (selfcheck.capture.width, selfcheck.capture.height),
        (Some(2), Some(1))
    );
    assert_eq!(
        selfcheck.capture.capture_backend.as_deref(),
        Some("acib_screen_capture")
    );
    assert!(selfcheck.touch.ok, "{selfcheck:?}");
    assert_eq!(selfcheck.touch.backend.as_deref(), Some("acib_touch"));
    assert_eq!((selfcheck.touch.max_x, selfcheck.touch.max_y), (None, None));
    assert!(!selfcheck.touch.invasive);
    assert_eq!(selfcheck.failure_code, None);
}

/// The review's coverage of the retired pause tests: a person's pause of a bound iOS handset
/// completes, and its resume reconnects it as an ordinary instance's does: its input's read-only
/// `acib hid-probe` again and one frame, the answer's self-check passing on both sides.
#[test]
fn ios_run_h7_a_paused_ios_handset_resumes_with_a_probe_and_a_frame() {
    let root = TempDir::new().expect("tempdir");
    let acib = ScriptedAcib::with(after_preparation(vec![frame()]));
    let host = host_of(
        &root,
        vec![ios_registration(ALIAS, instance_id(), Arc::clone(&acib))],
    );
    assert_eq!(probes(&acib), 1, "the start's probe");

    let paused = pause(&host, instance_scope(ALIAS), 4880);
    assert_eq!(paused.state(), RuntimeReceiptState::Completed, "{paused:?}");
    let resumed = resume(&host, instance_scope(ALIAS), 4881);
    let Some(RuntimeResult::SchedulingResumed {
        selfcheck: Some(selfcheck),
        ..
    }) = resumed.result()
    else {
        panic!("a resume that reconnected: {resumed:?}");
    };
    assert_passing_ios_selfcheck(selfcheck);
    assert_eq!(probes(&acib), 2, "the resume probed the touch again");
    assert_eq!(
        verbs(&acib),
        ["screenshot", "screenshot"],
        "the start's frame, then the resume's"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

/// The review's coverage of the retired self-check test: a person's self-check of a bound iOS
/// handset runs its preparation, its input's read-only `acib hid-probe` and one frame, and answers
/// a self-check passing on both sides.
#[test]
fn ios_run_h8_a_persons_self_check_of_an_ios_handset_probes_and_takes_a_frame() {
    let root = TempDir::new().expect("tempdir");
    let acib = ScriptedAcib::with(after_preparation(vec![frame()]));
    let host = host_of(
        &root,
        vec![ios_registration(ALIAS, instance_id(), Arc::clone(&acib))],
    );
    let checked = send(
        &host,
        RuntimeOperation::SelfCheckInstance {
            instance_alias: ALIAS.to_owned(),
            accept_name: None,
        },
        4890,
    );
    let Some(RuntimeResult::InstanceSelfChecked { selfcheck, .. }) = checked.result() else {
        panic!("a self-check result: {checked:?}");
    };
    assert_passing_ios_selfcheck(selfcheck);
    assert_eq!(probes(&acib), 2, "the self-check probed the touch");
    assert_eq!(verbs(&acib), ["screenshot", "screenshot"]);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

/// The review's coverage of a run's frame through `acib` (`ledger` 12): a person's run on a bound
/// iOS handset of the registry's own registration takes its frames from the scripted `acib`, and
/// its first geometry record holds the frame of `acib_screen_capture` (2 x 1), its producer's and
/// the display's observation each the source `acib_screenshot` of the landscape shape, its
/// rotation `r90` by `picture_shape`, concluding `pass`. The frames match none of the package's
/// pages, so nothing is pressed. Workflow #479 IOS-ENTRY (0.12.119; adapted, the requirement
/// changing what it pins): the handset is alone on its device, so the switch before the run asks
/// `acib front` of its bundle once, before the run's first frame; answered `in_front`, nothing more
/// is asked or started.
#[test]
fn ios_run_h9_a_runs_frame_through_acib_writes_its_acib_screenshot_geometry() {
    let root = TempDir::new().expect("tempdir");
    let package = root.path().join("neutral-ios-run.zip");
    fs::write(&package, neutral_contained_task_package(false)).expect("write package");
    let acib = ScriptedAcib::scripted(
        Vec::new(),
        after_preparation(vec![in_front()]),
        Some(frame()),
    );
    let host = host_of(
        &root,
        vec![ios_registration(ALIAS, instance_id(), Arc::clone(&acib))],
    );
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let run = send(
        &host,
        RuntimeOperation::run_contained_task(
            ALIAS,
            ids.mint_holder_id().expect("holder"),
            ContainedTaskRequest::new(package.display().to_string()).expect("task request"),
        ),
        4900,
    );
    assert!(
        !names(run.outcome(), HostCode::DeviceSystemBackendMissing.as_str()),
        "{run:?}"
    );
    let events = events_of(&host);
    let geometry = events
        .iter()
        .find_map(|event| match event.payload() {
            EventPayload::Task(TaskPayload::Semantic(payload)) => match payload.fact() {
                TaskSemanticFact::GeometryObserved { observation }
                    if observation.phase == TaskGeometryPhase::Initial =>
                {
                    Some(observation.as_ref().clone())
                }
                _ => None,
            },
            _ => None,
        })
        .unwrap_or_else(|| panic!("the run's first geometry record: {run:?}"));
    assert_eq!(
        geometry.conclusion,
        TaskGeometryConclusion::Pass,
        "{geometry:?}"
    );
    let run_frame = geometry.frame.as_ref().expect("the run's frame");
    assert_eq!(run_frame.backend, CaptureBackendName::AcibScreenCapture);
    assert_eq!(Some(run_frame.extent), CaptureExtent::new(2, 1));
    let observation = geometry
        .observation
        .as_ref()
        .expect("the display's observation");
    for observed in [&run_frame.producer, observation] {
        let CaptureGeometryObservation::Observed(observed) = observed else {
            panic!("an observed geometry: {observed:?}");
        };
        assert_eq!(observed.backend, CaptureBackendName::AcibScreenCapture);
        assert_eq!(
            observed.source,
            CaptureGeometrySource::AcibScreenshot {
                shape: CaptureFrameShape::Landscape,
            }
        );
        assert_eq!(
            observed.rotation,
            CaptureRotationObservation::Observed {
                rotation: CaptureRotation::R90,
                source: CaptureRotationSource::PictureShape,
            }
        );
        assert_eq!(
            Some(observed.logical_display_extent),
            CaptureExtent::new(2, 1)
        );
    }
    let children = verbs(&acib);
    assert_eq!(
        children.get(..2),
        Some(["screenshot".to_owned(), "front".to_owned()].as_slice()),
        "the start's frame, then the switch's one read: {children:?}"
    );
    assert!(
        children.len() > 2 && children[2..].iter().all(|verb| verb == "screenshot"),
        "then the run's frames alone, nothing pressed or started: {children:?}"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

/// The guarantee the retired start test held, for an iOS handset that is no longer inert: when its
/// preparation fails at the start (its input does not open), the emulator beside it, the other
/// policy instance, is prepared as it is alone and available after its self-check; the handset is
/// not prepared and not available.
#[test]
fn ios_run_h10_an_emulator_beside_a_failing_ios_preparation_is_prepared_and_available() {
    const IPHONE: &str = POLICY_INSTANCE_ALIAS;
    const EMULATOR: &str = POLICY_INSTANCE_ALIAS_B;
    let root = TempDir::new().expect("tempdir");
    let (iphone, emulator) = (instance_id(), instance_id());
    let opening = || {
        let state = Arc::new(FakeState::default());
        state.observed_open.store(true, Ordering::Release);
        state
    };
    let iphone_state = opening();
    *iphone_state
        .input_open_error
        .lock()
        .expect("the fake's input open") =
        Some(DeviceError::transient("neutral iOS input open failure"));
    let host = RuntimeHost::start(
        config(&root)
            .with_policy_inputs(PolicyInputSnapshot::new(
                pending_policy_facts(),
                pending_policy_resources(),
            ))
            .with_stuck_recovery(no_ladder(&[IPHONE, EMULATOR])),
        Arc::new(
            FakeProvider::from_entries([
                (IPHONE.to_owned(), iphone, Arc::clone(&iphone_state)),
                (EMULATOR.to_owned(), emulator, opening()),
            ])
            .with_device_endpoints()
            .with_resolved_for(IPHONE, resolved_handset(IPHONE, iphone, bound_ios())),
        ),
    )
    .expect("the start goes on beside a failing iOS handset");
    let events = events_of(&host);
    assert!(
        prepared_at_start(&events, emulator),
        "the emulator beside is prepared as alone"
    );
    assert!(
        !prepared_at_start(&events, iphone),
        "the iOS handset's preparation failed"
    );
    assert_eq!(
        availabilities(&events, EMULATOR)
            .last()
            .map(|(value, _)| *value),
        Some(Some(true)),
        "the emulator is available: {:?}",
        availabilities(&events, EMULATOR)
    );
    assert_eq!(
        availabilities(&events, IPHONE)
            .last()
            .map(|(value, _)| *value),
        Some(Some(false)),
        "the iOS handset is not: {:?}",
        availabilities(&events, IPHONE)
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

/// The bound of the start the retired start test held: an iOS handset whose input's probe never
/// ends holds the start's preparation only until the Runtime's wait for that probe, which ends it
/// once, at its own time of at least `ACIB_PROBE_WAIT_MS` and less than the bound of one iOS
/// handset's preparation (`ACIB_PROBE_WAIT_MS` and `ACIB_SCREENSHOT_WAIT_MS`), and asks it nothing
/// more (its open failed); the start goes on, that handset is not prepared, and the iOS handset
/// beside it, the other policy instance, is prepared and available.
#[test]
fn ios_run_h11_a_probe_that_never_ends_holds_the_start_no_longer_than_its_bound() {
    const IPHONE: &str = POLICY_INSTANCE_ALIAS;
    const BESIDE: &str = POLICY_INSTANCE_ALIAS_B;
    let root = TempDir::new().expect("tempdir");
    let (iphone, beside) = (instance_id(), instance_id());
    let never_ends = Child {
        output: Vec::new(),
        status: None,
        end_confirmed: true,
    };
    let hung = ScriptedAcib::scripted(vec![never_ends], Vec::new(), Some(frame()));
    let other = ScriptedAcib::with(prepared());
    let registry = ExecutionBackendRegistry::new([
        ios_registration(IPHONE, iphone, Arc::clone(&hung)),
        ios_registration_as(BESIDE, beside, other_ios(), Arc::clone(&other)),
    ])
    .expect("the registry");
    let host = RuntimeHost::start(
        config(&root)
            .with_policy_inputs(PolicyInputSnapshot::new(
                pending_policy_facts(),
                pending_policy_resources(),
            ))
            .with_stuck_recovery(no_ladder(&[IPHONE, BESIDE])),
        Arc::new(registry),
    )
    .expect("the start goes on past a probe that never ends");
    let ended = hung.ended_at();
    let events = events_of(&host);

    let [(verb, at)] = ended.as_slice() else {
        panic!("one child the Runtime ended: {ended:?}");
    };
    assert_eq!(verb.as_str(), "hid-probe");
    let probe_wait = Duration::from_millis(actingcommand_device::ACIB_PROBE_WAIT_MS);
    let bound = Duration::from_millis(
        actingcommand_device::ACIB_PROBE_WAIT_MS + actingcommand_device::ACIB_SCREENSHOT_WAIT_MS,
    );
    assert!(
        *at >= probe_wait,
        "{at:?} ended before its wait {probe_wait:?}"
    );
    assert!(*at < bound, "{at:?} is past the bound {bound:?}");
    assert_eq!(
        hung.arguments.lock().expect("arguments")[0][0],
        "hid-probe",
        "the start asked the hung handset its probe first"
    );
    assert!(
        !prepared_at_start(&events, iphone),
        "the hung handset's preparation failed"
    );
    assert!(
        prepared_at_start(&events, beside),
        "the iOS handset beside is prepared"
    );
    assert_eq!(
        availabilities(&events, BESIDE)
            .last()
            .map(|(value, _)| *value),
        Some(Some(true)),
        "the handset beside is available: {:?}",
        availabilities(&events, BESIDE)
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// ---- Workflow #479 IOS-INPUT ----

/// Workflow #479 IOS-INPUT: a tap's answer that the steps before its press did not end in the
/// time before the press (`no_time_left`, no gesture): nothing pressed.
fn no_time_left() -> Child {
    Child::answering(
        b"{\"command\":\"tap\",\"device\":3,\"stream\":{\"start_sent\":true,\"audio_started\":true,\"video_started\":true,\"stopped\":true},\"problem\":\"no_time_left\"}\n".to_vec(),
        false,
    )
}

/// Workflow #479 IOS-INPUT (the coordinator's rulings 1 and 4 of 12-05; the work order's check 2):
/// a person's tap whose first `acib tap` answered `no_time_left` (nothing pressed) is asked again
/// within the same input, after one wait of 200 ms, on the frame and the orientation read for it
/// once, and the second presses: the receipt is completed, the two taps are one command, and the
/// ledger holds one input intent, one commit and no input failure, as for a tap of one ask. Fix round
/// 1 (the coordinator's ruling 6 of 12-05): before the second ask the orientation is read once more,
/// the same `acib orientation` as before the input, which answers the same.
#[test]
fn ios_input_h1_a_persons_tap_whose_first_ask_pressed_nothing_is_one_input_committed_once() {
    let root = TempDir::new().expect("tempdir");
    let acib = ScriptedAcib::with(after_preparation(vec![
        frame(),
        turned_right(),
        no_time_left(),
        turned_right(),
        touched(),
    ]));
    let host = host_of(
        &root,
        vec![ios_registration(ALIAS, instance_id(), Arc::clone(&acib))],
    );
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let token = lease(&host, &ids, 4970);
    let frame = observed_frame(&host, 4971);

    let tapped = input(
        &host,
        &token,
        InputAction::Tap { x: 1, y: 0 },
        Some(frame),
        4970,
    );
    assert_eq!(tapped.state(), RuntimeReceiptState::Completed, "{tapped:?}");
    assert_eq!(
        verbs(&acib),
        [
            "screenshot",
            "screenshot",
            "orientation",
            "tap",
            "orientation",
            "tap"
        ]
    );
    let of_verb = |verb: &str| {
        acib.arguments
            .lock()
            .expect("arguments")
            .iter()
            .filter(|arguments| arguments.first().map(String::as_str) == Some(verb))
            .cloned()
            .collect::<Vec<_>>()
    };
    let reads = of_verb("orientation");
    assert_eq!(reads.len(), 2);
    assert_eq!(reads[0], reads[1], "the input's read, asked again");
    let taps = of_verb("tap");
    assert_eq!(taps.len(), 2);
    assert_eq!(taps[0], taps[1], "one command, on the input's one reading");
    assert_eq!(value_of(&taps[1], "--orientation"), Some("landscape_right"));
    assert_eq!(
        acib.pauses.lock().expect("pauses").clone(),
        [Duration::from_millis(200)]
    );
    send(&host, RuntimeOperation::ReleaseLease { token }, 4970);
    let events = events_of(&host);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
    assert_eq!(count(&events, EventType::InputIntent), 1);
    assert_eq!(count(&events, EventType::InputCommitted), 1);
    assert_eq!(count(&events, EventType::InputFailed), 0);
}

/// Workflow #479 IOS-INPUT (the coordinator's ruling 3 of 12-05): the start's preparation of a
/// bound iOS handset whose first `acib hid-probe` built its tunnel and found a service in it not
/// answering (no problem, status 1, the stream's status with no answer) asks the probe again after
/// 200 ms; the second finds the touchscreen, so the preparation passes.
#[test]
fn ios_input_h2_a_probe_whose_service_did_not_answer_is_asked_again_and_the_start_prepares() {
    const UNANSWERED: &[u8] = b"{\"command\":\"hid_probe\",\"device\":3,\"wait_ms\":4000,\"media_support\":{\"outcome\":\"answered\"},\"stream_status\":{\"outcome\":\"no_answer\"},\"hid_surfaces\":{\"outcome\":\"answered\",\"surfaces\":[],\"touchscreen\":true}}\n";
    let root = TempDir::new().expect("tempdir");
    let instance = instance_id();
    let acib = ScriptedAcib::scripted(
        vec![Child::answering(UNANSWERED.to_vec(), false)],
        prepared(),
        Some(frame()),
    );
    let host = host_of(
        &root,
        vec![ios_registration(ALIAS, instance, Arc::clone(&acib))],
    );
    let events = events_of(&host);
    assert_eq!(probes(&acib), 2, "the probe asked once more");
    assert_eq!(
        acib.pauses.lock().expect("pauses").clone(),
        [Duration::from_millis(200)]
    );
    assert!(
        prepared_at_start(&events, instance),
        "the preparation passed"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// ---- 0.12.196: the orientation alone before an input ----

/// A tap whose orientation could not be read is denied `input_ios_failed` with `ios_input_problem`
/// `ios_front_unread`, nothing pressed and no intent written, with why in `ios_front_problem` and
/// `acib`'s word beside it where it answered one of the device's: the reader's `orientation_failed`, a
/// refusal of the whole command (`not_paired`), the orientation reported unknown, and a child that
/// ended without its answer. The next tap whose orientation is read is sent: nothing is left of them.
#[test]
fn ios_front_gate_h1_an_orientation_not_read_sends_nothing_and_says_why() {
    let not_paired = line_answer(
        "{\"command\":\"orientation\",\"device\":3,\"problem\":\"not_paired\"}",
        false,
    );
    let cases = [
        (orientation_failed(), "ios_orientation_unread", None),
        (not_paired, "ios_not_paired", Some("not_paired")),
        (turned("unknown"), "ios_orientation_unread", None),
        (gone(), "acib_answer_incomplete", None),
    ];
    let children = [frame()]
        .into_iter()
        .chain(cases.iter().map(|(child, ..)| child.clone()))
        .chain([frame(), turned_right(), touched()])
        .collect();
    let root = TempDir::new().expect("tempdir");
    let acib = ScriptedAcib::with(after_preparation(children));
    let host = host_of(
        &root,
        vec![ios_registration(ALIAS, instance_id(), Arc::clone(&acib))],
    );
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let token = lease(&host, &ids, 5196);
    let frame = observed_frame(&host, 5197);
    let tap = |frame| {
        input(
            &host,
            &token,
            InputAction::Tap { x: 1, y: 0 },
            Some(frame),
            5196,
        )
    };
    for (_, why, word) in &cases {
        let unread = tap(frame);
        let refused = assert_refused_unsent(&host, &unread, HostCode::InputIosFailed.as_str());
        for (key, value) in [
            ("ios_input_problem", Some("ios_front_unread")),
            ("ios_front_problem", Some(*why)),
            ("acib_problem", *word),
        ] {
            assert_eq!(
                refused.value(key),
                value.map(serde_json::Value::from).as_ref(),
                "{why}: {key}"
            );
        }
    }
    assert_eq!(
        verbs(&acib)[2..],
        ["orientation"; 4],
        "one read for each, nothing pressed"
    );
    let sent = tap(observed_frame(&host, 5197));
    assert_eq!(sent.state(), RuntimeReceiptState::Completed, "{sent:?}");
    send(&host, RuntimeOperation::ReleaseLease { token }, 5196);
    assert!(instance_status(&host, ALIAS).resource_fence().is_none());
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

/// The read's child that cannot be ended fences the handset, and the tap fails with the fence
/// (`instance_resources_fenced` caused by `input_ios_failed`, `ios_front_unread`): nothing is pressed,
/// no intent is written, and the Runtime goes on.
#[test]
fn ios_front_gate_h2_a_read_that_cannot_be_ended_fences_the_handset() {
    let stuck = Child {
        output: Vec::new(),
        status: None,
        end_confirmed: false,
    };
    let root = TempDir::new().expect("tempdir");
    let acib = ScriptedAcib::with(after_preparation(vec![frame(), stuck]));
    let host = host_of(
        &root,
        vec![ios_registration(ALIAS, instance_id(), Arc::clone(&acib))],
    );
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let token = lease(&host, &ids, 5198);
    let frame = observed_frame(&host, 5199);
    let fenced = input(
        &host,
        &token,
        InputAction::Tap { x: 1, y: 0 },
        Some(frame),
        5198,
    );
    let refused = assert_refused_unsent(&host, &fenced, HostCode::InstanceResourcesFenced.as_str());
    assert!(
        names(refused, HostCode::InputIosFailed.as_str()),
        "{fenced:?}"
    );
    let cause = cause_of(&fenced, HostCode::InputIosFailed.as_str())
        .unwrap_or_else(|| panic!("the read that was not ended: {fenced:?}"));
    assert_eq!(
        cause.value("ios_input_problem"),
        Some(&serde_json::json!("ios_front_unread"))
    );
    assert_eq!(
        verbs(&acib),
        ["screenshot", "screenshot", "orientation"],
        "nothing pressed"
    );
    assert!(
        instance_status(&host, ALIAS).resource_fence().is_some(),
        "the handset is fenced"
    );
    send(&host, RuntimeOperation::ReleaseLease { token }, 5198);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

/// #402 HS-5e, for the three refusals an iOS handset's input has before its intent: a Lab tap refused
/// so never reached its input, and its record says so (failed at stage `input` with that code,
/// `input_returned` false, no action, intent or event, effect `not_performed`), as the Lab client's
/// shared verifier accepts it (`lab_tap_verified`): on a stale frame, with its orientation not read,
/// and, since 0.12.196, after a press not known to have ended. That press's own tap, sent and its
/// child gone, stays returned and indeterminate. `acib` answers by its command, so how many frames the
/// Lab takes around a tap is not pinned here: the reads of the orientation, the taps and the releases
/// are counted alone. The package has its navigation, which a Lab operation's admission requires
/// beside its pack and pages (a run's does not); without it the Lab is refused before any tap.
#[test]
fn ios_front_gate_h3_a_lab_tap_refused_unsent_is_recorded_as_not_performed() {
    let root = TempDir::new().expect("tempdir");
    let package = super::gate_411_bt_l18::write_package(&root);
    let home = Child::answering(answer(&picture([255, 0, 0, 40, 50, 60])), true);
    let acib = ScriptedAcib::by_verb(
        vec![
            (
                "orientation",
                vec![turned("portrait"), orientation_failed(), turned_right()],
            ),
            ("tap", vec![gone()]),
            ("release", vec![released()]),
        ],
        home,
    );
    let host = host_of(
        &root,
        vec![ios_registration(ALIAS, instance_id(), Arc::clone(&acib))],
    );
    for (code, sent) in [
        ("capture_frame_stale", false),
        ("input_ios_failed", false),
        ("input_backend_operation_failed", true),
        ("input_ios_press_unsettled", false),
    ] {
        let verified = lab_tap_verified(&root, ALIAS, &package);
        assert_eq!(
            verified.receipt().state(),
            RuntimeReceiptState::Failed,
            "{code}"
        );
        let record = &verified.operation().record;
        assert_eq!(
            record
                .failure
                .as_ref()
                .map(|failure| (failure.code.as_str(), failure.stage)),
            Some((code, LabOperationStage::Input))
        );
        assert_eq!(record.input_returned, sent, "{code}");
        assert_eq!(record.input_action_id.is_some(), sent, "{code}");
        assert_eq!(record.input_intent.is_some(), sent, "{code}");
        assert_eq!(record.input_event.is_some(), sent, "{code}");
        assert_eq!(
            record.effect,
            if sent {
                EffectDisposition::Indeterminate
            } else {
                EffectDisposition::NotPerformed
            },
            "{code}"
        );
    }
    let mut asked = verbs(&acib);
    asked.retain(|verb| verb != "screenshot");
    assert_eq!(
        asked,
        [
            "orientation",
            "orientation",
            "orientation",
            "tap",
            "release"
        ],
        "one read for each tap, but none for the last, and one tap alone was sent"
    );
    assert!(instance_status(&host, ALIAS).resource_fence().is_none());
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}
