// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #515 FOCUS-READ, the client's half, over `ScriptedRuntime`, with no sleep and no
// device.
// 1. `foreground_view` sends `ForegroundView` with its one member as given and answers the view
//    the Runtime answered; a Runtime that does not know the kind (revision 30 or lower) ends the
//    connection, which is `runtime_operation_unsupported`, settled; a view that names another
//    instance is unexpected.
// 2. The input proxy's close after an input the Runtime answered `failed` with a backend failure:
//    the Runtime released the lease itself, so the close's release is answered `lease_mismatch` or
//    `lease_missing`; the close succeeds, the input's own failure is reported as it came, not
//    raised, and nothing says the input backend failed to close.
// 3. Every other close failure is reported as before: a release refused `lease_mismatch` after an
//    input that was committed or denied, and a release refused for another reason after a backend
//    failure.
// 4. Fix round 1, the heartbeat's way to the same lease: after the input that ended with a backend
//    failure one beat of the manual heartbeat sends a renewal the Runtime refuses `lease_mismatch`,
//    which ends the heartbeat before the close; the close succeeds all the same (the heartbeat's
//    refusal, its stop that finds it ended and the release are the Runtime's own release), and the
//    Lab's combination is the input's failure alone. The same refusal after a committed input still
//    fails the close.
// The instances and the packages are made up.

use crate::input::{HeartbeatTimer, RuntimeInputAuthority};
use crate::test_support::{ScriptedAnswer, ScriptedConnection, ScriptedRuntime};
use crate::{
    ClientCode, ClientLocation, DEFAULT_RUNTIME_HEARTBEAT_INTERVAL, RuntimeClient,
    RuntimeClientConfig, RuntimeClientErrorClass, RuntimeClientResult, RuntimeInputProxy,
};
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::{Detail, Outcome, OutcomeEnvelope};
use actingcommand_contract::{
    DisplayFocusView, EventActor, EventSource, ForegroundActivityView, ForegroundView,
    IdentifierIssuer, InputAction, LeaseToken, OwnerEpoch, RUNTIME_RECEIPT_SCHEMA_VERSION,
    RuntimeErrorCode, RuntimeErrorProjection, RuntimeOperation, RuntimeOperationKind,
    RuntimeReceipt, RuntimeReceiptState, RuntimeRequest, RuntimeResult, WindowFocusKind,
};
use actingcommand_device::{DeviceError, DeviceErrorSeverity, combine_operation_and_close};
use serde_json::json;
use std::path::Path;
use std::time::Duration;
use tempfile::TempDir;

/// An IO budget no answered exchange of these tests comes near.
const IO: Duration = Duration::from_secs(10);
const INSTANCE: &str = "node-01";
const OTHER_INSTANCE: &str = "node-02";
/// The granted lease's expiry.
const GRANTED_EXPIRY_MS: u64 = 60_000;
/// What Lab's combination of an input and its close says when the close failed too.
const CLOSE_FAILED_TOO: &str = "additionally failed to close input backend";

fn connect(state_root: &Path, channel: crate::RuntimeChannel) -> RuntimeClient {
    let (actor, source) = match channel {
        crate::RuntimeChannel::Lab => (EventActor::Lab, EventSource::Lab),
        _ => (EventActor::Cli, EventSource::Cli),
    };
    RuntimeClient::connect(
        RuntimeClientConfig::new(state_root, channel, actor, source).with_io_timeout(IO),
    )
    .expect("runtime client")
}

/// A completed receipt of `request` carrying `result`, its outcome the kind's success code.
fn completed(request: &RuntimeRequest, result: RuntimeResult) -> ScriptedAnswer {
    let code = request
        .operation()
        .kind()
        .success_code()
        .expect("the kind completes with its own code");
    let receipt = json!({
        "schema_version": RUNTIME_RECEIPT_SCHEMA_VERSION,
        "request_id": request.request_id(),
        "correlation_id": request.correlation_id(),
        "state": "completed",
        "result": result,
        "outcome": OutcomeEnvelope::new(&Outcome::new(code), Detail::Full),
    });
    let receipt: RuntimeReceipt =
        serde_json::from_value(receipt).expect("a completed scripted receipt");
    receipt.validate().expect("the completed receipt validates");
    ScriptedAnswer::Receipt(Box::new(receipt))
}

