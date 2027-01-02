// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #531 (since 0.12.205; `ledger` 22; contracts/performance-timing-signals.md, "The parts
//! of an acquisition"): what a backend measured of a capture's parts is on that capture's own
//! `capture.completed`, of a run and of an observation, and a capture whose backend measured none
//! has no such member. The backend is the fixture's; the numbers are made up.

use super::*;
use actingcommand_contract::CaptureTiming;

const ALIAS: &str = "neutral.instance";

/// The member `capture_timing` of each `capture.completed` under `correlation_id`, in their order,
/// and whether the record names it.
fn recorded(
    client: &mut TestClient,
    correlation_id: CorrelationId,
) -> Vec<(Option<CaptureTiming>, bool)> {
    projected_events(
        client,
        EventQuery {
            correlation_id: Some(correlation_id),
            ..EventQuery::default()
        },
    )
    .iter()
    .filter(|event| event.event_type == EventType::CaptureCompleted)
    .map(|event| {
        let ProjectionPayload::Full(payload) = &event.payload else {
            panic!("a full record");
        };
        let EventPayload::Capture(CapturePayload::Completed(completed)) = payload.as_ref() else {
            panic!("a completed capture");
        };
        let named = serde_json::to_string(payload)
            .expect("the record encodes")
            .contains("capture_timing");
        (completed.capture_timing().copied(), named)
    })
    .collect()
}

/// The first two frames are a run's (the package takes one before its input and one after it), each
/// with its own numbers on its own record; the third is an observation's; the fourth, whose backend
/// measured nothing, has a record that does not name the member.
#[test]
fn ct_host_1_each_captures_record_has_the_parts_its_own_backend_measured() {
    let first = CaptureTiming {
        frame_age_us: Some(950_120),
        stream_first_frame_us: Some(950_000),
        decode_us: Some(41_000),
        ..CaptureTiming::default()
    };
    let second = CaptureTiming {
        frame_age_us: Some(354_059),
        stream_first_frame_us: None,
        ..first
    };
    let observed = CaptureTiming {
        decode_us: Some(52_000),
        acib_request_ms: Some(401),
        acib_command_ms: Some(977),
        child_cpu_us: Some(46_000),
        ..CaptureTiming::default()
    };
    let root = TempDir::new().expect("tempdir");
    let package = root.path().join("neutral-task.zip");
    fs::write(&package, neutral_contained_task_package(true)).expect("write package");
    let state = Arc::new(FakeState::default());
    state.physical_task_geometry.store(true, Ordering::Release);
    state
        .transition_capture_after_input
        .store(true, Ordering::Release);
    let measure = |timings: &[CaptureTiming]| {
        state
            .capture_timings
            .lock()
            .expect("capture timings")
            .extend(timings.iter().copied());
    };
    let host = host_with_state(&root, ALIAS, Arc::clone(&state));
    let mut client = TestClient::connect(&host);

    measure(&[first, second]);
    let correlation = client.ids.mint_correlation_id().expect("correlation");
    let run = *correlation.transport();
    let request = client.request_with_correlation(
        correlation,
        RuntimeOperation::run_contained_task(
            ALIAS,
            client.ids.mint_holder_id().expect("holder"),
            ContainedTaskRequest::new(package.display().to_string()).expect("task request"),
        ),
    );
    let receipt = client.send(&request);
    assert_eq!(receipt.state(), RuntimeReceiptState::Completed);
    assert_eq!(
        recorded(&mut client, run),
        [(Some(first), true), (Some(second), true)]
    );

    for (timings, expected) in [
        (vec![observed], (Some(observed), true)),
        (Vec::new(), (None, false)),
    ] {
        measure(&timings);
        let correlation = client.ids.mint_correlation_id().expect("correlation");
        let observation = *correlation.transport();
        let request = client.request_with_correlation(
            correlation,
            RuntimeOperation::ObserveReadonly {
                instance_alias: ALIAS.to_owned(),
            },
        );
        let receipt = client.send(&request);
        assert_eq!(receipt.state(), RuntimeReceiptState::Completed);
        assert_eq!(recorded(&mut client, observation), [expected]);
    }
    drop(client);
    host.close().expect("close host");
}
