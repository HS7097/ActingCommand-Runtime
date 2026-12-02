// SPDX-License-Identifier: AGPL-3.0-only

//! #503 OPEN-CAUSE (0.12.110). A person's capture on a paused instance had to open its paired
//! session again, and the open failed: once after 29.3 s, once after 1.9 s, each while another
//! instance opened its own session. The ledger said only `paired_backend_open_failed` with
//! `capture_open_cause` `other`: the open failed before the session wrote its own report, and
//! nothing said in which step or how long it took. Required state:
//!
//! - each step of a paired open before the session's report names its failure, with how long the
//!   step took (`elapsed_ms`): the port check (`port_check_failed`), the `MuMuManager version`
//!   read (`manager_version_failed`; at its bound `manager_version_timeout`), and the worker's
//!   library load, connection and resolution probe (`probe_failed`; unanswered within its timeout
//!   `probe_timeout`; a wait at the process's vendor stdio redirect past its bound in any of them
//!   `vendor_stdio_busy`);
//! - a cause the device layer named already (`connection_failed`) keeps its word and gets the
//!   step's time;
//! - `other` stays for a failure no step names, without a time.
//!
//! The port check runs through the registry's own open, its `info -v <index>` read a fake. The
//! device layer's open is the registry's fake opener: its failure is the one the device layer
//! gives (the wait that expired, as its command run, its worker request and its redirect gate
//! give it), named by the device layer's step as `NemuIpcSession::open` names it, with the step's
//! time given. Each failure reaches the host through a person's read-only capture, the path both
//! failed opens met, whose capture failure record carries the word. Nothing touches a device,
//! `MuMuManager` or the vendor library; nothing sleeps.

use super::gate_cap_idx;
use super::gate_hs3 as hs3;
use super::*;
use actingcommand_contract::outcome::Outcome;
use actingcommand_device::{
    AdbConfig, CaptureBackendChoice, CaptureBackendConfig, CaptureOpenCause, CaptureOpenFailure,
    DeviceTarget, DeviceWaitExpired, InstanceState, MaaTouchConfig, PairedOpenStep,
    TouchBackendChoice, TouchBackendConfig, mumu_instance_port,
};
use actingcommand_execution_kernel::DiscoveredInstanceBinding;
use serde_json::{Value, json};
use std::sync::Mutex;

const ALIAS: &str = "oc.instance";
const PACKAGE: &str = "neutral.application";
const MUMU_MANAGER: &str = "neutral-mumu-manager";
/// The MuMu index the instance is discovered at.
const INDEX: u16 = 5;
const PAIRED_OPEN_FAILED: &str = "paired_backend_open_failed";
/// How long the failed step took, as the device layer's open measured it.
const STEP_TIME_MS: u64 = 29_300;
const STEP_TIME: Duration = Duration::from_millis(STEP_TIME_MS);

/// A registration with Nemu touch and Nemu capture, bound through discovery to `INDEX` on its
/// base port, without `nemu_app_index`, as actingd assembles a discovered instance.
fn registration() -> ExecutionBackendRegistration {
    let target = DeviceTarget {
        port: mumu_instance_port(INDEX).expect("base port"),
        ..DeviceTarget::default()
    };
    let adb = AdbConfig {
        adb_path: "neutral-adb".to_owned(),
        ..AdbConfig::default()
    };
    ExecutionBackendRegistration::new(
        ALIAS,
        instance_id(),
        PACKAGE,
        TouchBackendConfig::new(adb.clone(), target.clone(), MaaTouchConfig::default())
            .with_requested(TouchBackendChoice::NemuIpc),
        CaptureBackendConfig::new(adb, target).with_requested(CaptureBackendChoice::NemuIpc),
    )
    .expect("registration")
    .with_discovered_binding(DiscoveredInstanceBinding::new(
        INDEX,
        "neutral-instance",
        "neutral-provider-version",
        MUMU_MANAGER,
    ))
}

fn value(outcome: &Outcome, key: &str) -> Option<Value> {
    outcome.value(key).cloned()
}

/// What the host records of a paired open that fails with `error`: the outcome of the capture
/// failure record (`paired_backend_open_failed`) of a person's read-only capture of an instance
/// whose paired open fails with it, as both failed opens were met. That record names the failure
/// whatever the open acquired; a self-check writes its record of a failed open only for an open
/// that left resources to dispose of, and neither the port check nor the version read acquires
/// any. Only that capture fails; the Runtime keeps running.
pub(super) fn recorded(error: DeviceError) -> Outcome {
    let root = TempDir::new().expect("tempdir");
    let state = Arc::new(FakeState::default());
    let host = RuntimeHost::start(
        config(&root),
        Arc::new(FakeProvider::one(ALIAS, instance_id(), Arc::clone(&state))),
    )
    .expect("runtime host");
    *state.nemu_open_error.lock().expect("nemu open error") = Some(error);
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let request = runtime_request(
        &ids,
        RuntimeOperation::ObserveReadonly {
            instance_alias: ALIAS.to_owned(),
        },
    );
    let receipt = host
        .process_request_for_test(&request, ConnectionId::new(503).expect("connection"))
        .expect("read-only capture receipt");
    assert_eq!(receipt.state(), RuntimeReceiptState::Failed, "{receipt:?}");
    let outcome = host
        .query_persisted_events_for_test(EventQuery {
            request_id: Some(request.request_id()),
            ..EventQuery::default()
        })
        .expect("events of the request")
        .iter()
        .find_map(|event| match event.payload() {
            EventPayload::Capture(CapturePayload::Failed(failure))
                if failure.outcome().code().as_str() == PAIRED_OPEN_FAILED =>
            {
                Some(failure.outcome().clone())
            }
            _ => None,
        })
        .unwrap_or_else(|| {
            panic!("the read-only capture records the failed paired open: {receipt:?}")
        });
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
    outcome
}