/// `instance_alias`'s view: the game resumed, a dialog's window in front of display 0 and the
/// notification shade in front of display 2.
fn view(instance_alias: &str) -> ForegroundView {
    ForegroundView {
        instance_alias: instance_alias.to_owned(),
        resumed: Some(ForegroundActivityView {
            package: "com.example.game".to_owned(),
            user: Some(0),
        }),
        displays: vec![
            DisplayFocusView {
                display_id: 0,
                focus: WindowFocusKind::Application,
                package: Some("com.example.dialog".to_owned()),
                window: None,
                user: Some(0),
            },
            DisplayFocusView {
                display_id: 2,
                focus: WindowFocusKind::SystemWindow,
                package: None,
                window: Some("NotificationShade".to_owned()),
                user: Some(0),
            },
        ],
    }
}

// 1: the request as given, the view as answered, an older Runtime and another instance's view.
#[test]
fn focus_read_c1_foreground_view_sends_its_member_and_answers_the_view() {
    let root = TempDir::new().expect("tempdir");
    let runtime = ScriptedRuntime::start(root.path(), |_| {
        vec![ScriptedConnection::new().request(|request| {
            completed(
                request,
                RuntimeResult::ForegroundViewed {
                    view: view(INSTANCE),
                },
            )
        })]
    });
    let client = connect(root.path(), crate::RuntimeChannel::Cli);
    assert_eq!(
        client.foreground_view(INSTANCE).expect("the view"),
        view(INSTANCE)
    );
    drop(client);
    let record = runtime.finish();
    assert!(record.unscripted.is_empty(), "{:?}", record.unscripted);
    let sent = record.connections[0]
        .requests
        .iter()
        .filter(|request| request.operation().kind() == RuntimeOperationKind::ForegroundView)
        .map(|request| serde_json::to_value(request.operation()).expect("encode the operation"))
        .collect::<Vec<_>>();
    assert_eq!(
        sent,
        [json!({"operation": "foreground_view", "instance_alias": INSTANCE})]
    );

    let root = TempDir::new().expect("tempdir");
    let runtime = ScriptedRuntime::start(root.path(), |_| {
        vec![
            ScriptedConnection::new().request(|_| ScriptedAnswer::Close),
            ScriptedConnection::new(),
        ]
    });
    let client = connect(root.path(), crate::RuntimeChannel::Cli);
    let error = client
        .foreground_view(INSTANCE)
        .expect_err("an older Runtime");
    drop(client);
    assert_eq!(
        error.code().as_str(),
        ClientCode::RuntimeOperationUnsupported.code().as_str(),
        "{error:?}"
    );
    assert_eq!(
        error.operation().as_str(),
        ClientLocation::RuntimeForegroundView.location().as_str()
    );
    assert_ne!(error.disposition(), RuntimeClientErrorClass::Uncertain);
    let record = runtime.finish();
    assert!(record.unscripted.is_empty(), "{:?}", record.unscripted);

    let root = TempDir::new().expect("tempdir");
    let runtime = ScriptedRuntime::start(root.path(), |_| {
        vec![ScriptedConnection::new().request(|request| {
            completed(
                request,
                RuntimeResult::ForegroundViewed {
                    view: view(OTHER_INSTANCE),
                },
            )
        })]
    });
    let client = connect(root.path(), crate::RuntimeChannel::Cli);
    let error = client
        .foreground_view(INSTANCE)
        .expect_err("another instance's view");
    drop(client);
    assert_eq!(
        error.code().as_str(),
        ClientCode::RuntimeResultUnexpected.code().as_str(),
        "{error:?}"
    );
    runtime.finish();
}

