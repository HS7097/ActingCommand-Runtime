// SPDX-License-Identifier: AGPL-3.0-only

// #382 C-2 (test plan v2.2 C-2), each over `ScriptedRuntime` (inventory-contract I1). G4,
// inventory key R4 (the installation request's receipt matching) left with `InstallTransition`
// (Workflow #434 LAB-6S4a, 0.12.63).
// - G5, inventory key R2: the latch table (Workflow #376 M2: a non-fatal rejection does not
//   latch, only fatal errors do; input-receipt-wait.md: a timeout or a disconnected transport
//   stays latched and authorizes no replay; client-interactions.md: a latched connection is not
//   reopened; Workflow #338 R6: an owner epoch that changed in between is uncertain), and the
//   input whose receipt never came (test plan §4 #7's replacement, input-receipt-wait.md
//   "Receipt-header I/O context").
// - G8, inventory key R12: emulator control (emulator-control.md "Host codes"; Workflow #338
//   R6: `backend_operation_failed` is a device failure).
// - Inventory key R12's pause/resume half (#382 TEST-FU): a conditional resume whose
//   connection ended before its receipt reads `Status` in the same owner epoch
//   (scheduling-pause.md "Conditional resume (Workflow #338 R4)").
// - G9, inventory key R7: the run status of one contained run (Workflow #338 R1 and its
//   ruling 5979163725).
// - Test plan §4 #6's replacement, inventory key R5: a contained task's receipt outlives the
//   IO budget (contracts/README.md: the task receipt waits for the task's deadline).

use super::{RejectProjectionSecrets, contained_task_request};
use crate::test_support::{ScriptedAnswer, ScriptedConnection, ScriptedGate, ScriptedRuntime};
use crate::{
    ClientCode, ContainedRunLease, ContainedRunProgress, ContainedRunState, ContainedRunStatus,
    RunDispatch, RunKey, RunOrigin, RunStatusMode, RuntimeClient, RuntimeClientConfig,
    RuntimeClientError, RuntimeClientErrorClass, RuntimeClientResult,
};
use actingcommand_contract::codes::{ContractLocation, SharedCode};
use actingcommand_contract::outcome::{Code, Outcome};
use actingcommand_contract::{
    AuditInput, ClientPayloadDraft, CommandPayloadDraft, ContainedTaskCancellationReason,
    ContainedTaskLeaseTerminal, ContainedTaskRequest, EffectDisposition, EmulatorInstanceAction,
    EventAction, EventActor, EventDraft, EventLinksDraft, EventOrigin, EventPayloadDraft,
    EventSeverity, EventSource, IdentifierIssuer, InputAction, InstancePauseStage,
    InstancePauseState, LeaseId, LeasePayloadDraft, LeaseToken, OriginModule, OwnerEpoch,
    ProjectedEvent, ProjectionPayload, RequestId, RunId, RuntimeControlPlaneStatus,
    RuntimeErrorCode, RuntimeErrorProjection, RuntimeInstanceStatus, RuntimeOperation,
    RuntimePayloadDraft, RuntimeReceiptState, RuntimeResult, SchedulingPauseExpectation,
    SchedulingPauseReason, SchedulingPauseScope, SchedulingPauseState, StartupPackageDisposition,
    TaskOutcome, TaskPayloadDraft, TaskSemanticFact,
};
use actingcommand_runtime_host::HostCode;
use std::path::Path;
use std::thread;
use std::time::Duration;
use tempfile::TempDir;

/// An IO budget a receipt the script holds back outlasts.
const SHORT_IO: Duration = Duration::from_millis(250);
/// An IO budget no answered exchange of these tests comes near.
const IO: Duration = Duration::from_secs(10);
/// The input test's budgets, at the 5:12 ratio input-receipt-wait.md keeps: a tap waits
/// B + G + B + I, here 1 450 ms.
const INPUT_IO: Duration = SHORT_IO;
const INPUT_BACKEND_OPEN: Duration = Duration::from_millis(600);
const INSTANCE: &str = "node-01";
const OTHER_INSTANCE: &str = "node-02";

fn connect(state_root: &Path, io_timeout: Duration) -> RuntimeClient {
    RuntimeClient::connect(
        RuntimeClientConfig::new(
            state_root,
            crate::RuntimeChannel::Cli,
            EventActor::Cli,
            EventSource::Cli,
        )
        .with_io_timeout(io_timeout),
    )
    .expect("runtime client")
}

fn assert_code(error: &RuntimeClientError, code: Code, row: &str) {
    assert_eq!(error.code().as_str(), code.as_str(), "{row}: {error:?}");
}

/// One row of the latch table.
struct LatchRow {
    row: &'static str,
    io_timeout: Duration,
    /// The script of the client's connections, given the Runtime's owner epoch.
    connections: fn(OwnerEpoch) -> Vec<ScriptedConnection>,
    /// The call that fails.
    call: fn(&RuntimeClient) -> RuntimeClientResult<()>,
    /// The failure's own code and class.
    code: Code,
    class: RuntimeClientErrorClass,
    /// Latched: the code the next call fails with, without reaching the script. Not latched
    /// (`None`): the next call reaches the script and is answered.
    latched: Option<Code>,
    /// The request frames each scripted connection receives, the handshake's included.
    frames: &'static [usize],
}

fn acquire(client: &RuntimeClient) -> RuntimeClientResult<()> {
    client.acquire_lease(INSTANCE).map(drop)
}

fn health(client: &RuntimeClient) -> RuntimeClientResult<()> {
    client.health().map(drop)
}

fn resource_target_view(client: &RuntimeClient) -> RuntimeClientResult<()> {
    client.resource_target_view(INSTANCE).map(drop)
}

/// The script's answer to an acquisition: a refusal with `code`, fatal or not.
fn refuse_acquisition(code: RuntimeErrorCode, fatal: bool) -> ScriptedConnection {
    ScriptedConnection::new().request(move |request| {
        assert!(
            matches!(request.operation(), RuntimeOperation::AcquireLease { .. }),
            "{:?}",
            request.operation()
        );
        let projection = RuntimeErrorProjection::new(code, fatal);
        let state = if fatal {
            RuntimeReceiptState::Failed
        } else {
            RuntimeReceiptState::Denied
        };
        ScriptedAnswer::failed(request, state, projection.receipt_outcome(None, None))
    })
}

fn expect_health(request: &actingcommand_contract::RuntimeRequest) {
    assert!(
        matches!(request.operation(), RuntimeOperation::Health),
        "{:?}",
        request.operation()
    );
}

fn latch_rows() -> [LatchRow; 7] {
    use actingcommand_contract::{
        LiveViewControlAction as Action, LiveViewControlAnswer, LiveViewGesture,
    };

    [
        LatchRow {
            row: "non-fatal rejection",
            io_timeout: IO,
            connections: |owner_epoch| {
                vec![
                    refuse_acquisition(RuntimeErrorCode::LeaseBusy, false).request(
                        move |request| {
                            expect_health(request);
                            ScriptedAnswer::completed(
                                request,
                                RuntimeResult::Health { owner_epoch },
                            )
                        },
                    ),
                ]
            },
            call: acquire,
            code: ClientCode::RuntimeRequestRejected.code(),
            class: RuntimeClientErrorClass::Safety,
            latched: None,
            frames: &[4],
        },
        LatchRow {
            row: "fatal rejection",
            io_timeout: IO,
            connections: |_| vec![refuse_acquisition(RuntimeErrorCode::RuntimeHalted, true)],
            call: acquire,
            code: ClientCode::RuntimeRequestRejected.code(),
            class: RuntimeClientErrorClass::Runtime,
            latched: Some(ClientCode::RuntimeRequestRejected.code()),
            frames: &[3],
        },
        LatchRow {
            row: "receipt header timeout",
            io_timeout: SHORT_IO,
            connections: |_| {
                vec![ScriptedConnection::new().request(|request| {
                    expect_health(request);
                    ScriptedAnswer::StallUntilClosed
                })]
            },
            call: health,
            code: ClientCode::RuntimeReceiptHeaderFailed.code(),
            class: RuntimeClientErrorClass::Uncertain,
            latched: Some(ClientCode::RuntimeReceiptHeaderFailed.code()),
            frames: &[3],
        },
        LatchRow {
            row: "end of stream before the deadline",
            io_timeout: IO,
            connections: |_| {
                vec![ScriptedConnection::new().request(|request| {
                    expect_health(request);
                    ScriptedAnswer::Close
                })]
            },
            call: health,
            code: ClientCode::RuntimeReceiptHeaderFailed.code(),
            class: RuntimeClientErrorClass::Uncertain,
            latched: Some(ClientCode::RuntimeReceiptHeaderFailed.code()),
            frames: &[3],
        },
        LatchRow {
            row: "window input disconnected before receipt",
            io_timeout: IO,
            connections: |_| {
                vec![ScriptedConnection::new().request(|request| {
                    assert!(matches!(
                        request.operation(),
                        RuntimeOperation::LiveViewControl {
                            action: Action::Input { .. },
                            ..
                        }
                    ));
                    ScriptedAnswer::Close
                })]
            },
            call: |client| {
                let ids = IdentifierIssuer::new().expect("issuer");
                client
                    .live_view_control(
                        INSTANCE,
                        7,
                        Action::Input {
                            control_id: *ids.mint_request_id().expect("control").transport(),
                            frame_id: *ids.mint_frame_id().expect("frame").transport(),
                            frame_seq: 2,
                            geometry_seq: 1,
                            gesture: LiveViewGesture::Tap { x: 2, y: 3 },
                        },
                    )
                    .map(drop)
            },
            code: ClientCode::RuntimeReceiptHeaderFailed.code(),
            class: RuntimeClientErrorClass::Uncertain,
            latched: Some(ClientCode::RuntimeReceiptHeaderFailed.code()),
            frames: &[3],
        },
        LatchRow {
            row: "takeover receipt names another window",
            io_timeout: IO,
            connections: |_| {
                vec![ScriptedConnection::new().request(|request| {
                    let result = RuntimeResult::LiveViewControlled {
                        answer: LiveViewControlAnswer::Waiting {
                            view_id: 7,
                            control_id: request.request_id(),
                            expires_at_unix_ms: 1234,
                        },
                    };
                    let ScriptedAnswer::Receipt(receipt) =
                        ScriptedAnswer::completed(request, result)
                    else {
                        panic!("a completed receipt");
                    };
                    let mut wire = serde_json::to_value(receipt).expect("receipt");
                    wire["result"]["answer"]["view_id"] = serde_json::json!(8);
                    ScriptedAnswer::Receipt(Box::new(
                        serde_json::from_value(wire).expect("another window"),
                    ))
                })]
            },
            call: |client| {
                client
                    .live_view_control(INSTANCE, 7, Action::TakeOver {})
                    .map(drop)
            },
            code: ClientCode::RuntimeResultUnexpected.code(),
            class: RuntimeClientErrorClass::Uncertain,
            latched: Some(ClientCode::RuntimeResultUnexpected.code()),
            frames: &[3],
        },
        LatchRow {
            // The connection ends before the receipt of a request a Runtime may not know, the
            // client reconnects in the same owner epoch (`send_or_dropped`), and the address
            // now answers another owner epoch.
            row: "another owner epoch on the reconnect",
            io_timeout: IO,
            connections: |_| {
                let other = *IdentifierIssuer::new()
                    .expect("identifier issuer")
                    .mint_owner_epoch()
                    .expect("another owner epoch")
                    .transport();
                vec![
                    ScriptedConnection::new().request(|request| {
                        assert!(
                            matches!(
                                request.operation(),
                                RuntimeOperation::ResourceTargetView { .. }
                            ),
                            "{:?}",
                            request.operation()
                        );
                        ScriptedAnswer::Close
                    }),
                    ScriptedConnection::in_other_epoch(other),
                ]
            },
            call: resource_target_view,
            code: ClientCode::RuntimeReceiptHeaderFailed.code(),
            class: RuntimeClientErrorClass::Uncertain,
            latched: Some(ClientCode::RuntimeOwnerEpochChanged.code()),
            frames: &[3, 1],
        },
    ]
}

