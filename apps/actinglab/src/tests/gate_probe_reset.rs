// SPDX-License-Identifier: AGPL-3.0-only

// The coordinator's rulings of 12-20 on the kept session, item 7 (0.12.183): `touch-probe` sends
// one reset under a lease of its own, so that the Runtime opens the instance's touch, and answers
// by the reset's receipt; the lease is released after it either way. On the runtime client's
// scripted Runtime (loopback, a temporary state root): the lease granted, the reset committed or
// refused, the release answered; every request frame of the connection is written down. No
// device, no clock read, no sleep; a made-up alias and label.
// - p1: a committed reset answers available, its action the reset and its input outcome the
//   receipt; exactly one input, the reset, under the lease granted, then the lease's release.
// - p2: a reset the Runtime failed (device_in_use, acipb_problem writer_busy) fails the command
//   with that code and its values, its line exit 1 with that code and nothing saying available;
//   the reset was sent once and the lease still released after it.

use super::*;
use crate::cli_module::own_line;
use crate::commands::device_commands::{ProbeLease, touch_probe_answer};
use actingcommand_contract::outcome::{OUTCOME_SCHEMA_VERSION, Outcome, OutcomeEnvelope};
use actingcommand_contract::{
    IdentifierIssuer, InputAction, LeaseToken, OwnerEpoch, RuntimeErrorCode,
    RuntimeErrorProjection, RuntimeOperation, RuntimeReceipt, RuntimeReceiptState, RuntimeRequest,
    RuntimeResult,
};
use actingcommand_runtime_client::test_support::{
    ScriptedAnswer, ScriptedConnection, ScriptedConnectionRecord, ScriptedRuntime,
};
use actingcommand_runtime_client::{RuntimeClient, RuntimeClientError};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// The application the probe names.
const A: &str = "neutral.a";
/// The expiry of the lease the scripted Runtime grants.
const GRANTED_EXPIRY_MS: u64 = 30_000;

/// How the scripted Runtime answers the reset.
type Responder = fn(&RuntimeRequest) -> ScriptedAnswer;
/// Each input a connection received: its lease and its action.
type Inputs = Vec<(LeaseToken, InputAction)>;

/// The probe's lease on one connection of the scripted Runtime: what it sent under it and how
/// often it was released.
struct Held {
    client: RuntimeClient,
    token: LeaseToken,
    sent: Vec<InputAction>,
    released: usize,
}

impl ProbeLease for Held {
    fn send(&mut self, action: InputAction) -> Result<RuntimeReceipt, RuntimeClientError> {
        self.sent.push(action.clone());
        self.client.input(&self.token, action)
    }