/// The lease the scripted Runtime grants for `request`, an acquisition, in `owner_epoch`.
fn granted(request: &RuntimeRequest, owner_epoch: OwnerEpoch) -> ScriptedAnswer {
    let RuntimeOperation::AcquireLease { holder_id, .. } = request.operation() else {
        panic!("an acquisition, got {:?}", request.operation())
    };
    let issuer = IdentifierIssuer::new().expect("identifier issuer");
    let token = LeaseToken::new(
        owner_epoch,
        *issuer.mint_lease_id().expect("lease id").transport(),
        *issuer.mint_instance_id().expect("instance id").transport(),
        *holder_id,
        GRANTED_EXPIRY_MS,
    )
    .expect("granted token");
    ScriptedAnswer::answered(
        request,
        RuntimeReceiptState::Admitted,
        RuntimeResult::LeaseGranted { token },
    )
}

/// The input's answer: committed.
fn committed(request: &RuntimeRequest) -> ScriptedAnswer {
    assert!(
        matches!(request.operation(), RuntimeOperation::Input { .. }),
        "an input, got {:?}",
        request.operation()
    );
    let action_id = *IdentifierIssuer::new()
        .expect("identifier issuer")
        .mint_action_id()
        .expect("action id")
        .transport();
    ScriptedAnswer::completed(request, RuntimeResult::InputCommitted { action_id })
}

/// The input's answer: `failed` with a backend failure, after which a Runtime releases the lease.
fn backend_failed(request: &RuntimeRequest) -> ScriptedAnswer {
    assert!(
        matches!(request.operation(), RuntimeOperation::Input { .. }),
        "an input, got {:?}",
        request.operation()
    );
    ScriptedAnswer::failed(
        request,
        RuntimeReceiptState::Failed,
        RuntimeErrorProjection::new(RuntimeErrorCode::BackendOperationFailed, false)
            .receipt_outcome(Some(SharedCode::InputBackendOperationFailed.code()), None),
    )
}

/// The input's answer: denied before anything was sent, the lease kept.
fn denied(request: &RuntimeRequest) -> ScriptedAnswer {
    assert!(
        matches!(request.operation(), RuntimeOperation::Input { .. }),
        "an input, got {:?}",
        request.operation()
    );
    ScriptedAnswer::failed(
        request,
        RuntimeReceiptState::Denied,
        RuntimeErrorProjection::new(RuntimeErrorCode::InvalidRequest, false)
            .receipt_outcome(None, None),
    )
}

/// The release's answer: refused with `code`.
fn release_refused(request: &RuntimeRequest, code: RuntimeErrorCode) -> ScriptedAnswer {
    assert!(
        matches!(request.operation(), RuntimeOperation::ReleaseLease { .. }),
        "a release, got {:?}",
        request.operation()
    );
    ScriptedAnswer::failed(
        request,
        RuntimeReceiptState::Denied,
        RuntimeErrorProjection::new(code, false).receipt_outcome(None, None),
    )
}

/// One proxy's tap and close on a scripted Runtime that grants the lease, answers the tap with
/// `input` and the close's release with `release`: what the tap and the close returned, and how
/// many releases the connection received.
fn tap_then_close(
    input: fn(&RuntimeRequest) -> ScriptedAnswer,
    release: RuntimeErrorCode,
) -> (
    RuntimeClientResult<RuntimeReceipt>,
    RuntimeClientResult<()>,
    usize,
) {
    let root = TempDir::new().expect("tempdir");
    let runtime = ScriptedRuntime::start(root.path(), move |owner_epoch| {
        vec![
            ScriptedConnection::new()
                .request(move |request| granted(request, owner_epoch))
                .request(input)
                .request(move |request| release_refused(request, release)),
        ]
    });
    let client = connect(root.path(), crate::RuntimeChannel::Lab);
    let mut proxy = RuntimeInputProxy::connect_for_test(
        RuntimeInputAuthority::Client(client.clone()),
        INSTANCE,
        DEFAULT_RUNTIME_HEARTBEAT_INTERVAL,
        HeartbeatTimer::Manual,
    )
    .expect("the input proxy");
    let tapped = proxy.input(InputAction::Tap { x: 10, y: 20 });
    let closed = proxy.close();
    drop(proxy);
    drop(client);
    let record = runtime.finish();
    assert!(record.unscripted.is_empty(), "{:?}", record.unscripted);
    let releases = record.connections[0]
        .count(|operation| matches!(operation, RuntimeOperation::ReleaseLease { .. }));
    (tapped, closed, releases)
}

