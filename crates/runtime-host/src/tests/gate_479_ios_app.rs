// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #479 IOS-APP (contracts/device-binding.md, "An iOS handset", "The application
// commands"; the coordinator's work order rd-1123/brief-479-ios-app.md): a bound iOS handset's
// application commands run through `acib`, a scripted child behind the registration's launcher
// (`gate_479_f3a`'s), on the registry's own registration. Launch, stop and restart complete, each
// stop naming `--via archived`; a stop that leaves the application running, no `acib` and a child
// out of time each fail that command alone with their cause, fencing nothing; a child that cannot
// be ended fences its handset alone; the handset stays unscheduled (its availability withdrawn
// under `device_system:ios`, its input refused); an Android handset's application command takes
// the adb path as before. The scripted child's time is its own, so no clock is read here. The key
// is a neutral fake; no identifier of a phone exists anywhere here.

use super::gate_369_s6c::{instance_status, send};
use super::gate_398_rd1b::resolved_handset;
use super::gate_479_f2::{availabilities, business_step};
use super::gate_479_f3a::{
    Child, KEY, SALT, STDERR_MARKER, ScriptedAcib, bound_ios, cause_of, count, events_of, host_of,
    ios_registration, names, stand_in_registration,
};
use super::instance_workers::phases;
use super::*;
use crate::codes::{HostCode, HostLocation};
use actingcommand_contract::RuntimeLifecyclePhase;
use actingcommand_contract::codes::{DeviceSelfCheckFailure, SharedCode};

/// The bundle the stand-in registration configures (`stand_in_registration`).
const BUNDLE: &str = "neutral.application";

/// `acib launch`'s answer: the bundle installed and launched, its pid.
fn launched() -> Child {
    Child::answering(
        format!(
            "{{\"command\":\"launch\",\"device\":3,\"bundle\":\"{BUNDLE}\",\"relaunch\":false,\"installed\":true,\"pid\":2357}}\n"
        )
        .into_bytes(),
        true,
    )
}

/// `acib stop --via archived`'s answer: the application ended.
fn stopped() -> Child {
    Child::answering(
        format!(
            "{{\"command\":\"stop\",\"device\":3,\"bundle\":\"{BUNDLE}\",\"via\":\"archived\",\"installed\":true,\"was_running\":true,\"signalled\":[2357],\"remaining\":[],\"running\":false,\"extension_pids\":[],\"located\":181}}\n"
        )
        .into_bytes(),
        true,
    )
}

/// `acib stop --via archived`'s answer: the application still runs after the kill.
fn still_running() -> Child {
    Child::answering(
        format!(
            "{{\"command\":\"stop\",\"device\":3,\"bundle\":\"{BUNDLE}\",\"via\":\"archived\",\"installed\":true,\"was_running\":true,\"signalled\":[2357],\"remaining\":[2357],\"running\":true,\"extension_pids\":[],\"located\":181,\"problem\":\"still_running\"}}\n"
        )
        .into_bytes(),
        false,
    )
}

/// A child that does not answer: it ends when the Runtime ends it, or (`end_confirmed` false)
/// not even then.
fn hanging(end_confirmed: bool) -> Child {
    Child {
        output: Vec::new(),
        status: None,
        end_confirmed,
    }
}

/// `action` on the application of `alias`, on the request's own claim.
fn command(
    host: &RuntimeHost,
    ids: &IdentifierIssuer,
    alias: &str,
    action: ApplicationLifecycleAction,
) -> RuntimeReceipt {
    send(
        host,
        RuntimeOperation::application_lifecycle(
            alias,
            ids.mint_holder_id().expect("holder"),
            action,
        ),
        4820,
    )
}

/// The verb of each child `acib` started, in order.
fn verbs(acib: &ScriptedAcib) -> Vec<String> {
    acib.arguments
        .lock()
        .expect("arguments")
        .iter()
        .map(|arguments| arguments.first().cloned().unwrap_or_default())
        .collect()
}