// ---- The port check, through the registry's own open.

/// The registry's failure of a paired open whose instance MuMu relaunched on the port after its
/// index's base port, its port check reading through `reader`: nothing is opened, and the
/// application index is not read.
fn port_check_failure(
    reader: impl Fn(&Path, u16) -> DeviceResult<InstanceState> + Send + Sync + 'static,
) -> DeviceError {
    let (registry, reads, opened) =
        hs3::answering_registry(registration(), json!({"state": "running"}), hs3::no_device);
    let registry = registry.with_instance_state_reader(reader);
    let shifted = mumu_instance_port(INDEX).expect("base port") + 1;
    registry
        .rebind_discovered_endpoint(ALIAS, Some(shifted))
        .expect("rebind to the next port");
    let error = hs3::open_fails(&registry, ALIAS);
    assert!(
        hs3::opened_indices(&opened).is_empty(),
        "nothing opens after a port check that does not pass"
    );
    assert_eq!(
        hs3::read_count(&reads),
        0,
        "the application index is not read"
    );
    error
}

// The port check's `info -v <index>` read fails (its bound passed), or MuMu reports the index on
// another port than the bound one: the step is named `port_check_failed`, with the package, the
// index and the time the check took, as the registry measured it.
#[test]
fn oc_a_port_check_that_does_not_pass_names_port_check_failed_with_its_time() {
    let reads = Arc::new(Mutex::new(Vec::new()));
    let base = mumu_instance_port(INDEX).expect("base port");
    for error in [
        port_check_failure(|_, _| {
            Err(DeviceError::fatal(
                "fixture: MuMuManager info -v read timed out after its bound",
            ))
        }),
        port_check_failure(gate_cap_idx::fake_reader(
            BTreeMap::from([(INDEX, base)]),
            Arc::clone(&reads),
        )),
    ] {
        let failure = error
            .capture_open_failure()
            .expect("the port check names the failure");
        assert_eq!(
            failure.cause,
            CaptureOpenCause::PortCheckFailed,
            "{error:?}"
        );
        let took = failure.elapsed.expect("the port check's time");
        let took_ms = u64::try_from(took.as_millis()).expect("milliseconds");

        let outcome = recorded(error);

        assert_eq!(
            value(&outcome, "capture_open_cause"),
            Some(json!("port_check_failed")),
            "{outcome}"
        );
        assert_eq!(
            value(&outcome, "elapsed_ms"),
            Some(json!(took_ms)),
            "{outcome}"
        );
        assert_eq!(
            value(&outcome, "application_id"),
            Some(json!(PACKAGE)),
            "{outcome}"
        );
        assert_eq!(
            value(&outcome, "instance_index"),
            Some(json!(INDEX)),
            "{outcome}"
        );
    }
    assert_eq!(
        *reads.lock().expect("reads"),
        vec![INDEX],
        "one read of the bound index"
    );
}

// ---- The device layer's steps, through the registry's open and its fake opener.

/// The registry's failure of a paired open whose device-layer open fails with `raw()` in its
/// `step`, which the device layer names after the step took `STEP_TIME`.
fn device_open_failure(step: PairedOpenStep, raw: fn() -> DeviceError) -> DeviceError {
    let (registry, _, opened) =
        hs3::answering_registry(registration(), json!({"state": "running"}), move || {
            raw().with_paired_open_step(
                step,
                STEP_TIME,
                Some(PACKAGE.to_owned()),
                Some(i64::from(INDEX)),
            )
        });
    let error = hs3::open_fails(&registry, ALIAS);
    assert_eq!(
        hs3::opened_indices(&opened),
        vec![0],
        "the device layer's open ran once"
    );
    error
}

/// The host's record names the step with `word`, with the step's time, the package and the index.
fn assert_step_named(outcome: &Outcome, word: &str) {
    assert_eq!(
        value(outcome, "capture_open_cause"),
        Some(json!(word)),
        "{outcome}"
    );
    assert_eq!(
        value(outcome, "elapsed_ms"),
        Some(json!(STEP_TIME_MS)),
        "{outcome}"
    );
    assert_eq!(
        value(outcome, "application_id"),
        Some(json!(PACKAGE)),
        "{outcome}"
    );
    assert_eq!(
        value(outcome, "instance_index"),
        Some(json!(INDEX)),
        "{outcome}"
    );
}