/// A client failure as the Lab hands it on: a device error of its own text and the client's
/// severity.
fn as_device(error: &crate::RuntimeClientError) -> DeviceError {
    if error.is_fatal() {
        DeviceError::fatal(error.to_string())
    } else {
        DeviceError::transient(error.to_string())
    }
}

/// The Lab's combination of the tap and the close (`combine_operation_and_close`).
fn combined(
    tapped: &RuntimeClientResult<RuntimeReceipt>,
    closed: &RuntimeClientResult<()>,
) -> Result<(), DeviceError> {
    combine_operation_and_close(
        tapped.as_ref().map(|_| ()).map_err(as_device),
        closed.as_ref().map(|_| ()).map_err(as_device),
    )
}

// 2: an input that ended with a backend failure, then the close whose release finds the lease gone
// (`lease_mismatch`, `lease_missing`): the close succeeds after sending its one release, the
// input's failure is the one the Runtime answered, not fatal, and the Lab's combination is that
// failure alone, its severity as it came and no word of a close that failed.
#[test]
fn focus_read_c2_the_close_after_a_backend_failure_takes_the_lease_as_released_by_the_runtime() {
    for release in [
        RuntimeErrorCode::LeaseMismatch,
        RuntimeErrorCode::LeaseMissing,
    ] {
        let (tapped, closed, releases) = tap_then_close(backend_failed, release);
        let failure = tapped.as_ref().expect_err("the input's backend failure");
        assert_eq!(
            failure
                .projection()
                .map(|projection| (projection.code, projection.fatal)),
            Some((RuntimeErrorCode::BackendOperationFailed, false)),
            "{failure:?}"
        );
        assert_eq!(
            failure.received_receipt().map(RuntimeReceipt::state),
            Some(RuntimeReceiptState::Failed)
        );
        assert!(closed.is_ok(), "{release:?}: {closed:?}");
        assert_eq!(releases, 1, "the close sends its release once");
        let lab = combined(&tapped, &closed).expect_err("the input's failure");
        assert_eq!(lab.severity(), DeviceErrorSeverity::Transient, "{lab:?}");
        assert!(!lab.message().contains(CLOSE_FAILED_TOO), "{lab:?}");
        assert_eq!(lab.message(), as_device(failure).message());
    }
}

// 3: every other close failure is reported as before. A release refused `lease_mismatch` after a
// committed input and after a denied one fails the close with that refusal; a release refused for
// another reason (`lease_expired`) after a backend failure fails it too, and the Lab's combination
// says the close failed.
#[test]
fn focus_read_c3_every_other_close_failure_is_reported_as_before() {
    type Answer = fn(&RuntimeRequest) -> ScriptedAnswer;
    let cases: [(Answer, RuntimeErrorCode); 3] = [
        (committed, RuntimeErrorCode::LeaseMismatch),
        (denied, RuntimeErrorCode::LeaseMismatch),
        (backend_failed, RuntimeErrorCode::LeaseExpired),
    ];
    for (input, release) in cases {
        let (tapped, closed, releases) = tap_then_close(input, release);
        let refused = closed.as_ref().expect_err("the close's refused release");
        assert_eq!(
            refused.projection().map(|projection| projection.code),
            Some(release),
            "{refused:?}"
        );
        assert_eq!(releases, 1);
        if tapped.is_err() {
            let lab = combined(&tapped, &closed).expect_err("both failures");
            assert!(lab.message().contains(CLOSE_FAILED_TOO), "{lab:?}");
        }
    }
}

/// The renewal's answer: refused with `code`.
fn renewal_refused(request: &RuntimeRequest, code: RuntimeErrorCode) -> ScriptedAnswer {
    assert!(
        matches!(request.operation(), RuntimeOperation::RenewLease { .. }),
        "a renewal, got {:?}",
        request.operation()
    );
    ScriptedAnswer::failed(
        request,
        RuntimeReceiptState::Denied,
        RuntimeErrorProjection::new(code, false).receipt_outcome(None, None),
    )
}