// G5 (R2): the latch table. Each row: whether the failure latches the client, whether the
// next call reaches the script, and the codes and classes.
#[test]
fn gate_a_client_latches_on_fatal_and_transport_failures_and_never_on_a_non_fatal_rejection() {
    for row in latch_rows() {
        let root = TempDir::new().expect("tempdir");
        let runtime = ScriptedRuntime::start(root.path(), row.connections);
        let client = connect(root.path(), row.io_timeout);
        let first = (row.call)(&client).expect_err(row.row);
        let next = client.health();
        drop(client);

        assert_code(&first, row.code, row.row);
        assert_eq!(first.disposition(), row.class, "{}: {first:?}", row.row);
        match row.latched {
            None => {
                assert!(!first.is_fatal(), "{}: {first:?}", row.row);
                next.unwrap_or_else(|error| {
                    panic!("{}: the next call reaches the script: {error:?}", row.row)
                });
            }
            Some(code) => {
                let next = next.expect_err(row.row);
                assert_code(&next, code, row.row);
                assert_eq!(next.disposition(), row.class, "{}: {next:?}", row.row);
                if code.as_str() == first.code().as_str() {
                    assert_eq!(
                        next, first,
                        "{}: the latched error is the original",
                        row.row
                    );
                } else {
                    // The failure that latched later in the same call is linked to it.
                    assert!(
                        first
                            .outcome()
                            .causes()
                            .iter()
                            .any(|link| link.outcome().code().as_str() == code.as_str()),
                        "{}: {} is not linked to {first:?}",
                        row.row,
                        code.as_str()
                    );
                }
            }
        }
        let record = runtime.finish();
        assert_eq!(
            record
                .connections
                .iter()
                .map(|connection| connection.requests.len())
                .collect::<Vec<_>>(),
            row.frames,
            "{}: the request frames each connection received",
            row.row
        );
        assert!(
            record.unscripted.is_empty(),
            "{}: the client reconnected: {:?}",
            row.row,
            record.unscripted
        );
    }

    // A dropped receipt on a dedicated window is not an unsupported operation. A clone of
    // the same handle must see the first error before it can reach the wire again.
    use actingcommand_contract::{
        LIVE_VIEW_LAYOUT, LIVE_VIEW_SLOTS, LiveViewControlAction, LiveViewFpsCapReason,
        LiveViewOpened, LiveViewRequest, LiveViewSource, LiveViewSurface,
    };
    for lost in [
        RuntimeOperation::CloseLiveView { view_id: 7 },
        RuntimeOperation::RenewLiveView { view_id: 7 },
        RuntimeOperation::LiveViewStatus { view_id: Some(7) },
    ] {
        let root = TempDir::new().expect("tempdir");
        let runtime = ScriptedRuntime::start(root.path(), |_| {
            vec![
                ScriptedConnection::new()
                    .request(|request| {
                        let RuntimeOperation::OpenLiveView { request: view, .. } =
                            request.operation()
                        else {
                            panic!("expected a window");
                        };
                        assert!(view.window_for.is_some());
                        ScriptedAnswer::completed(
                            request,
                            RuntimeResult::LiveViewOpened {
                                opened: Box::new(LiveViewOpened {
                                    view_id: 7,
                                    surface: LiveViewSurface {
                                        name: "window".to_owned(),
                                        bytes: 11_075_584,
                                        slots: LIVE_VIEW_SLOTS,
                                        slot_bytes: 3_690_496,
                                        header_bytes: 4_096,
                                        layout: LIVE_VIEW_LAYOUT.to_owned(),
                                    },
                                    source: LiveViewSource::Stream,
                                    capture_backend: serde_json::from_value(serde_json::json!(
                                        "scrcpy"
                                    ))
                                    .expect("a capture backend word"),
                                    fps_cap: 30,
                                    fps_cap_reason: LiveViewFpsCapReason::Requested,
                                    expires_at_unix_ms: 30_000,
                                    phone_unchecked: false,
                                }),
                            },
                        )
                    })
                    .request(|_| ScriptedAnswer::Close),
            ]
        });
        let client = connect(root.path(), IO);
        let peer = client.clone();
        let ids = IdentifierIssuer::new().expect("issuer");
        let window = client
            .open_live_view(
                INSTANCE,
                LiveViewRequest {
                    window_for: Some(*ids.mint_instance_id().expect("instance").transport()),
                    ..LiveViewRequest::default()
                },
            )
            .expect("opened window");
        let id = window.view_id;
        let first = match &lost {
            RuntimeOperation::CloseLiveView { .. } => {
                client.close_device_window(id).expect_err("close")
            }
            RuntimeOperation::RenewLiveView { .. } => {
                client.renew_live_view(id).expect_err("renew")
            }
            RuntimeOperation::LiveViewStatus { .. } => {
                client.live_view_status(Some(id)).expect_err("status")
            }
            _ => unreachable!(),
        };
        assert_code(
            &first,
            ClientCode::RuntimeReceiptHeaderFailed.code(),
            "window",
        );
        assert_eq!(first.disposition(), RuntimeClientErrorClass::Uncertain);
        assert_eq!(
            peer.close_device_window(id).expect_err("latched close"),
            first
        );
        assert_eq!(
            peer.live_view_control(INSTANCE, id, LiveViewControlAction::TakeOver {})
                .expect_err("latched control"),
            first
        );
        drop((client, peer));
        let record = runtime.finish();
        assert!(record.unscripted.is_empty(), "{lost:?} reconnected");
        let [_, _, _, sent] = record.connections[0].requests.as_slice() else {
            panic!("expected only the handshake, open and one {lost:?}");
        };
        assert_eq!(sent.operation(), &lost);
        assert_eq!(
            first
                .receipt_header_io()
                .expect("the original receipt")
                .request_id(),
            Some(&sent.request_id())
        );
    }

    // The requested empty registry is a real answer. A missing or unsolicited one, or a
    // different owner behind the same connection, latches before a caller can use the data.
    for (ask, answer, stale) in [
        (true, true, false),
        (true, false, false),
        (false, true, false),
        (true, true, true),
    ] {
        let root = TempDir::new().expect("tempdir");
        let runtime = ScriptedRuntime::start(root.path(), move |owner| {
            vec![ScriptedConnection::new().request(move |request| {
                let epoch = if stale {
                    *IdentifierIssuer::new()
                        .expect("issuer")
                        .mint_owner_epoch()
                        .expect("another epoch")
                        .transport()
                } else {
                    owner
                };
                let status =
                    RuntimeControlPlaneStatus::new(epoch, Vec::new()).expect("empty registry");
                let status = if ask {
                    assert_eq!(
                        request.operation(),
                        &RuntimeOperation::status_with_handset_bindings()
                    );
                    status
                        .with_handset_bindings(Vec::new())
                        .expect("no handsets")
                } else {
                    assert_eq!(request.operation(), &RuntimeOperation::status());
                    status
                };
                let reply = ScriptedAnswer::completed(request, RuntimeResult::Status { status });
                if ask == answer {
                    return reply;
                }
                // Corrupt only the returned member, after the Runtime's own check.
                let ScriptedAnswer::Receipt(receipt) = reply else {
                    panic!("a receipt")
                };
                let mut wire = serde_json::to_value(receipt).expect("receipt");
                let status = &mut wire["result"]["status"];
                if answer {
                    status["handset_bindings"] = serde_json::json!([]);
                } else {
                    status.as_object_mut().unwrap().remove("handset_bindings");
                }
                ScriptedAnswer::Receipt(Box::new(
                    serde_json::from_value(wire).expect("wrong selection"),
                ))
            })]
        });
        let client = connect(root.path(), IO);
        client
            .verify_current_owner(root.path())
            .expect("same owner");
        let result = if ask {
            client.status_with_handset_bindings()
        } else {
            client.status()
        };
        if ask == answer && !stale {
            let status = result.expect("an explicit empty list");
            assert_eq!(status.owner_epoch(), runtime.owner_epoch());
            assert!(status.handset_bindings().expect("asked").is_empty());
            assert!(
                client
                    .verify_current_owner(&root.path().join("other"))
                    .is_err()
            );
        } else {
            let expected = if stale {
                ClientCode::RuntimeOwnerEpochChanged
            } else {
                ClientCode::RuntimeResultUnexpected
            };
            let error = result.expect_err("no usable registry");
            assert_eq!(error.code(), expected.code());
            assert_eq!(client.health().expect_err("latched"), error);
        }
        drop(client);
        assert!(runtime.finish().unscripted.is_empty());
    }

    // A late outcome is a read on a fresh connection. A received command alone, another
    // instance, or two terminals must never turn into a completed or rejected binding.
    use crate::HandsetBindingTerminal;
    use actingcommand_contract::{ChannelBinding, DiagnosticCode, RuntimeChannel};
    for (terminals, rejected) in [(0, false), (1, false), (1, true), (2, false), (2, true)] {
        let mut ledger = RunLedger::new();
        let request_id = ledger.request_id;
        let correlation = ledger.issuer.mint_correlation_id().unwrap();
        let instance = ledger.issuer.mint_instance_id().unwrap();
        let other = *ledger.issuer.mint_instance_id().unwrap().transport();
        let links = ledger
            .request_links
            .clone()
            .with_instance_id(instance)
            .with_correlation_id(correlation);
        ledger = ledger.record(
            RunLedger::runtime_origin(),
            links.clone(),
            CommandPayloadDraft::received_on_channel(
                EventAction::RuntimeAction,
                Some(ChannelBinding::new(RuntimeChannel::Cli)),
                AuditInput::new(),
            )
            .into(),
        );
        for index in 0..terminals {
            let payload = if rejected {
                CommandPayloadDraft::rejected_with_outcome(
                    EventAction::RuntimeAction,
                    DiagnosticCode::CommandRejected,
                    EffectDisposition::NotPerformed,
                    Outcome::new(RuntimeErrorCode::InvalidRequest),
                    AuditInput::new(),
                )
            } else {
                CommandPayloadDraft::validated(
                    EventAction::RuntimeAction,
                    EffectDisposition::Performed,
                    AuditInput::new(),
                )
            };
            let linked = if rejected && index > 0 {
                // A second terminal of the same request carrying a conflicting correlation.
                links
                    .clone()
                    .with_correlation_id(ledger.issuer.mint_correlation_id().unwrap())
            } else {
                links.clone()
            };
            ledger = ledger.record(RunLedger::runtime_origin(), linked, payload.into());
        }
        let root = TempDir::new().expect("tempdir");
        let runtime = ScriptedRuntime::start(root.path(), |_| {
            vec![ScriptedConnection::new().ledger(ledger.events)]
        });
        let client = connect(root.path(), IO);
        let read = |id| {
            client
                .handset_binding_terminal(
                    runtime.owner_epoch(),
                    request_id,
                    *correlation.transport(),
                    id,
                )
                .expect("complete query")
        };
        let answer = read(*instance.transport());
        match (terminals, rejected) {
            (1, false) => assert!(matches!(
                answer,
                Some(HandsetBindingTerminal::Applied { sequence: 2, .. })
            )),
            (1, true) => assert!(
                matches!(answer, Some(HandsetBindingTerminal::Rejected { sequence: 2, cause, .. })
                if cause.is(RuntimeErrorCode::InvalidRequest))
            ),
            _ => assert!(answer.is_none()),
        }
        assert!(read(other).is_none());
        drop(client);
        assert!(runtime.finish().unscripted.is_empty());
    }
}