/// The `MuMuManager version` read at its bound, as the device layer's command run ends it.
fn version_read_expired() -> DeviceError {
    DeviceError::fatal("fixture: MuMuManager version timed out after its bound")
        .with_wait_expired(DeviceWaitExpired::Command)
}

/// The `MuMuManager version` read answered a version the Nemu input does not accept.
fn version_refused() -> DeviceError {
    DeviceError::fatal("Nemu input requires MuMuManager version 6.3.2.0 or later")
}

/// Another vendor library call held the process's stdio redirect past the wait's bound, as the
/// redirect gate refuses the wait.
fn redirect_busy() -> DeviceError {
    DeviceError::transient(
        "vendor_stdio_redirect_busy: another vendor library call held the process stdio redirect for more than 3000 ms (1 other callers waiting)",
    )
    .with_wait_expired(DeviceWaitExpired::VendorStdioGate)
}

/// The worker did not answer the open's probe within its timeout, as the worker request ends it.
fn worker_unanswered() -> DeviceError {
    DeviceError::fatal(
        "Nemu IPC worker timed out after 5s; backend marked poisoned and will not be reused",
    )
    .with_wait_expired(DeviceWaitExpired::WorkerReply)
}

/// The worker's resolution probe answered a failure code.
fn probe_refused() -> DeviceError {
    DeviceError::fatal("Nemu IPC resolution probe failed with code -1")
}

/// The worker's connection answered no handle, as the worker names it (`connection_failed`).
fn connection_refused() -> DeviceError {
    DeviceError::fatal("Nemu IPC connect did not return a positive handle")
        .with_capture_open_failure(CaptureOpenFailure {
            cause: CaptureOpenCause::ConnectionFailed,
            application_id: Some(PACKAGE.to_owned()),
            instance_index: Some(i64::from(INDEX)),
            elapsed: None,
            manager_version: None,
        })
}

// The version read passes its bound: `manager_version_timeout`, with the step's time.
#[test]
fn oc_a_version_read_past_its_bound_names_manager_version_timeout() {
    let outcome = recorded(device_open_failure(
        PairedOpenStep::ManagerVersion,
        version_read_expired,
    ));
    assert_step_named(&outcome, "manager_version_timeout");
}

// The version read fails before its bound (here a version the Nemu input does not accept):
// `manager_version_failed`, with the step's time.
#[test]
fn oc_a_version_read_that_fails_names_manager_version_failed() {
    let outcome = recorded(device_open_failure(
        PairedOpenStep::ManagerVersion,
        version_refused,
    ));
    assert_step_named(&outcome, "manager_version_failed");
}

// The worker waited at the vendor stdio redirect past its bound while it loaded, connected or
// probed: `vendor_stdio_busy`, with the step's time.
#[test]
fn oc_a_wait_at_the_vendor_stdio_redirect_names_vendor_stdio_busy() {
    let outcome = recorded(device_open_failure(PairedOpenStep::Probe, redirect_busy));
    assert_step_named(&outcome, "vendor_stdio_busy");
}

// The worker did not answer its library load, connection and resolution probe within its
// timeout: `probe_timeout`, with the step's time.
#[test]
fn oc_a_probe_the_worker_did_not_answer_names_probe_timeout() {
    let outcome = recorded(device_open_failure(
        PairedOpenStep::Probe,
        worker_unanswered,
    ));
    assert_step_named(&outcome, "probe_timeout");
}

// The worker answered a failure of its resolution probe: `probe_failed`, with the step's time.
#[test]
fn oc_a_probe_that_fails_names_probe_failed() {
    let outcome = recorded(device_open_failure(PairedOpenStep::Probe, probe_refused));
    assert_step_named(&outcome, "probe_failed");
}

// The worker's connection failed and named itself: the word stays `connection_failed`, and the
// step's time is added.
#[test]
fn oc_a_connection_that_fails_keeps_connection_failed_with_the_steps_time() {
    let outcome = recorded(device_open_failure(
        PairedOpenStep::Probe,
        connection_refused,
    ));
    assert_step_named(&outcome, "connection_failed");
}

// A failure no step names (a device-layer open that gives none) stays `other`, without a time.
#[test]
fn oc_a_failure_no_step_names_stays_other_without_a_time() {
    let (registry, _, _) =
        hs3::answering_registry(registration(), json!({"state": "running"}), hs3::no_device);
    let outcome = recorded(hs3::open_fails(&registry, ALIAS));
    assert_eq!(
        value(&outcome, "capture_open_cause"),
        Some(json!("other")),
        "{outcome}"
    );
    assert_eq!(value(&outcome, "elapsed_ms"), None, "{outcome}");
}