/// [`tap_then_close`] with one beat of the manual heartbeat between the tap and the close, the
/// renewal it sends refused `lease_mismatch` and so is the close's release: what the tap and the
/// close returned, after the scripted Runtime received exactly one renewal and one release.
fn tap_beat_then_close(
    input: fn(&RuntimeRequest) -> ScriptedAnswer,
) -> (RuntimeClientResult<RuntimeReceipt>, RuntimeClientResult<()>) {
    let root = TempDir::new().expect("tempdir");
    let runtime = ScriptedRuntime::start(root.path(), move |owner_epoch| {
        vec![
            ScriptedConnection::new()
                .request(move |request| granted(request, owner_epoch))
                .request(input)
                .request(|request| renewal_refused(request, RuntimeErrorCode::LeaseMismatch))
                .request(|request| release_refused(request, RuntimeErrorCode::LeaseMismatch)),
        ]
    });
    let client = connect(root.path(), crate::RuntimeChannel::Lab);
    let mut proxy = RuntimeInputProxy::connect_for_test(
        RuntimeInputAuthority::Client(client.clone()),
        INSTANCE,
        DEFAULT_RUNTIME_HEARTBEAT_INTERVAL,
        HeartbeatTimer::Manual,
    )
    .expect("the input proxy");
    let heartbeat = proxy
        .manual_heartbeat()
        .expect("the proxy's manual heartbeat");
    let tapped = proxy.input(InputAction::Tap { x: 10, y: 20 });
    assert!(heartbeat.beat(), "the beat reaches the heartbeat");
    // The refused renewal ends the heartbeat, which closes its channel; until then a further beat
    // waits in the channel's one slot, so the second further beat at the latest finds it closed.
    assert!(
        (0..3).any(|_| !heartbeat.beat()),
        "the refused renewal ends the heartbeat"
    );
    let closed = proxy.close();
    drop(proxy);
    drop(heartbeat);
    drop(client);
    let record = runtime.finish();
    assert!(record.unscripted.is_empty(), "{:?}", record.unscripted);
    let connection = &record.connections[0];
    assert_eq!(
        connection.count(|operation| matches!(operation, RuntimeOperation::RenewLease { .. })),
        1,
        "one beat, one renewal"
    );
    assert_eq!(
        connection.count(|operation| matches!(operation, RuntimeOperation::ReleaseLease { .. })),
        1,
        "the close sends its release once"
    );
    (tapped, closed)
}

// 4: the heartbeat renews after the input that ended with a backend failure and is refused
// `lease_mismatch`; it ends there, before the close begins. The close succeeds, the input's
// failure is the one the Runtime answered, and the Lab's combination is that failure alone, its
// severity as it came and no word of a close that failed. After a committed input the same
// refusal fails the close.
#[test]
fn focus_read_c4_the_heartbeats_renewal_after_a_backend_failure_takes_the_lease_as_released_too() {
    let (tapped, closed) = tap_beat_then_close(backend_failed);
    let failure = tapped.as_ref().expect_err("the input's backend failure");
    assert_eq!(
        failure
            .projection()
            .map(|projection| (projection.code, projection.fatal)),
        Some((RuntimeErrorCode::BackendOperationFailed, false)),
        "{failure:?}"
    );
    assert!(closed.is_ok(), "{closed:?}");
    let lab = combined(&tapped, &closed).expect_err("the input's failure");
    assert_eq!(lab.severity(), DeviceErrorSeverity::Transient, "{lab:?}");
    assert!(!lab.message().contains(CLOSE_FAILED_TOO), "{lab:?}");
    assert_eq!(lab.message(), as_device(failure).message());

    let (tapped, closed) = tap_beat_then_close(committed);
    assert!(tapped.is_ok(), "{tapped:?}");
    assert!(
        closed.is_err(),
        "a renewal refused after a committed input fails the close"
    );
}