// The apply of an instance added or removed names no instance, so its terminal is found by its two
// ids alone, and a record that links an instance belongs to another command. The owner asked is the
// one this connection answers from: the ledger keeps the records of an owner that is gone.
#[test]
fn gate_the_terminal_of_an_instance_change_is_read_without_an_instance() {
    use crate::HandsetBindingTerminal;
    use actingcommand_contract::{ChannelBinding, DiagnosticCode, RuntimeChannel};
    for (linked, rejected) in [(false, false), (false, true), (true, false)] {
        let mut ledger = RunLedger::new();
        let request_id = ledger.request_id;
        let correlation = ledger.issuer.mint_correlation_id().unwrap();
        let instance = ledger.issuer.mint_instance_id().unwrap();
        let gone = *ledger.issuer.mint_owner_epoch().unwrap().transport();
        let mut links = ledger
            .request_links
            .clone()
            .with_correlation_id(correlation);
        if linked {
            links = links.with_instance_id(instance);
        }
        let terminal = if rejected {
            CommandPayloadDraft::rejected_with_outcome(
                EventAction::RuntimeAction,
                DiagnosticCode::CommandRejected,
                EffectDisposition::NotPerformed,
                Outcome::new(RuntimeErrorCode::InvalidRequest),
                AuditInput::new(),
            )
        } else {
            CommandPayloadDraft::validated(
                EventAction::RuntimeAction,
                EffectDisposition::Performed,
                AuditInput::new(),
            )
        };
        ledger = ledger.record(
            RunLedger::runtime_origin(),
            links.clone(),
            CommandPayloadDraft::received_on_channel(
                EventAction::RuntimeAction,
                Some(ChannelBinding::new(RuntimeChannel::Cli)),
                AuditInput::new(),
            )
            .into(),
        );
        ledger = ledger.record(RunLedger::runtime_origin(), links, terminal.into());
        let root = TempDir::new().expect("tempdir");
        let runtime = ScriptedRuntime::start(root.path(), |_| {
            vec![ScriptedConnection::new().ledger(ledger.events)]
        });
        let client = connect(root.path(), IO);
        let error = client
            .instance_change_terminal(gone, request_id, *correlation.transport())
            .expect_err("an owner this connection does not answer from");
        assert_eq!(error.code(), ClientCode::RuntimeOwnerEpochChanged.code());
        let answer = client
            .instance_change_terminal(runtime.owner_epoch(), request_id, *correlation.transport())
            .expect("complete query");
        match (linked, rejected) {
            (true, _) => assert!(answer.is_none(), "{answer:?}"),
            (false, false) => assert!(matches!(
                answer,
                Some(HandsetBindingTerminal::Applied { sequence: 2, .. })
            )),
            (false, true) => assert!(
                matches!(answer, Some(HandsetBindingTerminal::Rejected { sequence: 2, cause, .. })
                if cause.is(RuntimeErrorCode::InvalidRequest))
            ),
        }
        drop(client);
        assert!(runtime.finish().unscripted.is_empty());
    }
}

// G5 (R2), test plan §4 #7's replacement: an input whose receipt never came, past its finite
// wait (B + G + B + I), latches the client with the original request's context on the
// receipt-header read (request and correlation, the Debug session's correlation for a Debug
// input, the expected owner epoch and PID, the I/O kind and at most 256 characters of its
// text). The input is sent exactly once: the next input and the release fail with the same
// error, and the script sees neither.
#[test]
fn gate_an_input_whose_receipt_never_came_latches_with_its_request_context_and_is_sent_once() {
    for debug in [false, true] {
        let root = TempDir::new().expect("tempdir");
        let runtime = ScriptedRuntime::start(root.path(), |owner_epoch| {
            vec![
                ScriptedConnection::new()
                    .request(move |request| {
                        let RuntimeOperation::AcquireLease { holder_id, .. } = request.operation()
                        else {
                            panic!("an acquisition, got {:?}", request.operation())
                        };
                        let issuer = IdentifierIssuer::new().expect("identifier issuer");
                        let token = LeaseToken::new(
                            owner_epoch,
                            *issuer.mint_lease_id().expect("lease id").transport(),
                            *issuer.mint_instance_id().expect("instance id").transport(),
                            *holder_id,
                            60_000,
                        )
                        .expect("lease token");
                        ScriptedAnswer::answered(
                            request,
                            RuntimeReceiptState::Admitted,
                            RuntimeResult::LeaseGranted { token },
                        )
                    })
                    .request(|request| {
                        assert!(
                            matches!(request.operation(), RuntimeOperation::Input { .. }),
                            "{:?}",
                            request.operation()
                        );
                        ScriptedAnswer::StallUntilClosed
                    }),
            ]
        });
        let client = RuntimeClient::connect(
            RuntimeClientConfig::new(
                root.path(),
                crate::RuntimeChannel::Lab,
                EventActor::Lab,
                EventSource::Lab,
            )
            .with_io_timeout(INPUT_IO)
            .with_backend_open_timeout(INPUT_BACKEND_OPEN),
        )
        .expect("Lab runtime client");
        let info = client.runtime_info().clone();
        let session = debug.then(|| client.begin_debug_session().expect("debug session"));
        let session_correlation = session.as_ref().map(|session| session.correlation_id());
        let token = match &session {
            Some(session) => session.acquire_lease(INSTANCE),
            None => client.acquire_lease(INSTANCE),
        }
        .expect("lease");
        let input = || match &session {
            Some(session) => session.input(&token, InputAction::Tap { x: 10, y: 20 }),
            None => client.input(&token, InputAction::Tap { x: 10, y: 20 }),
        };
        let error = input().expect_err("an input whose receipt never came");
        let again = input().expect_err("an input on a latched client");
        let release = client
            .release_lease(&token)
            .expect_err("a release on a latched client");
        drop(session);
        drop(client);

        let row = if debug { "debug input" } else { "input" };
        assert_code(&error, ClientCode::RuntimeReceiptHeaderFailed.code(), row);
        assert!(error.is_fatal(), "{row}: {error:?}");
        assert!(error.committed_receipt().is_none(), "{row}: {error:?}");
        let io = error
            .receipt_header_io()
            .unwrap_or_else(|| panic!("{row}: the receipt-header I/O context: {error:?}"));
        assert!(
            matches!(
                io.kind(),
                std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
            ),
            "{row}: {io:?}"
        );
        assert_eq!(
            io.expected_owner_epoch(),
            Some(&info.owner_epoch()),
            "{row}"
        );
        assert_eq!(io.expected_runtime_pid(), Some(info.pid()), "{row}");
        assert!(!io.message().is_empty(), "{row}");
        assert!(io.message().chars().count() <= 256, "{row}");
        assert_eq!(again, error, "{row}: the next input");
        assert_eq!(release, error, "{row}: the release");

        let record = runtime.finish();
        let inputs = record.connections[0]
            .requests
            .iter()
            .filter(|request| matches!(request.operation(), RuntimeOperation::Input { .. }))
            .collect::<Vec<_>>();
        let [sent] = inputs.as_slice() else {
            panic!("{row}: the script saw {} inputs", inputs.len())
        };
        assert_eq!(io.request_id(), Some(&sent.request_id()), "{row}");
        assert_eq!(io.correlation_id(), Some(&sent.correlation_id()), "{row}");
        if let Some(correlation) = session_correlation {
            assert_eq!(sent.correlation_id(), correlation, "{row}");
        }
        assert_eq!(
            record.connections[0]
                .count(|operation| matches!(operation, RuntimeOperation::ReleaseLease { .. })),
            0,
            "{row}: a release reached the script"
        );
        assert!(
            record.unscripted.is_empty(),
            "{row}: the client reconnected: {:?}",
            record.unscripted
        );
    }
}