    fn release(&mut self) -> Result<(), RuntimeClientError> {
        self.released += 1;
        self.client.release_lease(&self.token)
    }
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

/// The reset committed.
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

/// The Runtime's outcome of a touch whose writer seat another holds, as it arrives.
fn writer_busy() -> Outcome {
    serde_json::from_value::<OutcomeEnvelope>(json!({
        "schema_version": OUTCOME_SCHEMA_VERSION,
        "code": "device_in_use",
        "category": "warning",
        "values": {"device_label": "neutral.phone", "acipb_problem": "writer_busy"},
    }))
    .expect("the Runtime's outcome")
    .into_outcome()
}

/// The reset failed: the touch did not open.
fn refused(request: &RuntimeRequest) -> ScriptedAnswer {
    assert!(
        matches!(request.operation(), RuntimeOperation::Input { .. }),
        "an input, got {:?}",
        request.operation()
    );
    ScriptedAnswer::failed(
        request,
        RuntimeReceiptState::Failed,
        RuntimeErrorProjection::new(RuntimeErrorCode::BackendOpenFailed, false)
            .with_receipt_values(writer_busy()),
    )
}

/// The release answered.
fn released(request: &RuntimeRequest) -> ScriptedAnswer {
    let RuntimeOperation::ReleaseLease { token } = request.operation() else {
        panic!("a release, got {:?}", request.operation())
    };
    ScriptedAnswer::completed(
        request,
        RuntimeResult::LeaseReleased {
            instance_id: token.instance_id(),
            lease_id: token.lease_id(),
        },
    )
}

/// A temporary state root, and a scripted Runtime on it whose one connection grants the lease,
/// answers the reset with `reset` and the release.
fn scripted(reset: Responder) -> (TempDir, PathBuf, ScriptedRuntime) {
    let temp = TempDir::new().expect("tempdir");
    let state = temp.path().join("state");
    fs::create_dir_all(&state).expect("the state root");
    let runtime = ScriptedRuntime::start(&state, move |owner_epoch| {
        vec![
            ScriptedConnection::new()
                .request(move |request| granted(request, owner_epoch))
                .request(reset)
                .request(released),
        ]
    });
    (temp, state, runtime)
}

/// The probe's lease, granted on the scripted Runtime of `state`.
fn lease_on(state: &Path) -> Held {
    let client = RuntimeClient::connect(crate::lab_client_config(state.to_path_buf()))
        .expect("the scripted Runtime");
    let token = client.acquire_lease(A).expect("the probe's lease");
    Held {
        client,
        token,
        sent: Vec::new(),
        released: 0,
    }
}

/// Of a connection's requests after its handshake: each input's lease and action, and where the
/// inputs and the releases stand among them.
fn inputs_and_releases(record: &ScriptedConnectionRecord) -> (Inputs, Vec<usize>, Vec<usize>) {
    let mut inputs = Vec::new();
    let mut input_at = Vec::new();
    let mut release_at = Vec::new();
    for (at, request) in record.requests.iter().enumerate() {
        match request.operation() {
            RuntimeOperation::Input { token, action, .. } => {
                inputs.push((token.clone(), action.clone()));
                input_at.push(at);
            }
            RuntimeOperation::ReleaseLease { .. } => release_at.push(at),
            _ => {}
        }
    }
    (inputs, input_at, release_at)
}

#[test]
fn probe_s0_p1_a_committed_reset_under_its_own_lease_answers_available() {
    let _guard = env_lock();
    let (_temp, state, runtime) = scripted(committed);
    let mut lease = lease_on(&state);
    let token = lease.token.clone();

    let answer = touch_probe_answer(A, &mut lease).expect("the touch is available");
    assert_eq!(answer["status"], "available", "{answer}");
    assert_eq!(answer["instance"], A, "{answer}");
    assert_eq!(answer["action"], json!({"type": "reset"}), "{answer}");
    assert_eq!(answer["action_executed"], true, "{answer}");
    let outcome = &answer["input_outcome"];
    assert_eq!(outcome["input_stage"], "committed", "{answer}");
    assert_eq!(outcome["close_stage"], "succeeded", "{answer}");
    assert!(outcome["input_receipt"].is_object(), "{answer}");
    assert_eq!(lease.sent, [InputAction::Reset]);
    assert_eq!(lease.released, 1);

    drop(lease);
    let record = runtime.finish();
    assert!(record.unscripted.is_empty(), "a connection beyond the one");
    let [connection] = &record.connections[..] else {
        panic!("one connection");
    };
    let (inputs, input_at, release_at) = inputs_and_releases(connection);
    assert_eq!(
        inputs,
        [(token, InputAction::Reset)],
        "one reset, under its lease"
    );
    assert_eq!(release_at.len(), 1, "one release");
    assert!(input_at[0] < release_at[0], "the release after the reset");
}

#[test]
fn probe_s0_p2_a_failed_reset_fails_with_the_receipts_code_and_releases_the_lease() {
    let _guard = env_lock();
    let (_temp, state, runtime) = scripted(refused);
    let mut lease = lease_on(&state);
    let token = lease.token.clone();

    let error = touch_probe_answer(A, &mut lease).expect_err("the touch is not available");
    assert_eq!(error.code, "device_in_use", "{}", error.message);
    assert!(error.message.contains("writer_busy"), "{}", error.message);
    let details = error.details.clone().expect("its details");
    assert_eq!(details["instance"], A, "{details}");
    assert_eq!(details["action"], json!({"type": "reset"}), "{details}");
    assert_eq!(details["outcome"]["code"], "device_in_use", "{details}");
    assert_eq!(
        details["outcome"]["values"]["acipb_problem"], "writer_busy",
        "{details}"
    );
    assert_eq!(
        details["input_outcome"]["input_stage"], "receipt_unavailable",
        "{details}"
    );
    assert_eq!(
        details["input_outcome"]["close_stage"], "succeeded",
        "{details}"
    );
    assert_eq!(lease.sent, [InputAction::Reset]);
    assert_eq!(lease.released, 1);

    // Its line: the receipt's code, exit 1, and nothing that says available.
    let exit = own_line::exit(&CliResult::err("touch-probe".to_owned(), error, true));
    assert_eq!(exit.code, 1);
    let line = exit.line.expect("the failure's line");
    assert_eq!(line["outcome"]["code"], "device_in_use", "{line}");
    assert!(line.to_string().contains("writer_busy"), "{line}");
    assert_eq!(line.get("status"), None::<&Value>, "{line}");

    drop(lease);
    let record = runtime.finish();
    assert!(record.unscripted.is_empty(), "a connection beyond the one");
    let [connection] = &record.connections[..] else {
        panic!("one connection");
    };
    let (inputs, input_at, release_at) = inputs_and_releases(connection);
    assert_eq!(
        inputs,
        [(token, InputAction::Reset)],
        "one reset, under its lease"
    );
    assert_eq!(release_at.len(), 1, "one release");
    assert!(input_at[0] < release_at[0], "the release after the reset");
}