/// Each command's success: on a bound iOS handset a launch, a stop and a restart complete, one
/// `acib launch`, one `acib stop --via archived`, and a stop then a launch; each child names the
/// handset's key and the configured bundle, a stop always its way, none the salt; one
/// `application.completed` each.
#[test]
fn ios_app_h1_a_bound_ios_handsets_launch_stop_and_restart_complete_through_acib() {
    const ALIAS: &str = "neutral.iphone";
    let root = TempDir::new().expect("tempdir");
    let acib = ScriptedAcib::with(vec![launched(), stopped(), stopped(), launched()]);
    let host = host_of(
        &root,
        vec![ios_registration(ALIAS, instance_id(), Arc::clone(&acib))],
    );
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    for action in [
        ApplicationLifecycleAction::Launch,
        ApplicationLifecycleAction::Stop,
        ApplicationLifecycleAction::Restart,
    ] {
        let receipt = command(&host, &ids, ALIAS, action);
        assert_eq!(
            receipt.state(),
            RuntimeReceiptState::Completed,
            "{action:?}: {receipt:?}"
        );
        assert!(
            matches!(
                receipt.result(),
                Some(RuntimeResult::ApplicationLifecycleCompleted { action: done, .. })
                    if *done == action
            ),
            "{receipt:?}"
        );
    }
    assert_eq!(verbs(&acib), ["launch", "stop", "stop", "launch"]);
    for arguments in acib.arguments.lock().expect("arguments").iter() {
        assert!(
            arguments
                .windows(2)
                .any(|pair| pair == ["--device-key", KEY]),
            "{arguments:?}"
        );
        assert!(
            arguments
                .windows(2)
                .any(|pair| pair == ["--bundle", BUNDLE]),
            "{arguments:?}"
        );
        assert_eq!(
            arguments
                .windows(2)
                .any(|pair| pair == ["--via", "archived"]),
            arguments.first().map(String::as_str) == Some("stop"),
            "a stop names its way, a launch none: {arguments:?}"
        );
        assert!(arguments.iter().all(|argument| !argument.contains(SALT)));
    }
    let events = events_of(&host);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
    assert_eq!(count(&events, EventType::ApplicationCompleted), 3);
    assert_eq!(count(&events, EventType::ApplicationFailed), 0);
}

/// Each command's failures: a stop `acib` answers `still_running`, a restart whose stop does (no
/// launch is sent), a launch whose child does not answer in time (ended, its end confirmed) and a
/// launch on a handset whose registration knows no `acib` each fail
/// `application_backend_operation_failed` caused by `application_ios_failed` with its
/// `ios_application_problem`; nothing is fenced and the next launch completes. The child's errors
/// (a marker) and the salt reach no receipt and no record.
#[test]
fn ios_app_h2_a_failed_command_answers_its_cause_and_fences_nothing() {
    const ALIAS: &str = "neutral.iphone";
    const WITHOUT_ACIB: &str = "neutral.iphone.without.acib";
    let root = TempDir::new().expect("tempdir");
    let acib = ScriptedAcib::with(vec![
        still_running(),
        still_running(),
        hanging(true),
        launched(),
    ]);
    let host = host_of(
        &root,
        vec![
            ios_registration(ALIAS, instance_id(), Arc::clone(&acib)),
            stand_in_registration(WITHOUT_ACIB, instance_id()).with_handset(bound_ios()),
        ],
    );
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let mut receipts = Vec::new();
    for (alias, action, problem) in [
        (
            ALIAS,
            ApplicationLifecycleAction::Stop,
            "ios_application_still_running",
        ),
        (
            ALIAS,
            ApplicationLifecycleAction::Restart,
            "ios_application_still_running",
        ),
        (
            ALIAS,
            ApplicationLifecycleAction::Launch,
            "acib_no_answer_in_time",
        ),
        (
            WITHOUT_ACIB,
            ApplicationLifecycleAction::Launch,
            "acib_missing",
        ),
    ] {
        let receipt = command(&host, &ids, alias, action);
        assert_eq!(
            receipt.state(),
            RuntimeReceiptState::Failed,
            "{action:?}: {receipt:?}"
        );
        assert_eq!(
            receipt.outcome().code().as_str(),
            SharedCode::ApplicationBackendOperationFailed
                .code()
                .as_str(),
            "{receipt:?}"
        );
        let cause = cause_of(&receipt, HostCode::ApplicationIosFailed.as_str())
            .unwrap_or_else(|| panic!("application_ios_failed: {receipt:?}"));
        assert_eq!(
            cause.values().get("ios_application_problem"),
            Some(&serde_json::json!(problem)),
            "{action:?}"
        );
        assert!(
            instance_status(&host, alias).resource_fence().is_none(),
            "{alias}: nothing fenced"
        );
        receipts.push(receipt);
    }
    let next = command(&host, &ids, ALIAS, ApplicationLifecycleAction::Launch);
    assert_eq!(next.state(), RuntimeReceiptState::Completed, "{next:?}");
    assert_eq!(
        verbs(&acib),
        ["stop", "stop", "launch", "launch"],
        "the restart sent no launch after its stop"
    );
    let events = events_of(&host);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
    for receipt in &receipts {
        let answered = format!("{receipt:?}");
        assert!(!answered.contains(STDERR_MARKER) && !answered.contains(SALT));
    }
    for event in &events {
        let recorded = format!("{:?}", event.payload());
        assert!(!recorded.contains(STDERR_MARKER), "{recorded}");
        assert!(!recorded.contains(SALT), "{recorded}");
    }
}