// G8 (R12): a restart the host's wait timed out on comes back as the host's failure: the
// typed rejection carries the host code `emulator_control_wait_timeout` with its operation
// (receipt v2, Workflow #378 A4), and its class is device (`backend_operation_failed`), not
// uncertain.
#[test]
fn gate_a_restart_the_host_timed_out_is_a_device_failure_carrying_its_host_code() {
    let root = TempDir::new().expect("tempdir");
    let runtime = ScriptedRuntime::start(root.path(), |_| {
        vec![ScriptedConnection::new().request(|request| {
            assert!(
                matches!(
                    request.operation(),
                    RuntimeOperation::ControlEmulatorInstance {
                        action: EmulatorInstanceAction::Restart,
                        ..
                    }
                ),
                "{:?}",
                request.operation()
            );
            let projection =
                RuntimeErrorProjection::new(RuntimeErrorCode::BackendOperationFailed, false);
            let outcome = projection.receipt_outcome(
                Some(HostCode::EmulatorControlWaitTimeout.code()),
                Some(ContractLocation::ControlEmulatorInstance.location()),
            );
            ScriptedAnswer::failed(request, RuntimeReceiptState::Failed, outcome)
        })]
    });
    let client = connect(root.path(), IO);
    let restart = client.control_emulator_instance(INSTANCE, EmulatorInstanceAction::Restart);
    drop(client);

    let error = restart.expect_err("a restart the host timed out");
    assert_eq!(
        error.host_failure(),
        Some((
            HostCode::EmulatorControlWaitTimeout.as_str(),
            ContractLocation::ControlEmulatorInstance.as_str()
        ))
    );
    assert_eq!(
        error.projection().map(|projection| projection.code),
        Some(RuntimeErrorCode::BackendOperationFailed)
    );
    assert_eq!(error.disposition(), RuntimeClientErrorClass::Device);
    assert!(
        error
            .received_receipt()
            .is_some_and(|receipt| receipt.state() == RuntimeReceiptState::Failed),
        "{error:?}"
    );
    runtime.finish();
}

// G8 (R12): a result that echoes another instance or another action than the one asked for is
// `runtime_result_unexpected`, an uncertain failure after send.
#[test]
fn gate_an_emulator_control_result_for_another_instance_or_action_is_unexpected() {
    for (row, alias, action) in [
        (
            "another instance",
            OTHER_INSTANCE,
            EmulatorInstanceAction::Restart,
        ),
        ("another action", INSTANCE, EmulatorInstanceAction::Start),
    ] {
        let root = TempDir::new().expect("tempdir");
        let runtime = ScriptedRuntime::start(root.path(), |_| {
            vec![ScriptedConnection::new().request(move |request| {
                assert!(
                    matches!(
                        request.operation(),
                        RuntimeOperation::ControlEmulatorInstance { .. }
                    ),
                    "{:?}",
                    request.operation()
                );
                ScriptedAnswer::completed(
                    request,
                    RuntimeResult::EmulatorInstanceControlled {
                        instance_alias: alias.to_owned(),
                        action,
                        instance_index: 1,
                        running: true,
                        adb_port: None,
                        elapsed_ms: 1,
                        startup_package: StartupPackageDisposition::None,
                        startup_package_withheld: None,
                    },
                )
            })]
        });
        let client = connect(root.path(), IO);
        let restart = client.control_emulator_instance(INSTANCE, EmulatorInstanceAction::Restart);
        drop(client);

        let error = restart.expect_err(row);
        assert_code(&error, ClientCode::RuntimeResultUnexpected.code(), row);
        assert_eq!(
            error.disposition(),
            RuntimeClientErrorClass::Uncertain,
            "{row}"
        );
        runtime.finish();
    }
}

// The pause revision the caller saw (its pause receipt's or `Status`'s) and resumes.
const SEEN_REVISION: u64 = 3;
// When the scripted pauses began.
const PAUSED_SINCE_UNIX_MS: u64 = 1_800_000_000_000;

// The `Status` a reconnect reads in `owner_epoch`: the resumed `scope` paused at `revision` (not
// paused when `None`), while the scopes the resume does not name, the global pause or another
// instance's pause, stand at the seen revision.
fn status_after_the_drop(
    owner_epoch: OwnerEpoch,
    scope: &SchedulingPauseScope,
    revision: Option<u64>,
) -> RuntimeResult {
    let reason = SchedulingPauseReason::new("operator_check").expect("pause reason");
    let (global, instance) = match scope {
        SchedulingPauseScope::Global => (revision, Some(SEEN_REVISION)),
        SchedulingPauseScope::Instance { .. } => (Some(SEEN_REVISION), revision),
    };
    let issuer = IdentifierIssuer::new().expect("identifier issuer");
    let instance_status = |alias: &str, revision: Option<u64>| {
        RuntimeInstanceStatus::new(
            alias,
            *issuer.mint_instance_id().expect("instance id").transport(),
            false,
            0,
            false,
            false,
            false,
        )
        .expect("instance status")
        .with_pause(revision.map(|revision| InstancePauseState {
            revision,
            pause_reason: reason.clone(),
            since_unix_ms: PAUSED_SINCE_UNIX_MS,
            stage: InstancePauseStage::Paused,
            pause_mode: None,
            in_the_way: Vec::new(),
            expires_at_unix_ms: None,
        }))
        .expect("instance pause")
    };
    let instances = vec![
        instance_status(INSTANCE, instance),
        instance_status(OTHER_INSTANCE, Some(SEEN_REVISION)),
    ];
    let status = RuntimeControlPlaneStatus::new(owner_epoch, instances)
        .expect("status")
        .with_scheduling_pause(global.map(|revision| SchedulingPauseState {
            revision,
            pause_reason: reason,
            since_unix_ms: PAUSED_SINCE_UNIX_MS,
        }))
        .expect("global pause");
    RuntimeResult::Status { status }
}

// One row of the dropped-resume table.
struct DroppedResumeRow {
    row: &'static str,
    scope: SchedulingPauseScope,
    // The reconnect answers another owner epoch instead of the Runtime's own.
    other_epoch: bool,
    // The resumed scope's pause revision in the `Status` the reconnect reads; `None`: not
    // paused. Unread when the reconnect answers another owner epoch.
    status_revision: Option<u64>,
    // The failure's code: `runtime_operation_unsupported` settles the request (nothing was
    // lifted); `runtime_scheduling_resume_unconfirmed` leaves it uncertain.
    code: Code,
}

fn dropped_resume_rows() -> [DroppedResumeRow; 5] {
    let instance = || SchedulingPauseScope::Instance {
        instance_alias: INSTANCE.to_owned(),
    };
    let unsupported = ClientCode::RuntimeOperationUnsupported.code();
    let unconfirmed = ClientCode::RuntimeSchedulingResumeUnconfirmed.code();
    [
        DroppedResumeRow {
            row: "the global pause still at the seen revision",
            scope: SchedulingPauseScope::Global,
            other_epoch: false,
            status_revision: Some(SEEN_REVISION),
            code: unsupported,
        },
        DroppedResumeRow {
            row: "the instance pause still at the seen revision",
            scope: instance(),
            other_epoch: false,
            status_revision: Some(SEEN_REVISION),
            code: unsupported,
        },
        DroppedResumeRow {
            row: "the global pause at a later revision",
            scope: SchedulingPauseScope::Global,
            other_epoch: false,
            status_revision: Some(SEEN_REVISION + 1),
            code: unconfirmed,
        },
        DroppedResumeRow {
            row: "the instance no longer paused",
            scope: instance(),
            other_epoch: false,
            status_revision: None,
            code: unconfirmed,
        },
        DroppedResumeRow {
            row: "another owner epoch on the reconnect",
            scope: SchedulingPauseScope::Global,
            other_epoch: true,
            status_revision: Some(SEEN_REVISION),
            code: unconfirmed,
        },
    ]
}

