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
// - Fix round 1: an input an instance whose touch is ACIPB does not perform is denied at its
//   admission, before its intent, nothing sent, on a code of no ladder class: a coordinate input
//   with no frame `input_acipb_frame_required`; a point outside its frame, a long tap held past the
//   idle time of the touch's open less a second, a text and another key `input_acipb_unsupported`,
//   each its cause `acipb_problem`. One the session refuses after the admission lands on the same
//   code, denied, its record saying its effect not performed. A busy seat or a sleeping phone at a
//   self-check's open makes the instance unavailable with `device_in_use` or `device_asleep`.
// - Workflow #515 S2d (contracts/backend-open-observation.md, "ACIPB"): the record of a stream of
//   frames started again inside a capture is an info one whatever ended the stream before it, and
//   its `warnings` say what did.
//
// The serial is a neutral fake, distinct from the other test modules', and no record names it.

use super::gate_398_rd1b::bound;
use super::gate_398_rd2::{fact, instance_facts};
use super::*;
use crate::codes::{DeviceStateHostCode, HostCode};
use actingcommand_contract::codes::{DeviceSelfCheckFailure, SharedCode};
use actingcommand_contract::outcome::{Code, CodeStr, LadderClass, Outcome};
use actingcommand_contract::{
    BackendObservationStatus, BackendOpenEntry, BackendOpenReport, BackendOpenSource,
    InputFrameReference, InstanceStuckRecovery, LifecycleNativeDetail, RuntimeConfigManifest,
    RuntimePayload, SchedulingResumeSelfCheck,
};
use actingcommand_device::codes::DeviceStateCode;
use actingcommand_device::{
    AcipbFailure, AcipbProblem, AdbConfig, BackendOpenObservation, CaptureBackendChoice,
    CaptureBackendConfig, DeviceError, DeviceSerial, DeviceStateRead, DeviceTarget, MaaTouchConfig,
    StreamCaptureCode, TouchBackendChoice, TouchBackendConfig, handset_label,
};
use actingcommand_runtime_config::{
    DefaultsFile, annotate_settable, ladder_class_of, mechanism_rows, render_parameters,
};
use serde_json::json;

const SERIAL: &str = "TESTSERIAL5151";
const QUIET_MS: u64 = 3_600_000;

