// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #515 ACIPB-WIRE (contracts/device-binding.md, "The ACIPB backends"): through the host,
// with fakes and no device.
//
// - An input or an input open whose device failure carries an ACIPB cause lands on the existing
//   code that cause names, not fatal, its cause the value `acipb_problem`: another writer's seat
//   `device_in_use` (with the handset's label; never `input_backend_open_failed` or any other code
//   that climbs the ladder), a sleeping phone `device_asleep` (with the label), another application
//   in front `application_not_foreground`, a frame no longer the screen `capture_frame_stale`, and
//   any other cause the operation's own code (an outcome not known `input_backend_operation_failed`,
//   a handshake not done `input_backend_open_failed`).
// - A bound handset whose touch backend in effect is `acipb` is awake and unlocked by convention:
//   its run starts though its fake screen is dark and a keyguard with a credential shows, and
//   neither its start gate nor a sample reads its power or its keyguard or sends it anything; a
//   sample records both facts `by_convention`, and its thermal and battery are read as for any
//   handset.
//
// The serial is a neutral fake, distinct from the other test modules', and no record names it.

use super::gate_398_rd1b::bound;
use super::gate_398_rd2::{fact, instance_facts};
use super::*;
use crate::codes::{DeviceStateHostCode, HostCode};
use actingcommand_contract::RuntimeConfigManifest;
use actingcommand_contract::codes::{DeviceSelfCheckFailure, SharedCode};
use actingcommand_contract::outcome::{Code, Outcome};
use actingcommand_device::codes::DeviceStateCode;
use actingcommand_device::{
    AcipbFailure, AcipbProblem, AdbConfig, CaptureBackendChoice, CaptureBackendConfig, DeviceError,
    DeviceSerial, DeviceStateRead, DeviceTarget, MaaTouchConfig, StreamCaptureCode,
    TouchBackendChoice, TouchBackendConfig, handset_label,
};
use actingcommand_runtime_config::{
    DefaultsFile, annotate_settable, mechanism_rows, render_parameters,
};
use serde_json::json;

const SERIAL: &str = "TESTSERIAL5151";
const QUIET_MS: u64 = 3_600_000;

/// The device failure of an ACIPB operation with `problem` on the handset `alias`.
fn acipb_failure(problem: AcipbProblem, alias: &str) -> DeviceError {
    DeviceError::transient("neutral acipb failure")
        .with_acipb_failure(AcipbFailure::of(problem, handset_label(alias)))
}

/// The failed receipt of one reset on `alias`, whose input open (`at_open`) or whose input fails
/// with `error`.
fn failed_input(alias: &str, error: DeviceError, at_open: bool) -> RuntimeReceipt {
    let root = TempDir::new().expect("tempdir");
    let state = Arc::new(FakeState::default());
    if at_open {
        *state.input_open_error.lock().expect("input open error") = Some(error);
    } else {
        *state.input_error.lock().expect("input error") = Some(error);
    }
    let host = host_with_state(&root, alias, Arc::clone(&state));
    let mut client = TestClient::connect(&host);
    let (_, token) = client.acquire(alias);
    let input = client.request(RuntimeOperation::Input {
        frame: None,
        token,
        action: InputAction::Reset,
    });
    let receipt = client.send(&input);
    drop(client);
    assert!(host.fatal_error().expect("health").is_none());
    host.close().expect("close host");
    receipt
}

#[test]
fn acipb_wire_a_failure_lands_on_the_code_its_cause_names_and_a_busy_seat_never_on_a_ladder_code() {
    const ALIAS: &str = "node.acipb";
    let label = handset_label(ALIAS);
    let cases: [(AcipbProblem, bool, Code, bool); 7] = [
        (
            AcipbProblem::WriterBusy,
            true,
            DeviceStateHostCode::InUse.code(),
            true,
        ),
        (
            AcipbProblem::WriterBusy,
            false,
            DeviceStateHostCode::InUse.code(),
            true,
        ),
        (
            AcipbProblem::InputUnavailable,
            true,
            DeviceStateCode::DeviceAsleep.code(),
            true,
        ),
        (
            AcipbProblem::NotInFront,
            false,
            HostCode::ApplicationNotForeground.code(),
            false,
        ),
        (
            AcipbProblem::FrameStale,
            false,
            StreamCaptureCode::CaptureFrameStale.code(),
            false,
        ),
        (
            AcipbProblem::OutcomeUnknown,
            false,
            SharedCode::InputBackendOperationFailed.code(),
            false,
        ),
        (
            AcipbProblem::VersionUnsupported,
            true,
            DeviceSelfCheckFailure::InputBackendOpenFailed.code(),
            false,
        ),
    ];
    for (problem, at_open, code, labelled) in cases {
        let case = format!(
            "{} at {}",
            problem.as_str(),
            if at_open { "open" } else { "input" }
        );
        let receipt = failed_input(ALIAS, acipb_failure(problem, ALIAS), at_open);
        assert_eq!(receipt.state(), RuntimeReceiptState::Failed, "{case}");
        assert!(
            !receipt.error_projection().expect("the failure").fatal,
            "{case}"
        );
        let outcome: Outcome = receipt.outcome().clone();
        assert!(outcome.is(code), "{case}: {outcome:?}");
        assert_eq!(
            outcome_str(&outcome, "acipb_problem"),
            Some(problem.as_str()),
            "{case}"
        );
        assert_eq!(
            outcome_str(&outcome, "device_label"),
            labelled.then_some(label.as_str()),
            "{case}"
        );
        if problem == AcipbProblem::WriterBusy {
            for ladder in [
                DeviceSelfCheckFailure::InputBackendOpenFailed.code(),
                SharedCode::InputBackendOperationFailed.code(),
            ] {
                assert!(!outcome.is(ladder), "{case}: {outcome:?}");
            }
        }
    }
}