// R12's pause/resume half (contracts/scheduling-pause.md "Conditional resume (Workflow #338
// R4)"; RuntimeClient::resume_scheduling_expected): an older Runtime cannot decode a resume
// that carries `expected` and drops the connection without a receipt. When this call wrote its
// own frame and that connection then ended before the receipt header, the client reconnects
// and, when the same owner epoch answers, reads `Status`: the resumed scope still paused at the
// expected revision means nothing was lifted, `runtime_operation_unsupported`, which settles the
// request (Workflow #338 R6); any other state is the uncertain
// `runtime_scheduling_resume_unconfirmed`; another owner epoch on the reconnect is uncertain
// (`runtime_scheduling_resume_unconfirmed` or `runtime_owner_epoch_changed`) and reads no
// `Status`. The client never falls back to an unconditional resume: the script sees exactly
// one resume, the conditional one, and no further connection.
#[test]
fn gate_a_conditional_resume_dropped_before_its_receipt_reads_status_in_the_same_owner_epoch() {
    let unsupported = ClientCode::RuntimeOperationUnsupported.code();
    let epoch_changed = ClientCode::RuntimeOwnerEpochChanged.code();
    for row in dropped_resume_rows() {
        let root = TempDir::new().expect("tempdir");
        let runtime = ScriptedRuntime::start(root.path(), {
            let scope = row.scope.clone();
            let (other_epoch, revision) = (row.other_epoch, row.status_revision);
            move |owner_epoch| {
                let asked = RuntimeOperation::ResumeScheduling {
                    scope: scope.clone(),
                    expected: Some(SchedulingPauseExpectation {
                        owner_epoch,
                        revision: SEEN_REVISION,
                    }),
                    person_dealt_with: false,
                };
                // The connection the resume is written on ends before its receipt, as an older
                // Runtime's decoder leaves it.
                let dropped = ScriptedConnection::new().request(move |request| {
                    assert_eq!(request.operation(), &asked, "the conditional resume");
                    ScriptedAnswer::Close
                });
                let reconnect = if other_epoch {
                    ScriptedConnection::in_other_epoch(
                        *IdentifierIssuer::new()
                            .expect("identifier issuer")
                            .mint_owner_epoch()
                            .expect("another owner epoch")
                            .transport(),
                    )
                } else {
                    ScriptedConnection::new().request(move |request| {
                        assert_eq!(request.operation(), &RuntimeOperation::status());
                        ScriptedAnswer::completed(
                            request,
                            status_after_the_drop(owner_epoch, &scope, revision),
                        )
                    })
                };
                vec![dropped, reconnect]
            }
        });
        let client = connect(root.path(), IO);
        let resumed = client.resume_scheduling_expected(
            row.scope,
            SchedulingPauseExpectation {
                owner_epoch: runtime.owner_epoch(),
                revision: SEEN_REVISION,
            },
        );
        drop(client);

        let record = runtime.finish();
        let resumes = record
            .connections
            .iter()
            .chain(&record.unscripted)
            .map(|connection| {
                connection.count(|operation| {
                    matches!(operation, RuntimeOperation::ResumeScheduling { .. })
                })
            })
            .sum::<usize>();
        assert_eq!(resumes, 1, "{}: resumes the script saw", row.row);
        assert_eq!(
            record.connections[1]
                .count(|operation| matches!(operation, RuntimeOperation::Status { .. })),
            usize::from(!row.other_epoch),
            "{}: Status reads on the reconnect",
            row.row
        );
        assert!(
            record.unscripted.is_empty(),
            "{}: the client connected again: {:?}",
            row.row,
            record.unscripted
        );

        let error = resumed.expect_err(row.row);
        if row.other_epoch {
            assert!(
                [row.code.as_str(), epoch_changed.as_str()].contains(&error.code().as_str()),
                "{}: {error:?}",
                row.row
            );
            assert!(
                error
                    .outcome()
                    .codes()
                    .iter()
                    .any(|code| code.as_str() == epoch_changed.as_str()),
                "{}: the epoch change is not named: {error:?}",
                row.row
            );
        } else {
            assert_code(&error, row.code, row.row);
        }
        if row.code == unsupported {
            assert_ne!(
                error.disposition(),
                RuntimeClientErrorClass::Uncertain,
                "{}: nothing was lifted: {error:?}",
                row.row
            );
        } else {
            assert_eq!(
                error.disposition(),
                RuntimeClientErrorClass::Uncertain,
                "{}: {error:?}",
                row.row
            );
        }
    }
}

// Test plan §4 #6's replacement (R5): a contained task's receipt is accepted after the IO
// budget ran out, and the request carries the default task deadline. Gates order it instead of
// a sleep: the script answers the task only once a second client on the same budget, which
// connected after the task was sent, has had its own receipt wait run out.
#[test]
fn gate_a_contained_task_receipt_outlives_the_io_budget() {
    let task_sent = ScriptedGate::new();
    let budget_spent = ScriptedGate::new();
    let root = TempDir::new().expect("tempdir");
    let runtime = ScriptedRuntime::start(root.path(), {
        let task_sent = task_sent.clone();
        let budget_spent = budget_spent.clone();
        move |_| {
            let answer_after = budget_spent.clone();
            vec![
                // The task's connection.
                ScriptedConnection::new()
                    .request(move |request| {
                        let RuntimeOperation::RunContainedTask { request: task, .. } =
                            request.operation()
                        else {
                            panic!("a contained task, got {:?}", request.operation())
                        };
                        assert_eq!(
                            task.response_deadline_ms(),
                            ContainedTaskRequest::DEFAULT_RESPONSE_DEADLINE_MS
                        );
                        let issuer = IdentifierIssuer::new().expect("identifier issuer");
                        let result = RuntimeResult::ContainedTaskCompleted {
                            run_id: *issuer.mint_run_id().expect("run id").transport(),
                            task_id: *issuer.mint_task_id().expect("task id").transport(),
                            task_request_id: request.request_id(),
                            response_deadline_monotonic_ms: Some(60_000),
                            task_result: TaskOutcome::Success,
                            final_page: None,
                            executed_steps: 1,
                        };
                        task_sent.open();
                        ScriptedAnswer::completed(request, result).after(&answer_after)
                    })
                    // The flow's projection query.
                    .ledger(Vec::new()),
                // The second client's connection: one request whose receipt never comes.
                ScriptedConnection::new()
                    .request(|request| {
                        expect_health(request);
                        ScriptedAnswer::StallUntilClosed
                    })
                    .open(&budget_spent),
            ]
        }
    });
    let second = {
        let state_root = root.path().to_path_buf();
        thread::spawn(move || {
            task_sent.wait();
            let second = connect(&state_root, SHORT_IO);
            second.health()
        })
    };
    let client = connect(root.path(), SHORT_IO);
    let output = client.run_contained_task(INSTANCE, contained_task_request());
    let second = second.join().expect("the second client");
    drop(client);

    let second = second.expect_err("the second client's receipt never comes");
    assert_code(
        &second,
        ClientCode::RuntimeReceiptHeaderFailed.code(),
        "the IO budget ran out",
    );
    let output = output.expect("the task's receipt after the IO budget");
    assert!(matches!(
        output.receipt().result(),
        Some(RuntimeResult::ContainedTaskCompleted { .. })
    ));
    let record = runtime.finish();
    assert_eq!(
        record.connections[0]
            .count(|operation| matches!(operation, RuntimeOperation::RunContainedTask { .. })),
        1
    );
}

/// The fixture run's neutral labels.
const PACKAGE: &str = "neutral.main";
const TASK_LABEL: &str = "neutral.task";
const PAGE: &str = "neutral/home";
const STEP: &str = "neutral.tap";
/// The time of the fixture ledger's first record.
const RECORDED_FROM_UNIX_MS: u64 = 1_800_000_000_000;

/// One contained run's scripted ledger, built record by record in sequence order.
struct RunLedger {
    issuer: IdentifierIssuer,
    request_id: RequestId,
    run_id: RunId,
    lease_id: LeaseId,
    /// The run's own links: instance, request, correlation, task, run and lease.
    run_links: EventLinksDraft,
    /// The request alone, as the command that submitted the run links it.
    request_links: EventLinksDraft,
    /// The lease alone, as its release or expiry links it.
    lease_links: EventLinksDraft,
    events: Vec<ProjectedEvent>,
}

impl RunLedger {
    fn new() -> Self {
        let issuer = IdentifierIssuer::new().expect("identifier issuer");
        let request = issuer.mint_request_id().expect("request id");
        let run = issuer.mint_run_id().expect("run id");
        let lease = issuer.mint_lease_id().expect("lease id");
        let request_id = *request.transport();
        let run_id = *run.transport();
        let lease_id = *lease.transport();
        let request_links = EventLinksDraft::default().with_request_id(request);
        let lease_links = EventLinksDraft::default().with_lease_id(lease);
        let run_links = EventLinksDraft::default()
            .with_instance_id(issuer.mint_instance_id().expect("instance id"))
            .with_request_id(request)
            .with_correlation_id(issuer.mint_correlation_id().expect("correlation id"))
            .with_task_id(issuer.mint_task_id().expect("task id"))
            .with_run_id(run)
            .with_lease_id(lease);
        Self {
            issuer,
            request_id,
            run_id,
            lease_id,
            run_links,
            request_links,
            lease_links,
            events: Vec::new(),
        }
    }

    /// Records one event at the next sequence, as a Forensic read projects it.
    fn record(
        mut self,
        origin: EventOrigin,
        links: EventLinksDraft,
        payload: EventPayloadDraft,
    ) -> Self {
        let sequence = u64::try_from(self.events.len()).expect("ledger length") + 1;
        let sanitized = EventDraft::new(
            self.issuer.mint_event_id().expect("event id"),
            RECORDED_FROM_UNIX_MS + sequence,
            EventSeverity::Info,
            origin,
            links,
            payload,
        )
        .sanitize(&RejectProjectionSecrets)
        .expect("sanitize a scripted ledger event");
        self.events.push(ProjectedEvent {
            views: Vec::new(),
            artifact_evictions: Vec::new(),
            schema_version: sanitized.schema_version().to_owned(),
            sequence,
            event_id: *sanitized.event_id(),
            timestamp_unix_ms: sanitized.timestamp_unix_ms(),
            event_type: sanitized.event_type(),
            severity: sanitized.severity(),
            sensitivity: sanitized.sensitivity(),
            origin: sanitized.origin().clone(),
            links: sanitized.links().clone(),
            payload_schema: sanitized.payload_schema().to_owned(),
            payload: ProjectionPayload::Full(Box::new(sanitized.payload().clone())),
            artifacts: Vec::new(),
        });
        self
    }