/// A child that does not answer and cannot be ended (`acib_not_ended`) leaves the command's
/// resources unconfirmed, which fences that handset alone; another iOS handset beside it still
/// launches, and the Runtime goes on.
#[test]
fn ios_app_h3_a_child_that_cannot_be_ended_fences_its_handset_alone() {
    const STUCK: &str = "neutral.iphone.a";
    const OTHER: &str = "neutral.iphone.b";
    let root = TempDir::new().expect("tempdir");
    let stuck = ScriptedAcib::with(vec![hanging(false)]);
    let other = ScriptedAcib::with(vec![launched()]);
    let host = host_of(
        &root,
        vec![
            ios_registration(STUCK, instance_id(), Arc::clone(&stuck)),
            ios_registration(OTHER, instance_id(), Arc::clone(&other)),
        ],
    );
    let ids = IdentifierIssuer::new().expect("identifier issuer");

    let failed = command(&host, &ids, STUCK, ApplicationLifecycleAction::Stop);
    assert_ne!(failed.state(), RuntimeReceiptState::Completed, "{failed:?}");
    assert!(
        names(failed.outcome(), HostCode::ApplicationIosFailed.as_str()),
        "{failed:?}"
    );
    assert!(
        instance_status(&host, STUCK).resource_fence().is_some(),
        "the handset whose child was not ended is fenced"
    );
    assert!(instance_status(&host, OTHER).resource_fence().is_none());
    let beside = command(&host, &ids, OTHER, ApplicationLifecycleAction::Launch);
    assert_eq!(beside.state(), RuntimeReceiptState::Completed, "{beside:?}");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

/// The handset stays unscheduled: two bound iOS handsets are the configuration's policy instances
/// (on the host's fake provider, whose application commands complete); after a person's launch,
/// stop and restart of the first, which reach its provider, its availability is still the one
/// withdrawal under `device_system:ios` the start wrote, its tap is still denied
/// `input_backend_open_failed` caused by `device_system_backend_missing`, and no preparation or
/// ladder record names it.
#[test]
fn ios_app_h4_an_ios_handset_stays_unscheduled_after_its_application_commands() {
    const IPHONE: &str = POLICY_INSTANCE_ALIAS;
    const IPHONE_B: &str = POLICY_INSTANCE_ALIAS_B;
    let root = TempDir::new().expect("tempdir");
    let (first, second) = (instance_id(), instance_id());
    let state = Arc::new(FakeState::default());
    let host = RuntimeHost::start(
        config(&root).with_policy_inputs(PolicyInputSnapshot::new(
            pending_policy_facts(),
            pending_policy_resources(),
        )),
        Arc::new(
            FakeProvider::from_entries([
                (IPHONE.to_owned(), first, Arc::clone(&state)),
                (IPHONE_B.to_owned(), second, Arc::new(FakeState::default())),
            ])
            .with_device_endpoints()
            .with_resolved_for(IPHONE, resolved_handset(IPHONE, first, bound_ios()))
            .with_resolved_for(IPHONE_B, resolved_handset(IPHONE_B, second, bound_ios())),
        ),
    )
    .expect("the start goes on beside iOS handsets");
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    for action in [
        ApplicationLifecycleAction::Launch,
        ApplicationLifecycleAction::Stop,
        ApplicationLifecycleAction::Restart,
    ] {
        let receipt = command(&host, &ids, IPHONE, action);
        assert_eq!(
            receipt.state(),
            RuntimeReceiptState::Completed,
            "{action:?}: {receipt:?}"
        );
    }
    assert_eq!(state.application_count.load(Ordering::Acquire), 3);

    let lease = send(
        &host,
        RuntimeOperation::acquire_lease(IPHONE, ids.mint_holder_id().expect("holder")),
        4825,
    );
    let Some(RuntimeResult::LeaseGranted { token }) = lease.result() else {
        panic!("a lease on the handset: {lease:?}");
    };
    let token = token.clone();
    let tapped = send(
        &host,
        RuntimeOperation::Input {
            token: token.clone(),
            action: InputAction::Tap { x: 10, y: 20 },
            frame: None,
        },
        4825,
    );
    assert_eq!(tapped.state(), RuntimeReceiptState::Denied, "{tapped:?}");
    assert_eq!(
        tapped.outcome().code().as_str(),
        DeviceSelfCheckFailure::InputBackendOpenFailed
            .code()
            .as_str()
    );
    assert!(
        cause_of(&tapped, HostCode::DeviceSystemBackendMissing.as_str()).is_some(),
        "{tapped:?}"
    );
    send(&host, RuntimeOperation::ReleaseLease { token }, 4825);
    assert_eq!(
        state.input_count.load(Ordering::Acquire),
        0,
        "no input reached it"
    );

    let events = events_of(&host);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
    assert_eq!(
        availabilities(&events, IPHONE),
        [(Some(false), "device_system:ios".to_owned())],
        "the one withdrawal of the start, and no other availability"
    );
    let attempted = phases(&events)
        .into_iter()
        .filter(|(event, _)| event.links().instance_id() == Some(&first))
        .filter(|(_, phase)| {
            matches!(
                phase,
                RuntimeLifecyclePhase::InstancePreparationFinished { .. }
                    | RuntimeLifecyclePhase::RecoveryLadderStarted { .. }
            )
        })
        .count();
    assert_eq!(attempted, 0, "no preparation or ladder names the handset");
}

/// An Android handset's application command takes the adb path as before: on one registry beside
/// a bound iOS handset, an Android handset bound to no device whose registration carries an `acib`
/// source too answers each command with the refusal of an unbound handset (its diagnostic stage
/// `device_endpoint_unbound`), never an iOS cause and never the iOS refusal, and no `acib` child is
/// started for it; the iOS handset's launch, beside it, is `acib`'s.
#[test]
fn ios_app_h5_an_android_handsets_application_command_takes_the_adb_path_as_before() {
    const PHONE: &str = "neutral.phone";
    const IPHONE: &str = "neutral.iphone";
    let phone_acib = ScriptedAcib::with(Vec::new());
    let iphone_acib = ScriptedAcib::with(vec![launched()]);
    let (phone, iphone) = (instance_id(), instance_id());
    let ios_source = ios_registration(IPHONE, iphone, Arc::clone(&iphone_acib));
    let android = ios_registration(PHONE, phone, Arc::clone(&phone_acib))
        .with_handset(HandsetEndpoint::Unbound);
    let registry = ExecutionBackendRegistry::new([android, ios_source]).expect("the registry");
    let kernel = ExecutionKernel::new(Arc::new(registry));
    for action in [
        ApplicationLifecycleAction::Launch,
        ApplicationLifecycleAction::Stop,
        ApplicationLifecycleAction::Restart,
    ] {
        let refused = kernel
            .control_application(PHONE, action, business_step(phone))
            .expect_err("an unbound handset runs nothing");
        assert_eq!(
            refused
                .failure_context()
                .diagnostic_detail()
                .map(|detail| detail.stage().as_str()),
            Some(HostLocation::DeviceEndpointUnbound.as_str()),
            "{action:?}"
        );
        assert_eq!(refused.failure_context().ios_application_failure(), None);
        assert!(!refused.failure_context().device_system_unsupported());
        let outcome =
            RuntimeHostError::execution(HostLocation::ExecuteApplicationBackend, &refused)
                .outcome();
        assert!(
            !names(&outcome, HostCode::ApplicationIosFailed.as_str()),
            "{outcome:?}"
        );
    }
    assert_eq!(
        phone_acib.launches(),
        0,
        "no acib child for the Android handset"
    );
    kernel
        .control_application(
            IPHONE,
            ApplicationLifecycleAction::Launch,
            business_step(iphone),
        )
        .expect("the iOS handset's launch is acib's");
    assert_eq!(verbs(&iphone_acib), ["launch"]);
    kernel.close().expect("close the kernel");
}