/// The configuration manifest of a start whose sampler stays quiet (an hour), as actingd
/// assembles it.
fn quiet_manifest() -> RuntimeConfigManifest {
    let (_, defaults) = DefaultsFile::shipped().expect("the defaults file parses");
    let mut parameters = render_parameters(
        &mechanism_rows(),
        &[],
        &defaults,
        &json!({"device_state": {"sample_interval_ms": QUIET_MS, "fact_ttl_ms": QUIET_MS}}),
        &|_| None,
    )
    .expect("the sections resolve");
    annotate_settable(&mut parameters).expect("every key is in the key table");
    RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters,
    }
}

/// The registry's resolution of the handset `alias` bound to `SERIAL`, both its backends `acipb`.
fn acipb_handset(alias: &str, instance_id: InstanceId) -> ResolvedExecutionInstance {
    let target = DeviceTarget {
        serial: Some(DeviceSerial::handset(SERIAL, alias)),
        port: 0,
        connect: false,
        ..DeviceTarget::default()
    };
    let adb = AdbConfig {
        adb_path: "neutral-adb".to_owned(),
        ..AdbConfig::default()
    };
    let registration = ExecutionBackendRegistration::new(
        alias,
        instance_id,
        "neutral.application",
        TouchBackendConfig::new(adb.clone(), target.clone(), MaaTouchConfig::default())
            .with_requested(TouchBackendChoice::Acipb),
        CaptureBackendConfig::new(adb, target).with_requested(CaptureBackendChoice::Acipb),
    )
    .expect("handset registration")
    .with_handset(bound(alias, SERIAL));
    ExecutionBackendRegistry::new([registration])
        .expect("handset registry")
        .resolve(alias)
        .expect("registered handset")
}

/// The reads of `handset` that were `reads`.
fn reads_of(handset: &FakeHandset, reads: &[DeviceStateRead]) -> usize {
    handset
        .commands()
        .into_iter()
        .filter(|command| matches!(command, FakeHandsetCommand::Read(made) if reads.contains(made)))
        .count()
}

#[test]
fn acipb_wire_a_handset_whose_touch_is_acipb_is_awake_and_unlocked_by_convention() {
    let root = TempDir::new().expect("tempdir");
    let state = Arc::new(FakeState::default());
    state.observed_open.store(true, Ordering::Release);
    let handset = Arc::new(FakeHandset::default());
    let handset_id = instance_id();
    let host = RuntimeHost::start(
        config(&root)
            .with_policy_inputs(PolicyInputSnapshot::new(
                pending_policy_facts(),
                pending_policy_resources(),
            ))
            .with_config_manifest(quiet_manifest()),
        Arc::new(
            FakeProvider::from_entries([(
                POLICY_INSTANCE_ALIAS.to_owned(),
                handset_id,
                Arc::clone(&state),
            )])
            .with_device_endpoints()
            .with_resolved_for(
                POLICY_INSTANCE_ALIAS,
                acipb_handset(POLICY_INSTANCE_ALIAS, handset_id),
            )
            .with_handset(POLICY_INSTANCE_ALIAS, Arc::clone(&handset)),
        ),
    )
    .expect("runtime host with an ACIPB handset");
    // A dark screen and a keyguard with a credential, which no read of power or keyguard may see.
    handset.script(|fake| {
        fake.screen = "Asleep";
        fake.keyguard_showing = true;
        fake.keyguard_secure = true;
    });
    let package = super::gate_369s5::direct_run_package(&root, &state);
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let receipt = host
        .process_request_for_test(
            &runtime_request(
                &ids,
                RuntimeOperation::run_contained_task(
                    POLICY_INSTANCE_ALIAS,
                    ids.mint_holder_id().expect("holder"),
                    ContainedTaskRequest::new(package).expect("task request"),
                ),
            ),
            ConnectionId::new(515).expect("connection"),
        )
        .expect("the run's receipt");
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    assert!(
        state.input_count.load(Ordering::Acquire) > 0,
        "the run started"
    );
    assert!(handset.actions().is_empty(), "nothing woken or dismissed");
    let power_and_keyguard = [DeviceStateRead::Power, DeviceStateRead::Keyguard];
    assert_eq!(reads_of(&handset, &power_and_keyguard), 0);
    assert!(
        reads_of(&handset, &[DeviceStateRead::Thermal]) > 0,
        "the start gate's thermal stays"
    );

    host.device_state_sample_for_test().expect("a sample");
    assert_eq!(reads_of(&handset, &power_and_keyguard), 0);
    assert!(handset.actions().is_empty());
    let facts = instance_facts(&host, handset_id);
    for key in ["device.screen", "device.keyguard"] {
        assert_eq!(
            fact(&facts, key),
            Some(ContractFactValue::String("by_convention".to_owned())),
            "{key}"
        );
    }
    assert!(
        fact(&facts, "device.battery").is_some(),
        "the battery is read"
    );
    let events = host
        .query_persisted_events_for_test(EventQuery::default())
        .expect("ledger events");
    for event in &events {
        let shown = format!("{:?}", event.payload());
        assert!(!shown.contains(SERIAL), "a record names the serial");
    }
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}