    fn runtime_origin() -> EventOrigin {
        EventOrigin::new(
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
        )
    }

    fn scheduler_origin() -> EventOrigin {
        EventOrigin::new(
            EventSource::Scheduler,
            OriginModule::Scheduler,
            EventActor::Scheduler,
        )
    }

    /// The CLI's command that submitted the run: a manual run.
    fn cli_command(self) -> Self {
        let links = self.request_links.clone();
        self.record(
            EventOrigin::new(EventSource::Cli, OriginModule::Actingctl, EventActor::Cli),
            links,
            ClientPayloadDraft::cli_command(EventAction::RuntimeTaskRun, AuditInput::new()).into(),
        )
    }

    /// The scheduler's command that submitted the run: a scheduled run.
    fn scheduler_command(self) -> Self {
        let links = self.request_links.clone();
        self.record(
            Self::scheduler_origin(),
            links,
            CommandPayloadDraft::received(EventAction::RuntimeTaskRun, AuditInput::new()).into(),
        )
    }

    fn fact(self, fact: TaskSemanticFact) -> Self {
        let links = self.run_links.clone();
        self.record(
            Self::runtime_origin(),
            links,
            TaskPayloadDraft::semantic(fact, AuditInput::new()).into(),
        )
    }

    /// The run's package admission (`task.requested` with `PackageAdmitted`).
    fn admitted(self) -> Self {
        self.fact(TaskSemanticFact::PackageAdmitted {
            package_label: PACKAGE.to_owned(),
            task_label: TASK_LABEL.to_owned(),
            response_deadline_monotonic_ms: None,
            content_hash: None,
            variables: None,
        })
    }

    /// A `task.requested` whose payload is a plain request, not a package admission.
    fn requested(self) -> Self {
        let links = self.run_links.clone();
        self.record(
            Self::runtime_origin(),
            links,
            TaskPayloadDraft::requested(EventAction::RuntimeTaskRun, AuditInput::new()).into(),
        )
    }

    fn step_started(self) -> Self {
        self.fact(TaskSemanticFact::StepStarted {
            step_index: 0,
            operation_label: STEP.to_owned(),
            from_page: PAGE.to_owned(),
            phase: None,
            external: None,
        })
    }

    /// Workflow #501 L-1: step `step_index`, performed by the external runner `runner`: its start
    /// with the runner's tag and its effect with its program's result, which holds `probe`, both
    /// linked to the step's action id as the host links them.
    fn external_step(
        self,
        step_index: u32,
        runner: &str,
        probe: Option<actingcommand_contract::ExternalProbeSummary>,
    ) -> Self {
        let links = self
            .run_links
            .clone()
            .with_action_id(self.issuer.mint_action_id().expect("action id"));
        let started = TaskPayloadDraft::semantic(
            TaskSemanticFact::StepStarted {
                step_index,
                operation_label: STEP.to_owned(),
                from_page: PAGE.to_owned(),
                phase: None,
                external: Some(actingcommand_contract::ExternalRunnerTag {
                    runner: runner.to_owned(),
                    device_access: actingcommand_contract::ExternalDeviceAccess::Lent,
                }),
            },
            AuditInput::new(),
        );
        let result = actingcommand_contract::ExternalStepResult {
            exit_code: Some(0),
            ..program_result(probe)
        };
        let completed = TaskPayloadDraft::semantic(
            TaskSemanticFact::EffectCompleted {
                step_index,
                operation_label: STEP.to_owned(),
                external_result: Some(Box::new(result)),
            },
            AuditInput::new(),
        );
        self.record(Self::runtime_origin(), links.clone(), started.into())
            .record(Self::runtime_origin(), links, completed.into())
    }

    /// Workflow #501 L-1 (the independent review's addition): step `step_index`, performed by the
    /// external runner `runner`, started under its action id and never finished, with no effect:
    /// the run ends in it, its program not having exited on its own.
    fn external_step_started(self, step_index: u32, runner: &str) -> Self {
        let links = self
            .run_links
            .clone()
            .with_action_id(self.issuer.mint_action_id().expect("action id"));
        let started = TaskPayloadDraft::semantic(
            TaskSemanticFact::StepStarted {
                step_index,
                operation_label: STEP.to_owned(),
                from_page: PAGE.to_owned(),
                phase: None,
                external: Some(actingcommand_contract::ExternalRunnerTag {
                    runner: runner.to_owned(),
                    device_access: actingcommand_contract::ExternalDeviceAccess::Lent,
                }),
            },
            AuditInput::new(),
        );
        self.record(Self::runtime_origin(), links, started.into())
    }

    /// Workflow #501 L-1 (the independent review's addition): a native step `step_index`, started
    /// and never finished.
    fn native_step_started(self, step_index: u32) -> Self {
        self.fact(TaskSemanticFact::StepStarted {
            step_index,
            operation_label: STEP.to_owned(),
            from_page: PAGE.to_owned(),
            phase: None,
            external: None,
        })
    }

    /// Workflow #501 L-1 (the independent review's addition): the run's failed terminal, carrying
    /// `external_result`.
    fn failed_with(self, external_result: actingcommand_contract::ExternalStepResult) -> Self {
        self.fact(TaskSemanticFact::TerminalCommitted {
            task_result: TaskOutcome::Failure,
            final_page: None,
            executed_steps: Some(1),
            outcome: Some(Outcome::new(
                RuntimeErrorCode::ContainedTaskDeadlineExceeded,
            )),
            failure_severe: false,
            scheduling_disposition: None,
            task_timing: None,
            external_result: Some(Box::new(external_result)),
        })
    }

    fn terminal(self, task_result: TaskOutcome, outcome: Option<Outcome>) -> Self {
        self.fact(TaskSemanticFact::TerminalCommitted {
            task_result,
            final_page: Some(PAGE.to_owned()),
            executed_steps: Some(1),
            outcome,
            failure_severe: false,
            scheduling_disposition: None,
            task_timing: None,
            external_result: None,
        })
    }

    fn runtime_started(self) -> Self {
        self.record(
            Self::runtime_origin(),
            EventLinksDraft::default(),
            RuntimePayloadDraft::started(EventAction::RuntimeStart, AuditInput::new()).into(),
        )
    }

    fn runtime_takeover(self) -> Self {
        self.record(
            Self::runtime_origin(),
            EventLinksDraft::default(),
            RuntimePayloadDraft::takeover(EventAction::RuntimeTakeover, AuditInput::new()).into(),
        )
    }

    fn lease_released(self) -> Self {
        let links = self.lease_links.clone();
        self.record(
            Self::scheduler_origin(),
            links,
            LeasePayloadDraft::released(
                EventAction::LeaseRelease,
                EffectDisposition::Performed,
                AuditInput::new(),
            )
            .into(),
        )
    }

    fn lease_expired(self) -> Self {
        let links = self.lease_links.clone();
        self.record(
            Self::scheduler_origin(),
            links,
            LeasePayloadDraft::expired(
                EventAction::LeaseExpire,
                EffectDisposition::Performed,
                AuditInput::new(),
            )
            .into(),
        )
    }

    /// The status of the run as a client reads it from this ledger by `key`.
    fn status(self, key: RunKey, mode: RunStatusMode) -> ContainedRunStatus {
        let events = self.events;
        let root = TempDir::new().expect("tempdir");
        let runtime = ScriptedRuntime::start(root.path(), move |_| {
            vec![ScriptedConnection::new().ledger(events)]
        });
        let client = connect(root.path(), IO);
        let status = client.contained_run_status(key, mode);
        drop(client);
        runtime.finish();
        status.unwrap_or_else(|error| panic!("the run status: {error:?}"))
    }

    fn by_request(self, mode: RunStatusMode) -> ContainedRunStatus {
        let key = RunKey::RequestId(self.request_id);
        self.status(key, mode)
    }
}

// G9 (R7): Workflow #338 R1. Only a package admission makes a run admitted; a step started
// after it makes it running; a terminal decides succeeded, failed or cancelled by its outcome,
// with its failure code and the cancellation reason `from_failure_code` gives. Brief mode
// carries no progress.
#[test]
fn gate_a_run_is_admitted_then_running_then_the_outcome_of_its_terminal() {
    let ledger = RunLedger::new().cli_command().requested();
    let status = ledger.by_request(RunStatusMode::Full);
    assert_ne!(
        status.state,
        ContainedRunState::Admitted,
        "a plain task request is no package admission"
    );

    let ledger = RunLedger::new().cli_command().admitted();
    let (request_id, run_id) = (ledger.request_id, ledger.run_id);
    let status = ledger.by_request(RunStatusMode::Full);
    assert_eq!(status.state, ContainedRunState::Admitted);
    assert_eq!(status.request_id, Some(request_id));
    assert_eq!(status.run_id, Some(run_id));
    assert_eq!(status.package_label.as_deref(), Some(PACKAGE));
    assert_eq!(status.evidence.admitted_sequence, Some(2));
    assert!(status.terminal.is_none());

    let running = || RunLedger::new().cli_command().admitted().step_started();
    let status = running().by_request(RunStatusMode::Full);
    assert_eq!(status.state, ContainedRunState::Running);
    assert_eq!(
        status.progress,
        Some(ContainedRunProgress {
            step_index: 0,
            operation_label: STEP.to_owned(),
            page: PAGE.to_owned(),
        })
    );
    let status = running().by_request(RunStatusMode::Brief);
    assert_eq!(status.state, ContainedRunState::Running);
    assert!(
        status.progress.is_none(),
        "brief mode: {:?}",
        status.progress
    );

    let failure = SharedCode::ContainedTaskHomeEntryNotMatched.code();
    let cancelled = RuntimeErrorCode::ContainedTaskCancelled.code();
    for (row, task_result, outcome, state, failure_code, reason) in [
        (
            "succeeded",
            TaskOutcome::Success,
            None,
            ContainedRunState::Succeeded,
            None,
            None,
        ),
        (
            "failed",
            TaskOutcome::Failure,
            Some(failure),
            ContainedRunState::Failed,
            Some(failure),
            None,
        ),
        (
            "cancelled",
            TaskOutcome::Cancelled,
            Some(cancelled),
            ContainedRunState::Cancelled,
            Some(cancelled),
            Some(ContainedTaskCancellationReason::ClientRequested),
        ),
    ] {
        let status = running()
            .terminal(task_result, outcome.map(Outcome::new))
            .by_request(RunStatusMode::Full);
        assert_eq!(status.state, state, "{row}");
        let terminal = status
            .terminal
            .unwrap_or_else(|| panic!("{row}: the run's terminal"));
        assert_eq!(terminal.outcome, task_result, "{row}");
        assert_eq!(
            terminal.failure_code.as_ref().map(|code| code.as_str()),
            failure_code.map(|code| code.as_str()),
            "{row}"
        );
        assert_eq!(terminal.cancellation_reason, reason, "{row}");
    }
}

