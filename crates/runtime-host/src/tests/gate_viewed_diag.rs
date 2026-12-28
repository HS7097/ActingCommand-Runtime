// SPDX-License-Identifier: AGPL-3.0-only

//! Viewed diagnostics (contracts/ledger-store.md, "Frame cleaner"; contracts/runtime-interface.md,
//! `evidence confirm-read`), the two entries of `evidence mark-seen` on a real host. A direct run
//! of the neutral package ends with its diagnostic, which statement D keeps, younger than its age.
//! The Lab's own code of the row (`lab_ops::evidence_read`), connected as `actinglab`'s command
//! line connects, (Lab, Lab), and as the Lab's MCP server does, (Cli, Cli), each on a host of its
//! own:
//! - a run this ledger does not hold is refused and nothing is recorded;
//! - the run is confirmed by one `client.action` of the entry's origin, control
//!   `evidence_read_run`, naming the run, and statement D then answers `remove` for the run's
//!   diagnostic at the same time and age. (Until now the host refused the command line's envelope,
//!   `client_action_invalid`, and the frame index took none of it.)

use super::*;
use actingcommand_contract::outcome::Detail;
use actingcommand_contract::{ArtifactId, ClientPayload, EVIDENCE_READ_RUN_CONTROL};
use actingcommand_lab_ops::cli_line::Exit;
use actingcommand_lab_ops::evidence_read;
use actingcommand_lab_ops::front::{Connection, Front};
use actingcommand_lab_ops::initiator::Initiator;
use actingcommand_ledger::{DiagnosticQueryAction, FrameQuery, FrameQueryOutcome};
use std::ffi::OsString;

const ALIAS: &str = "viewed-diag.instance";
/// The diagnostics' age: two days.
const AGE_MS: u64 = 2 * 86_400_000;
/// `ledger_observer.read_check_vm_steps` of the test's own reads.
const CHECK_VM_STEPS: u32 = 1_000;

/// `evidence mark-seen --run <run>` through `front`, as the row's own code serves it.
fn mark_run(root: &TempDir, front: Front, run: &RunId) -> Exit {
    let arguments = [
        OsString::from(evidence_read::COMMAND),
        OsString::from(evidence_read::MARK_SEEN),
        OsString::from("--state-root"),
        root.path().as_os_str().to_owned(),
        OsString::from("--run"),
        OsString::from(crate::failure_identity::identifier_text(run)),
    ];
    evidence_read::dispatch_on(&arguments, Detail::Full, Connection::Connect(front))
        .expect("the row is served")
}

/// The read confirmations the host's ledger holds.
fn confirmations(host: &RuntimeHost) -> Vec<PersistedEvent> {
    host.query_persisted_events_for_test(EventQuery {
        event_type: Some(EventType::ClientAction),
        ..EventQuery::default()
    })
    .expect("the client actions")
}

/// Statement D's action for each of `objects` at `now`, on the live root.
fn actions(root: &TempDir, objects: &[ArtifactId], now: u64) -> Vec<DiagnosticQueryAction> {
    let mut query =
        FrameQuery::open_state_root(root.path(), CHECK_VM_STEPS).expect("a read-only query");
    match query
        .diagnostics(objects, now, AGE_MS)
        .expect("statement D")
    {
        FrameQueryOutcome::Answered { value, .. } => {
            value.into_iter().map(|answer| answer.action).collect()
        }
        other => panic!("statement D: {other:?}"),
    }
}

#[test]
fn viewed_diag_both_entries_record_the_confirmation_that_ends_a_runs_diagnostics_age() {
    for (front, actor, source) in [
        (
            Front::Actinglab(Initiator::LabCli),
            EventActor::Lab,
            EventSource::Lab,
        ),
        (Front::Mcp, EventActor::Cli, EventSource::Cli),
    ] {
        let root = TempDir::new().expect("tempdir");
        let state = Arc::new(FakeState::default());
        let package = super::gate_369s5::direct_run_package(&root, &state);
        let host = RuntimeHost::start(
            config(&root).with_frame_cleaner_held_for_test(),
            Arc::new(FakeProvider::one(ALIAS, instance_id(), state)),
        )
        .expect("runtime host");
        let ids = IdentifierIssuer::new().expect("identifier issuer");
        let request = runtime_request(
            &ids,
            RuntimeOperation::run_contained_task(
                ALIAS,
                ids.mint_holder_id().expect("holder"),
                ContainedTaskRequest::new(package).expect("task request"),
            ),
        );
        let receipt = host
            .process_request_for_test(&request, ConnectionId::new(1).expect("connection"))
            .expect("a receipt");
        assert_eq!(
            receipt.state(),
            RuntimeReceiptState::Completed,
            "{receipt:?}"
        );
        let verified = host
            .query_persisted_events_for_test(EventQuery {
                request_id: Some(request.request_id()),
                event_type: Some(EventType::ArtifactVerified),
                ..EventQuery::default()
            })
            .expect("the run's verified artifacts");
        let diagnostics = verified
            .iter()
            .flat_map(PersistedEvent::artifacts)
            .filter(|artifact| {
                artifact.kind() == ArtifactKind::DiagnosticJson && artifact.run_id().is_some()
            })
            .collect::<Vec<_>>();
        let run = diagnostics
            .first()
            .and_then(|artifact| artifact.run_id())
            .copied()
            .expect("the run's diagnostic");
        let objects = diagnostics
            .iter()
            .map(|artifact| *artifact.artifact_id())
            .collect::<Vec<_>>();
        // A second after the newest of them, far from the age.
        let now = diagnostics
            .iter()
            .map(|artifact| artifact.created_at_unix_ms())
            .max()
            .expect("the run's diagnostic")
            + 1_000;
        let all = |action: DiagnosticQueryAction| vec![action; objects.len()];
        assert_eq!(
            actions(&root, &objects, now),
            all(DiagnosticQueryAction::Keep),
            "{front:?}: younger than the age"
        );

        let unknown = *ids.mint_run_id().expect("run").transport();
        let refused = mark_run(&root, front, &unknown);
        assert_ne!(refused.code, 0, "{front:?}: {refused:?}");
        assert!(
            confirmations(&host).is_empty(),
            "{front:?}: nothing is recorded of a refused confirmation"
        );

        let answered = mark_run(&root, front, &run);
        assert_eq!(answered.code, 0, "{front:?}: {answered:?}");
        let recorded = confirmations(&host);
        let [record] = recorded.as_slice() else {
            panic!("{front:?}: one confirmation: {recorded:#?}");
        };
        assert_eq!(
            (record.origin().actor(), record.origin().source()),
            (actor, source),
            "{front:?}: the entry's own origin"
        );
        let EventPayload::Client(ClientPayload::Action(payload)) = record.payload() else {
            panic!("{front:?}: a client action: {record:#?}");
        };
        assert_eq!(payload.record().control_id(), EVIDENCE_READ_RUN_CONTROL);
        assert_eq!(
            payload.record().value(),
            Some(&ClientActionValue::PathSafeString(
                crate::failure_identity::identifier_text(&run)
            ))
        );
        assert_eq!(
            actions(&root, &objects, now),
            all(DiagnosticQueryAction::Remove),
            "{front:?}: its run is confirmed"
        );
        host.close().expect("close host");
    }
}