/// The device failure of an ACIPB operation with `problem` on the handset `alias`.
pub(super) fn acipb_failure(problem: AcipbProblem, alias: &str) -> DeviceError {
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
/// Workflow #526 rest here: shared with `gate_526_standby_here`, as is `reads_of` (`pub(super)`).
pub(super) fn acipb_handset(alias: &str, instance_id: InstanceId) -> ResolvedExecutionInstance {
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
pub(super) fn reads_of(handset: &FakeHandset, reads: &[DeviceStateRead]) -> usize {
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

/// The fake device of an instance whose touch and capture are `acipb`, its touch's last open
/// having read an idle time of 10 s.
fn acipb_state() -> Arc<FakeState> {
    let state = Arc::new(FakeState::default());
    *state.backends.lock().expect("fake backends") = Some(("acipb".to_owned(), "acipb".to_owned()));
    state.acipb_idle_ms.store(10_000, Ordering::Release);
    state
}

/// Whether `code` is of no ladder class: no trigger item of the recovery ladder counts it.
fn climbs_no_ladder(code: Code) -> bool {
    ladder_class_of(code.as_str()) == Some(LadderClass::NotApplicable)
}

/// Fix round 1 (the review's first must, the coordinator's item 4): on an instance whose touch is
/// ACIPB, a tap with no frame, a tap outside its frame, a long tap held 9.5 s (past the 10 s idle
/// time less a second), a text and another key are each denied at the input's admission, its code
/// of no ladder class and its cause `acipb_problem`: no input record is written (no intent, so no
/// stability window counts it), nothing reaches the device, and the lease is kept.
#[test]
fn acipb_wire_fix1_an_input_its_touch_does_not_perform_is_denied_before_its_intent() {
    const ALIAS: &str = "node.acipb.admission";
    let root = TempDir::new().expect("tempdir");
    let state = acipb_state();
    let host = host_with_state(&root, ALIAS, Arc::clone(&state));
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let frame = InputFrameReference {
        frame_id: *ids.mint_frame_id().expect("frame id").transport(),
        width: 2400,
        height: 1080,
    };
    let mut client = TestClient::connect(&host);
    let (_, token) = client.acquire(ALIAS);
    let frame_required = HostCode::InputAcipbFrameRequired.code();
    let unsupported = HostCode::InputAcipbUnsupported.code();
    let cases = [
        (
            None,
            InputAction::Tap { x: 100, y: 100 },
            frame_required,
            AcipbProblem::FrameMissing,
        ),
        (
            Some(frame),
            InputAction::Tap { x: 2400, y: 540 },
            unsupported,
            AcipbProblem::PointOutside,
        ),
        (
            Some(frame),
            InputAction::LongTap {
                x: 1200,
                y: 540,
                duration_ms: 9_500,
            },
            unsupported,
            AcipbProblem::PlanUnusable,
        ),
        (
            None,
            InputAction::Text {
                text: "neutral".to_owned(),
            },
            unsupported,
            AcipbProblem::TextUnsupported,
        ),
        (
            None,
            InputAction::Key {
                key: "home".to_owned(),
            },
            unsupported,
            AcipbProblem::KeyUnsupported,
        ),
    ];
    for (frame, action, code, problem) in cases {
        let request = client.request(RuntimeOperation::Input {
            frame,
            token: token.clone(),
            action,
        });
        let receipt = client.send(&request);
        assert_eq!(
            receipt.state(),
            RuntimeReceiptState::Denied,
            "{problem}: {receipt:?}"
        );
        let outcome: Outcome = receipt.outcome().clone();
        assert!(outcome.is(code), "{problem}: {outcome:?}");
        assert_eq!(
            outcome_str(&outcome, "acipb_problem"),
            Some(problem.as_str()),
            "{problem}"
        );
        assert!(climbs_no_ladder(code), "{problem}");
    }
    let events = host
        .query_persisted_events_for_test(EventQuery::default())
        .expect("the ledger");
    assert!(
        !events.iter().any(|event| matches!(
            event.event_type(),
            EventType::InputIntent | EventType::InputFailed | EventType::InputCommitted
        )),
        "no input record"
    );
    assert_eq!(state.input_count.load(Ordering::Acquire), 0, "nothing sent");
    let release = client.request(RuntimeOperation::ReleaseLease { token });
    assert_eq!(
        client.send(&release).state(),
        RuntimeReceiptState::Completed,
        "the lease was kept"
    );
    drop(client);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

/// Fix round 1: what the session refuses after the admission, before anything is pressed (no
/// frame, a point outside it, a plan it does not take), lands on the admission's code: the input is
/// denied, its one input record says its effect not performed (never unknown), nothing is
/// committed, and its code is of no ladder class.
#[test]
fn acipb_wire_fix1_a_refusal_the_session_meets_is_recorded_not_performed() {
    const ALIAS: &str = "node.acipb.session";
    for (problem, code) in [
        (
            AcipbProblem::FrameMissing,
            HostCode::InputAcipbFrameRequired.code(),
        ),
        (
            AcipbProblem::PointOutside,
            HostCode::InputAcipbUnsupported.code(),
        ),
        (
            AcipbProblem::PlanUnusable,
            HostCode::InputAcipbUnsupported.code(),
        ),
    ] {
        let root = TempDir::new().expect("tempdir");
        let state = Arc::new(FakeState::default());
        *state.input_error.lock().expect("input error") = Some(acipb_failure(problem, ALIAS));
        let host = host_with_state(&root, ALIAS, Arc::clone(&state));
        let mut client = TestClient::connect(&host);
        let (_, token) = client.acquire(ALIAS);
        let input = client.request(RuntimeOperation::Input {
            frame: None,
            token,
            action: InputAction::Reset,
        });
        let receipt = client.send(&input);
        assert_eq!(
            receipt.state(),
            RuntimeReceiptState::Denied,
            "{problem}: {receipt:?}"
        );
        let outcome: Outcome = receipt.outcome().clone();
        assert!(outcome.is(code), "{problem}: {outcome:?}");
        assert_eq!(
            outcome_str(&outcome, "acipb_problem"),
            Some(problem.as_str()),
            "{problem}"
        );
        assert!(climbs_no_ladder(code), "{problem}");
        let events = host
            .query_persisted_events_for_test(EventQuery::default())
            .expect("the ledger");
        let effects = events
            .iter()
            .filter_map(|event| match event.payload() {
                EventPayload::Input(InputPayload::Failed(failed)) => {
                    Some(failed.effect_disposition())
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(effects, [EffectDisposition::NotPerformed], "{problem}");
        assert!(
            !events
                .iter()
                .any(|event| event.event_type() == EventType::InputCommitted),
            "{problem}: nothing committed"
        );
        drop(client);
        assert!(host.fatal_error().expect("runtime health").is_none());
        host.close().expect("close host");
    }
}

/// The failure of an ACIPB touch open with `problem` on the handset `alias`, its failed report
/// attached as the open records it.
pub(super) fn acipb_open_failure(problem: AcipbProblem, alias: &str) -> DeviceError {
    let mut report = BackendOpenReport::unobserved(BackendOpenEntry::Input);
    report.source = BackendOpenSource::Native;
    report.requested = "acipb".to_owned();
    report.serial_configured = Some(true);
    report.connection = BackendObservationStatus::Failed;
    actingcommand_device::observe_open_failure(report, acipb_failure(problem, alias))
}

/// Fix round 1 (the review's second must, the coordinator's item 5): a person's self-check whose
/// input open meets another writer's seat, or a sleeping phone, fails with `device_in_use`, or
/// `device_asleep`, and the instance is unavailable by its self-check with that code, never
/// `input_backend_open_failed`.
#[test]
fn acipb_wire_fix1_a_busy_or_sleeping_open_makes_its_instance_unavailable_with_its_landing() {
    for (problem, landed) in [
        (AcipbProblem::WriterBusy, DeviceStateHostCode::InUse.code()),
        (
            AcipbProblem::InputUnavailable,
            DeviceStateCode::DeviceAsleep.code(),
        ),
    ] {
        let root = TempDir::new().expect("tempdir");
        let state = Arc::new(FakeState::default());
        let host = RuntimeHost::start(
            config(&root)
                .with_config_manifest(quiet_manifest())
                .with_stuck_recovery(BTreeMap::from([(
                    POLICY_INSTANCE_ALIAS.to_owned(),
                    InstanceStuckRecovery {
                        enabled: false,
                        cooldown_secs: 600,
                    },
                )])),
            Arc::new(
                FakeProvider::one(POLICY_INSTANCE_ALIAS, instance_id(), Arc::clone(&state))
                    .with_device_endpoints(),
            ),
        )
        .expect("runtime host");
        state.observed_open.store(true, Ordering::Release);
        *state.input_open_error.lock().expect("input open error") =
            Some(acipb_open_failure(problem, POLICY_INSTANCE_ALIAS));
        let ids = IdentifierIssuer::new().expect("identifier issuer");
        let receipt = host
            .process_request_for_test(
                &runtime_request(
                    &ids,
                    RuntimeOperation::SelfCheckInstance {
                        instance_alias: POLICY_INSTANCE_ALIAS.to_owned(),
                        accept_name: None,
                    },
                ),
                ConnectionId::new(5_153).expect("connection"),
            )
            .expect("self-check receipt");
        let Some(RuntimeResult::InstanceSelfChecked {
            selfcheck: SchedulingResumeSelfCheck { failure_code, .. },
            ..
        }) = receipt.result()
        else {
            panic!("{problem}: a self-check result: {receipt:?}");
        };
        assert_eq!(failure_code.as_deref(), Some(landed.as_str()), "{problem}");
        let unavailable = host
            .unavailable_for_test(POLICY_INSTANCE_ALIAS)
            .expect("the probes' state")
            .expect("unavailable by its self-check");
        assert_eq!(
            unavailable.cause.as_ref().map(CodeStr::as_str),
            Some(landed.as_str()),
            "{problem}"
        );
        assert!(host.fatal_error().expect("runtime health").is_none());
        host.close().expect("close host");
    }
}

/// Workflow #515 S2d: a capture whose stream was started again records that open, as an info record
/// in every case: the record carries no outcome, so its severity is its event type's category
/// (`runtime.lifecycle_observed`: info). Why the stream was started again is in its `warnings`, word
/// for word: `idle` (nobody asked for a frame for a while), `expired` (it gave all its frames),
/// `broken`, `stuck`, and beside the first of them that the touch's times were dropped.
#[test]
fn acipb_s2d_a_stream_started_again_is_an_info_record_whose_warnings_say_why() {
    const ALIAS: &str = "node.acipb.stream";
    let cases: [(&[&str], EventSeverity); 5] = [
        (&["stream_reopened idle"], EventSeverity::Info),
        (&["stream_reopened expired"], EventSeverity::Info),
        (&["stream_reopened broken"], EventSeverity::Info),
        (&["stream_reopened stuck"], EventSeverity::Info),
        (
            &["stream_reopened idle", "phone_clock touch_dropped"],
            EventSeverity::Info,
        ),
    ];
    let root = TempDir::new().expect("tempdir");
    let state = Arc::new(FakeState::default());
    let host = host_with_state(&root, ALIAS, Arc::clone(&state));
    let mut client = TestClient::connect(&host);
    for (words, _) in cases {
        let mut report = BackendOpenReport::unobserved(BackendOpenEntry::Capture);
        report.source = BackendOpenSource::Native;
        report.requested = "acipb".to_owned();
        report.selected = Some("acipb".to_owned());
        report.serial_configured = Some(true);
        report.status = BackendObservationStatus::Passed;
        report.connection = BackendObservationStatus::Passed;
        report.capture_check = BackendObservationStatus::Passed;
        report.frame_width = Some(4);
        report.frame_height = Some(3);
        report.warnings = words
            .iter()
            .map(|word| LifecycleNativeDetail::new(*word, false))
            .collect();
        state
            .opened_in_capture
            .lock()
            .expect("opens in a capture")
            .push(BackendOpenObservation::new(report));
        let observe = client.request(RuntimeOperation::ObserveReadonly {
            instance_alias: ALIAS.to_owned(),
        });
        let receipt = client.send(&observe);
        assert_eq!(
            receipt.state(),
            RuntimeReceiptState::Completed,
            "{words:?}: {receipt:?}"
        );
    }
    let events = host
        .query_persisted_events_for_test(EventQuery::default())
        .expect("the ledger");
    let recorded = events
        .iter()
        .filter_map(|event| {
            let EventPayload::Runtime(RuntimePayload::LifecycleObserved(value)) = event.payload()
            else {
                return None;
            };
            let report = value
                .backend_open()
                .filter(|report| report.requested == "acipb")?;
            let words = report
                .warnings
                .iter()
                .map(|warning| warning.text().to_owned())
                .collect::<Vec<_>>();
            Some((words, event.severity()))
        })
        .collect::<Vec<_>>();
    let expected = cases
        .iter()
        .map(|(words, severity)| {
            let words = words.iter().map(|word| (*word).to_owned()).collect();
            (words, *severity)
        })
        .collect::<Vec<(Vec<String>, EventSeverity)>>();
    assert_eq!(recorded, expected);
    drop(client);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}