// Workflow #469 F1 (register §1.387): the terminal of a run's status, brief and full, carries
// what codes mode keeps of its terminal outcome's values (`Outcome::codes_only`) as
// `failure_values`: a word of a vocabulary (`receipt_state`), and neither an id (`lease_id`) nor
// a duration (`retry_after_ms`). A terminal outcome without such a value, and a terminal without
// an outcome, give no member: the terminal's JSON is the text it was before the member.
#[test]
fn f1_a_run_terminal_carries_the_values_codes_mode_keeps_of_its_outcome() {
    let running = || RunLedger::new().cli_command().admitted().step_started();
    let failure = RuntimeErrorCode::ContainedTaskDeadlineExceeded;
    for mode in [RunStatusMode::Brief, RunStatusMode::Full] {
        let outcome = Outcome::new(failure)
            .receipt_state(RuntimeReceiptState::Failed)
            .lease_id("lease_00000000000000000000000000000001")
            .retry_after_ms(1_500_u64);
        let status = running()
            .terminal(TaskOutcome::Failure, Some(outcome))
            .by_request(mode);
        assert_eq!(status.state, ContainedRunState::Failed, "{mode:?}");
        let terminal = status
            .terminal
            .as_ref()
            .unwrap_or_else(|| panic!("{mode:?}: the run's terminal"));
        assert_eq!(
            terminal.failure_code.as_ref().map(|code| code.as_str()),
            Some(failure.as_str()),
            "{mode:?}"
        );
        let mut kept = serde_json::Map::new();
        kept.insert("receipt_state".to_owned(), serde_json::json!("failed"));
        assert_eq!(terminal.failure_values, kept, "{mode:?}");
        let value = serde_json::to_value(&status).expect("run status JSON");
        assert_eq!(
            value["terminal"]["failure_values"],
            serde_json::Value::Object(kept),
            "{mode:?}"
        );
    }

    let not_kept = SharedCode::ContainedTaskHomeEntryNotMatched.code();
    for (row, task_result, outcome) in [
        ("succeeded, no outcome", TaskOutcome::Success, None),
        (
            "failed, only values codes mode drops",
            TaskOutcome::Failure,
            Some(
                Outcome::new(not_kept)
                    .request_id("request_00000000000000000000000000000001")
                    .host_halted(false),
            ),
        ),
    ] {
        for mode in [RunStatusMode::Brief, RunStatusMode::Full] {
            let status = running()
                .terminal(task_result, outcome.clone())
                .by_request(mode);
            let terminal = status
                .terminal
                .as_ref()
                .unwrap_or_else(|| panic!("{row}, {mode:?}: the run's terminal"));
            assert!(terminal.failure_values.is_empty(), "{row}, {mode:?}");
            // The members a terminal had before Workflow #469 F1, in their order.
            let mut before = serde_json::Map::new();
            before.insert("outcome".to_owned(), serde_json::json!(task_result));
            if outcome.is_some() {
                before.insert(
                    "failure_code".to_owned(),
                    serde_json::json!(not_kept.as_str()),
                );
            }
            before.insert("final_page".to_owned(), serde_json::json!(PAGE));
            before.insert("executed_steps".to_owned(), serde_json::json!(1));
            before.insert("sequence".to_owned(), serde_json::json!(terminal.sequence));
            before.insert("event_id".to_owned(), serde_json::json!(terminal.event_id));
            assert_eq!(
                serde_json::to_string(terminal).expect("terminal JSON"),
                serde_json::Value::Object(before).to_string(),
                "{row}, {mode:?}"
            );
        }
    }
}

// Workflow #463 S3-3 (register §1.410): the terminal of a run's status, brief and full, names the
// business end the run finished on as `outcome_key`, the key of the package's mapping the host
// wrote on the terminal fact (`scheduling_disposition`): a run completed on its target page has
// the target mapping's key, one completed on an ending page the ending's key. A failed or
// cancelled run, and a completed run of a package without mappings, carry no disposition: their
// terminal has no such member, never an empty text.
#[test]
fn s3_3_a_run_terminal_names_the_outcome_key_of_the_end_it_finished_on() {
    let running = || RunLedger::new().cli_command().admitted().step_started();
    // A completed run the host keyed by the mapping of the page it finished on.
    let keyed = |final_page: &str, outcome_key: &str| {
        let disposition = actingcommand_contract::SchedulingDisposition::new(
            outcome_key,
            actingcommand_contract::SchedulingEffectEvidence::NoDesignatedEffect,
        )
        .expect("scheduling disposition");
        running().fact(TaskSemanticFact::TerminalCommitted {
            task_result: TaskOutcome::Success,
            final_page: Some(final_page.to_owned()),
            executed_steps: Some(1),
            outcome: None,
            failure_severe: false,
            scheduling_disposition: Some(disposition),
            task_timing: None,
            external_result: None,
        })
    };
    for (row, final_page, outcome_key) in [
        ("the target page", "neutral/target", "task_done"),
        ("an ending page", "neutral/ending", "task_short"),
    ] {
        for mode in [RunStatusMode::Brief, RunStatusMode::Full] {
            let status = keyed(final_page, outcome_key).by_request(mode);
            assert_eq!(
                status.state,
                ContainedRunState::Succeeded,
                "{row}, {mode:?}"
            );
            let terminal = status
                .terminal
                .as_ref()
                .unwrap_or_else(|| panic!("{row}, {mode:?}: the run's terminal"));
            assert_eq!(
                terminal.final_page.as_deref(),
                Some(final_page),
                "{row}, {mode:?}"
            );
            assert_eq!(
                terminal.outcome_key.as_deref(),
                Some(outcome_key),
                "{row}, {mode:?}"
            );
            let value = serde_json::to_value(&status).expect("run status JSON");
            assert_eq!(
                value["terminal"]["outcome_key"],
                serde_json::json!(outcome_key),
                "{row}, {mode:?}"
            );
        }
    }

    let failure = SharedCode::ContainedTaskHomeEntryNotMatched.code();
    let cancelled = RuntimeErrorCode::ContainedTaskCancelled.code();
    for (row, task_result, outcome, state) in [
        (
            "failed",
            TaskOutcome::Failure,
            Some(Outcome::new(failure)),
            ContainedRunState::Failed,
        ),
        (
            "cancelled",
            TaskOutcome::Cancelled,
            Some(Outcome::new(cancelled)),
            ContainedRunState::Cancelled,
        ),
        (
            "completed, a package without mappings",
            TaskOutcome::Success,
            None,
            ContainedRunState::Succeeded,
        ),
    ] {
        for mode in [RunStatusMode::Brief, RunStatusMode::Full] {
            let status = running()
                .terminal(task_result, outcome.clone())
                .by_request(mode);
            assert_eq!(status.state, state, "{row}, {mode:?}");
            let terminal = status
                .terminal
                .as_ref()
                .unwrap_or_else(|| panic!("{row}, {mode:?}: the run's terminal"));
            assert!(
                terminal.outcome_key.is_none(),
                "{row}, {mode:?}: {:?}",
                terminal.outcome_key
            );
            let value = serde_json::to_value(&status).expect("run status JSON");
            assert!(
                value["terminal"].get("outcome_key").is_none(),
                "{row}, {mode:?}: {value}"
            );
        }
    }
}

// G9 (R7): Workflow #338 R1. A run without a terminal whose admission a later Runtime start
// or takeover follows is `interrupted_unterminated` (the two targeted queries the model names
// find it: neither event links a request); a terminal recorded after the restart decides the
// state instead.
#[test]
fn gate_a_run_without_a_terminal_after_a_runtime_start_or_takeover_is_interrupted_unterminated() {
    for (row, ledger) in [
        (
            "a later start",
            RunLedger::new().cli_command().admitted().runtime_started(),
        ),
        (
            "a later takeover",
            RunLedger::new().cli_command().admitted().runtime_takeover(),
        ),
    ] {
        let status = ledger.by_request(RunStatusMode::Full);
        assert_eq!(
            status.state,
            ContainedRunState::InterruptedUnterminated,
            "{row}"
        );
        assert!(status.evidence.restarted_after_admission, "{row}");
        assert!(status.terminal.is_none(), "{row}");
    }

    let status = RunLedger::new()
        .cli_command()
        .admitted()
        .runtime_started()
        .terminal(
            TaskOutcome::Cancelled,
            Some(Outcome::new(
                RuntimeErrorCode::ContainedTaskCancelled.code(),
            )),
        )
        .by_request(RunStatusMode::Full);
    assert_eq!(status.state, ContainedRunState::Cancelled);
}

// RUN-LEASE-END (O2): a run without a terminal whose lease was released or expired is
// `interrupted_unterminated` with no later Runtime start or takeover, brief and full; a run
// whose lease is still held stays `running`, and a terminal before its lease's release still
// decides the state.
#[test]
fn run_lease_end_t5_a_run_whose_lease_ended_without_a_terminal_is_interrupted_unterminated() {
    let running = || RunLedger::new().cli_command().admitted().step_started();
    for mode in [RunStatusMode::Brief, RunStatusMode::Full] {
        for (row, ledger, lease_terminal) in [
            (
                "released",
                running().lease_released(),
                ContainedTaskLeaseTerminal::Released,
            ),
            (
                "expired",
                running().lease_expired(),
                ContainedTaskLeaseTerminal::Expired,
            ),
        ] {
            let status = ledger.by_request(mode);
            assert_eq!(
                status.state,
                ContainedRunState::InterruptedUnterminated,
                "{row}, {mode:?}"
            );
            assert!(status.terminal.is_none(), "{row}, {mode:?}");
            assert!(
                !status.evidence.restarted_after_admission,
                "{row}, {mode:?}: no Runtime start or takeover"
            );
            assert_eq!(
                status.lease.and_then(|lease| lease.terminal),
                Some(lease_terminal),
                "{row}, {mode:?}"
            );
        }
        assert_eq!(
            running().by_request(mode).state,
            ContainedRunState::Running,
            "the lease still held, {mode:?}"
        );
        let status = running()
            .terminal(TaskOutcome::Success, None)
            .lease_released()
            .by_request(mode);
        assert_eq!(
            status.state,
            ContainedRunState::Succeeded,
            "a terminal, then the release, {mode:?}"
        );
    }
}

// G9 (R7): a run the ledger does not hold is `not_found`. Its status always has the
// `request_id` member: the request asked for, or null when the run was asked for by run.
#[test]
fn gate_a_run_the_ledger_does_not_hold_is_not_found_with_its_request_member_always_present() {
    let ledger = RunLedger::new().runtime_started();
    let request_id = ledger.request_id;
    let status = ledger.by_request(RunStatusMode::Full);
    assert_eq!(status.state, ContainedRunState::NotFound);
    assert_eq!(status.request_id, Some(request_id));
    let value = serde_json::to_value(&status).expect("run status JSON");
    assert_eq!(
        value.get("request_id"),
        Some(&serde_json::to_value(request_id).expect("request id JSON"))
    );

    let ledger = RunLedger::new().runtime_started();
    let run_id = ledger.run_id;
    let status = ledger.status(RunKey::RunId(run_id), RunStatusMode::Full);
    assert_eq!(status.state, ContainedRunState::NotFound);
    assert_eq!(status.run_id, Some(run_id));
    assert_eq!(status.request_id, None);
    let value = serde_json::to_value(&status).expect("run status JSON");
    assert_eq!(value.get("request_id"), Some(&serde_json::Value::Null));
}

// G9 (R7): the request's own origin event names the dispatch and origin (a CLI command is
// manual, the scheduler's received command is scheduled), and the run's lease reads its
// terminal (released or expired) although that record does not link the request.
#[test]
fn gate_a_run_names_its_dispatch_its_origin_and_its_lease_terminal() {
    for (row, ledger, dispatch, origin, lease_terminal) in [
        (
            "manual",
            RunLedger::new().cli_command().admitted().lease_released(),
            RunDispatch::Manual,
            RunOrigin::Cli,
            ContainedTaskLeaseTerminal::Released,
        ),
        (
            "scheduled",
            RunLedger::new()
                .scheduler_command()
                .admitted()
                .lease_expired(),
            RunDispatch::Scheduled,
            RunOrigin::Scheduler,
            ContainedTaskLeaseTerminal::Expired,
        ),
    ] {
        let lease_id = ledger.lease_id;
        let status = ledger.by_request(RunStatusMode::Brief);
        assert_eq!(status.dispatch, dispatch, "{row}");
        assert_eq!(status.origin, origin, "{row}");
        assert_eq!(
            status.lease,
            Some(ContainedRunLease {
                lease_id,
                terminal: Some(lease_terminal),
            }),
            "{row}"
        );
    }
}

// Workflow #501 L-1 (ledger revision 14; the coordinator's rulings of 12-14, LD3, and the
// probe summary added the same day): a run's status lists its external steps' tags, sorted and
// without repeats, in both reads; the full read also carries, in the order the steps started,
// the probe summary each external step's effect recorded, found by the step's action id (a step
// whose probe was off has none); the brief read carries no summary; a native run's full status
// has neither member and encodes without them.
#[test]
fn l1_the_full_status_carries_each_external_steps_probe_and_the_brief_none() {
    let summary = actingcommand_contract::ExternalProbeSummary {
        level: actingcommand_contract::ExternalProbeLevel::Events,
        events: 31,
        event_bytes: 7_936,
        frames: 0,
        frame_bytes: 0,
        complete: true,
        dropped: 0,
        events_artifact_id: None,
    };
    let ledger = || {
        RunLedger::new()
            .cli_command()
            .admitted()
            .external_step(0, "runner_b", Some(summary))
            .external_step(1, "runner_a", None)
            .step_started()
            .terminal(TaskOutcome::Success, None)
    };
    let tags = serde_json::json!([
        {"runner": "runner_a", "device_access": "lent"},
        {"runner": "runner_b", "device_access": "lent"},
    ]);

    let full = ledger().by_request(RunStatusMode::Full);
    assert_eq!(
        full.external_probes,
        [crate::ExternalStepProbe {
            step_index: 0,
            probe: summary,
        }]
    );
    let value = serde_json::to_value(&full).expect("run status JSON");
    assert_eq!(value.get("external"), Some(&tags), "{value}");
    assert_eq!(
        value.get("external_probes"),
        Some(&serde_json::json!([{
            "step_index": 0,
            "probe": {
                "level": "events",
                "events": 31,
                "event_bytes": 7_936,
                "frames": 0,
                "frame_bytes": 0,
                "complete": true,
                "dropped": 0,
            },
        }])),
        "{value}"
    );

    let brief = ledger().by_request(RunStatusMode::Brief);
    assert!(brief.external_probes.is_empty(), "{brief:?}");
    let value = serde_json::to_value(&brief).expect("run status JSON");
    assert_eq!(value.get("external"), Some(&tags), "{value}");
    assert!(value.get("external_probes").is_none(), "{value}");

    let native = RunLedger::new()
        .cli_command()
        .admitted()
        .step_started()
        .terminal(TaskOutcome::Success, None)
        .by_request(RunStatusMode::Full);
    assert!(native.external.is_empty() && native.external_probes.is_empty());
    let value = serde_json::to_value(&native).expect("run status JSON");
    assert!(
        value.get("external").is_none() && value.get("external_probes").is_none(),
        "{value}"
    );
}

/// Workflow #501 L-1: what an external step's program left, holding `probe`: a handshake and no
/// exit code, as a program that did not exit on its own left it (an effect's adds its exit code).
fn program_result(
    probe: Option<actingcommand_contract::ExternalProbeSummary>,
) -> actingcommand_contract::ExternalStepResult {
    actingcommand_contract::ExternalStepResult {
        exit_code: None,
        duration_ms: 120_000,
        output: None,
        handshake: Some(actingcommand_contract::ExternalHandshake {
            adapter_name: "neutral-adapter".to_owned(),
            adapter_version: "1.0.0".to_owned(),
            engine_version: "neutral engine 2".to_owned(),
        }),
        hash_check: actingcommand_contract::ExternalHashCheck::Unchecked,
        proxy: None,
        probe,
    }
}

// Workflow #501 L-1, the independent review's addition: the external step a run ended in, whose
// program did not exit on its own, has no effect; the full read carries the probe summary the
// run's failed terminal recorded for it, after the summaries of the steps before it, and the
// brief read none. A run that ended in a native step gives the terminal's summary to no step.
#[test]
fn l1_the_full_status_carries_the_probe_of_the_external_step_the_run_ended_in() {
    let earlier = actingcommand_contract::ExternalProbeSummary {
        level: actingcommand_contract::ExternalProbeLevel::Events,
        events: 31,
        event_bytes: 7_936,
        frames: 0,
        frame_bytes: 0,
        complete: true,
        dropped: 0,
        events_artifact_id: None,
    };
    let ended = actingcommand_contract::ExternalProbeSummary {
        level: actingcommand_contract::ExternalProbeLevel::Frames,
        events: 12,
        event_bytes: 3_072,
        frames: 4,
        frame_bytes: 3_686_400,
        complete: false,
        dropped: 1,
        events_artifact_id: None,
    };
    let ledger = || {
        RunLedger::new()
            .cli_command()
            .admitted()
            .external_step(0, "runner_b", Some(earlier))
            .external_step_started(1, "runner_a")
            .failed_with(program_result(Some(ended)))
    };

    let full = ledger().by_request(RunStatusMode::Full);
    assert_eq!(full.state, ContainedRunState::Failed);
    assert_eq!(
        full.external_probes,
        [
            crate::ExternalStepProbe {
                step_index: 0,
                probe: earlier,
            },
            crate::ExternalStepProbe {
                step_index: 1,
                probe: ended,
            },
        ]
    );
    let brief = ledger().by_request(RunStatusMode::Brief);
    assert!(brief.external_probes.is_empty(), "{brief:?}");
    assert_eq!(brief.external.len(), 2, "{brief:?}");

    let native_end = RunLedger::new()
        .cli_command()
        .admitted()
        .external_step(0, "runner_a", None)
        .native_step_started(1)
        .failed_with(program_result(Some(ended)))
        .by_request(RunStatusMode::Full);
    assert_eq!(native_end.state, ContainedRunState::Failed);
    assert!(native_end.external_probes.is_empty(), "{native_end:?}");
}
