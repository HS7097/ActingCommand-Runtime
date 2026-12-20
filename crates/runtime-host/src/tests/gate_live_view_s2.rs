// SPDX-License-Identifier: AGPL-3.0-only

// The console's live view, slice S2 (since 0.12.182; the coordinator's rulings of 12-20;
// contracts/live-view.md), on a real host with a fake device and the Runtime's manual clock, the
// console's side read through the surface crate's reader:
// - s2_g1: a view opened, then a task run: the surface holds the run's frames, their numbers
//   growing, the device's size, the picture's and the alias of the session that took them.
// - s2_g2: the same task run on two hosts, one with a view open and one without: the run's records
//   are the same, record by record, and the device took the same frames and inputs.
// - s2_g3: the connection that opened a view ends: the view ends `connection_closed`.
// - s2_g4: the manual clock past a view's lease ends it `expired`; renewed, it does not end.
// - s2_g5: views open up to `live_view.max_streams`; one more is refused.
// - s2_g6: a fenced application: `paused` `instance_fenced`.
// - s2_g7: the host's level where dispatch is deferred: `paused` `host_busy`, cap 0.
// - s2_g8: a close answers the view's two counts, as its surface holds them.
// - s2_g9: a request past a bound is still S0's `invalid_live_view_request`; an unknown view is
//   refused `live_view_unknown`.
// - s2_g10: another application's session on the same device takes a frame: it reaches the view.
// No test reads the wall clock or sleeps; the views' writers read the manual clock.

use super::*;
use actingcommand_contract::{
    EventOrigin, InstanceStuckRecovery, LiveViewEdge, LiveViewEnd, LiveViewFpsCapReason,
    LiveViewOpened, LiveViewPause, LiveViewRequest, LiveViewSource, LiveViewState,
    LiveViewStatusEntry, MAX_LIVE_VIEW_TTL_MS,
};
use actingcommand_live_view_surface::{
    EndWord, FrameRead, FrameSource, HeaderRead, HeaderSnapshot, LiveFrame, PauseWord, SurfaceName,
    SurfaceReader, ViewState as SurfaceState,
};
use serde_json::{Value, json};

const ALIAS: &str = "node.a";
/// Another application on the same device (s2_g10).
const OTHER: &str = "node.b";
const GROUP: &str = "device.one";
/// The envelope time of every request, the manual clock's start.
const SENT_AT: u64 = POLICY_NOW_UNIX_MS;
/// The frame the fake device's task geometry gives.
const FRAME: (u32, u32) = (16, 9);
/// How many reads of the surface a test tries while the writer is in the slot it reads.
const READ_TRIES: usize = 1_000;

/// A fake device whose capture backend the configuration names (`adb_screencap`), whose frames
/// are the task geometry's 16 × 9 and whose capture after an input shows the next page.
fn configured_state() -> Arc<FakeState> {
    let state = Arc::new(FakeState::default());
    *state.backends.lock().expect("fake backends") =
        Some(("adb_shell_input".to_owned(), "adb_screencap".to_owned()));
    state.physical_task_geometry.store(true, Ordering::Release);
    state
        .transition_capture_after_input
        .store(true, Ordering::Release);
    state
}

/// The application's stuck recovery off, so that a fence waits for a person and no ladder lifts
/// it meanwhile.
fn recovery_off(aliases: &[&str]) -> BTreeMap<String, InstanceStuckRecovery> {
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

/// A host of `ALIAS` alone on its device, on `clock`.
fn lone_host(
    root: &TempDir,
    clock: &Arc<ManualRuntimeClock>,
    state: Arc<FakeState>,
) -> RuntimeHost {
    RuntimeHost::start(
        config(root)
            .with_runtime_clock(clock.clone())
            .with_stuck_recovery(recovery_off(&[ALIAS])),
        Arc::new(FakeProvider::one(ALIAS, instance_id(), state)),
    )
    .expect("runtime host")
}

fn manual_clock() -> Arc<ManualRuntimeClock> {
    Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0))
}

fn connection(number: u64) -> ConnectionId {
    ConnectionId::new(number).expect("connection")
}

/// `operation` as the request of `connection`, with a client's envelope.
fn send(
    host: &RuntimeHost,
    ids: &IdentifierIssuer,
    connection: ConnectionId,
    operation: RuntimeOperation,
) -> RuntimeReceipt {
    let request = RuntimeRequest::new(
        ids.mint_request_id().expect("request id"),
        ids.mint_correlation_id().expect("correlation id"),
        None,
        EventActor::Cli,
        EventSource::Cli,
        SENT_AT,
        operation,
    )
    .expect("runtime request");
    host.process_request_for_test(&request, connection)
        .expect("the request is answered")
}

/// A view of `instance_alias`'s device of `request`, opened by `connection`.
fn open_of(
    host: &RuntimeHost,
    ids: &IdentifierIssuer,
    connection: ConnectionId,
    instance_alias: &str,
    request: LiveViewRequest,
) -> LiveViewOpened {
    let receipt = send(
        host,
        ids,
        connection,
        RuntimeOperation::OpenLiveView {
            instance_alias: instance_alias.to_owned(),
            request,
        },
    );
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    let Some(RuntimeResult::LiveViewOpened { opened }) = receipt.result() else {
        panic!("an opened view: {receipt:?}");
    };
    assert!(opened.is_well_formed(), "{opened:?}");
    (**opened).clone()
}

/// A scaled view of `ALIAS`'s device whose lease is the longest the contract allows.
fn open(host: &RuntimeHost, ids: &IdentifierIssuer, connection: ConnectionId) -> LiveViewOpened {
    open_of(
        host,
        ids,
        connection,
        ALIAS,
        LiveViewRequest {
            ttl_ms: MAX_LIVE_VIEW_TTL_MS,
            ..LiveViewRequest::default()
        },
    )
}

/// The view `view_id` as `LiveViewStatus` answers it.
fn status_of(
    host: &RuntimeHost,
    ids: &IdentifierIssuer,
    connection: ConnectionId,
    view_id: u64,
) -> LiveViewStatusEntry {
    let receipt = send(
        host,
        ids,
        connection,
        RuntimeOperation::LiveViewStatus {
            view_id: Some(view_id),
        },
    );
    let Some(RuntimeResult::LiveViewStatusRead { status }) = receipt.result() else {
        panic!("a status read: {receipt:?}");
    };
    assert!(status.is_well_formed(), "{status:?}");
    let [entry] = status.views.as_slice() else {
        panic!("one view: {status:?}");
    };
    entry.clone()
}

/// The console's reader of `opened`'s surface.
fn reader_of(opened: &LiveViewOpened) -> SurfaceReader {
    SurfaceReader::open(&SurfaceName::parse(&opened.surface.name).expect("a surface's name"))
        .expect("the console maps the surface")
}

/// The latest frame of `reader`, read again while the writer is in its slot.
fn latest_frame(reader: &SurfaceReader) -> LiveFrame {
    for _ in 0..READ_TRIES {
        match reader.read_latest().expect("a frame of layout v1") {
            FrameRead::Frame(frame) => return *frame,
            FrameRead::NoFrameYet => panic!("no frame was written"),
            FrameRead::NotRead(_) => {}
        }
    }
    panic!("the writer kept the slot");
}

/// The header of `reader`, read again while the writer changes its status.
fn header_of(reader: &SurfaceReader) -> HeaderSnapshot {
    for _ in 0..READ_TRIES {
        if let HeaderRead::Read(header) = reader.read_header().expect("a header of layout v1") {
            return header;
        }
    }
    panic!("the writer kept the status");
}

/// The neutral task run directly on `ALIAS` by `connection`, its package under `root`.
fn run_task(
    host: &RuntimeHost,
    ids: &IdentifierIssuer,
    root: &TempDir,
    connection: ConnectionId,
    name: &str,
) -> (RuntimeRequest, RuntimeReceipt) {
    let package = root.path().join(format!("{name}.zip"));
    fs::write(&package, neutral_contained_task_package(true)).expect("write the package");
    let request = RuntimeRequest::new(
        ids.mint_request_id().expect("request id"),
        ids.mint_correlation_id().expect("correlation id"),
        None,
        EventActor::Cli,
        EventSource::Cli,
        SENT_AT,
        RuntimeOperation::run_contained_task(
            ALIAS,
            ids.mint_holder_id().expect("holder"),
            ContainedTaskRequest::new(package.display().to_string()).expect("task request"),
        ),
    )
    .expect("runtime request");
    let receipt = host
        .process_request_for_test(&request, connection)
        .expect("the run is answered");
    (request, receipt)
}

/// The refusal of `receipt`: Denied with `code`.
fn assert_refused(receipt: &RuntimeReceipt, code: &str) {
    assert_eq!(
        (receipt.state(), receipt.outcome().code().as_str()),
        (RuntimeReceiptState::Denied, code),
        "{receipt:?}"
    );
    assert!(receipt.result().is_none(), "{receipt:?}");
}

#[test]
fn s2_g1_a_view_holds_the_runs_frames_numbered_up_with_their_size_and_session() {
    let root = TempDir::new().expect("tempdir");
    let clock = manual_clock();
    let host = lone_host(&root, &clock, configured_state());
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let console = connection(4_201);
    let opened = open(&host, &ids, console);
    assert_eq!(opened.source, LiveViewSource::Work);
    assert_eq!(opened.capture_backend, RuntimeCaptureBackend::AdbScreencap);
    assert_eq!(
        (opened.fps_cap, opened.fps_cap_reason),
        (60, LiveViewFpsCapReason::Requested)
    );
    assert_eq!(
        opened.expires_at_unix_ms,
        POLICY_NOW_UNIX_MS + MAX_LIVE_VIEW_TTL_MS
    );
    let reader = reader_of(&opened);
    assert_eq!(reader.view_id(), opened.view_id);

    run_task(&host, &ids, &root, console, "first");
    let first_status = status_of(&host, &ids, console, opened.view_id);
    assert!(first_status.frames_delivered >= 1, "{first_status:?}");
    let first = latest_frame(&reader);
    assert_eq!(first.frame_seq, first_status.frames_delivered);
    assert_eq!(first.meta.source, FrameSource::Work);
    assert_eq!(first.meta.session_alias.as_deref(), Some(ALIAS));
    assert_eq!(
        (first.meta.device.width(), first.meta.device.height()),
        FRAME
    );
    // A 16 × 9 frame within a 1280 edge: never scaled up.
    assert_eq!((first.meta.image.width(), first.meta.image.height()), FRAME);
    assert_eq!((first.meta.scale.num, first.meta.scale.den), (1, 1));
    assert_eq!(first.stride, FRAME.0 * 4);
    assert_eq!(
        first.pixels.len(),
        (FRAME.0 * FRAME.1 * 4) as usize,
        "RGBA8"
    );

    // Past the cap's interval the gate is open again; the next run's frames follow.
    clock.advance(1_000);
    let renewed = send(
        &host,
        &ids,
        console,
        RuntimeOperation::RenewLiveView {
            view_id: opened.view_id,
        },
    );
    assert_eq!(
        renewed.state(),
        RuntimeReceiptState::Completed,
        "{renewed:?}"
    );
    run_task(&host, &ids, &root, console, "second");
    let second_status = status_of(&host, &ids, console, opened.view_id);
    let second = latest_frame(&reader);
    assert!(second.frame_seq > first.frame_seq, "{second:?} {first:?}");
    assert_eq!(second.frame_seq, second_status.frames_delivered);
    assert_eq!(second.meta.session_alias.as_deref(), Some(ALIAS));
    assert_eq!(
        (second.meta.device.width(), second.meta.device.height()),
        FRAME
    );
    host.close().expect("close host");
}

/// The records of one run of the neutral task on a fresh host, with a view open or without, and
/// what the fake device took: its captures and its inputs.
type RunTrace = (
    Vec<(EventType, EventSeverity, Sensitivity, EventOrigin)>,
    RuntimeReceiptState,
    usize,
    Vec<InputAction>,
);

fn traced_run(with_view: bool) -> RunTrace {
    let root = TempDir::new().expect("tempdir");
    let clock = manual_clock();
    let state = configured_state();
    let host = lone_host(&root, &clock, Arc::clone(&state));
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let console = connection(4_202);
    let view = with_view.then(|| open(&host, &ids, console));
    let (request, receipt) = run_task(&host, &ids, &root, console, "traced");
    if let Some(view) = &view {
        let status = status_of(&host, &ids, console, view.view_id);
        assert!(
            status.frames_delivered >= 1,
            "the tap gave the view a frame"
        );
    }
    let records = host
        .query_persisted_events_for_test(EventQuery {
            request_id: Some(request.request_id()),
            ..EventQuery::default()
        })
        .expect("the run's records")
        .iter()
        .map(|event| {
            (
                event.event_type(),
                event.severity(),
                event.sensitivity(),
                event.origin().clone(),
            )
        })
        .collect::<Vec<_>>();
    assert!(!records.is_empty(), "the run recorded");
    host.close().expect("close host");
    (
        records,
        receipt.state(),
        state.capture_count.load(Ordering::Acquire),
        state.input_actions.lock().expect("fake inputs").clone(),
    )
}

#[test]
fn s2_g2_the_same_run_records_the_same_with_a_view_open_or_without() {
    let without = traced_run(false);
    let with = traced_run(true);
    assert_eq!(
        with.0.len(),
        without.0.len(),
        "{:?}\n{:?}",
        with.0,
        without.0
    );
    for (index, (seen, plain)) in with.0.iter().zip(&without.0).enumerate() {
        assert_eq!(seen, plain, "record {index}");
    }
    assert_eq!(with.1, without.1, "the run's answer");
    assert_eq!(with.2, without.2, "the view took no frame of its own");
    assert_eq!(with.3, without.3, "the same inputs");
}

#[test]
fn s2_g3_the_connection_that_opened_a_view_ends_and_the_view_ends_connection_closed() {
    let root = TempDir::new().expect("tempdir");
    let clock = manual_clock();
    let host = lone_host(&root, &clock, configured_state());
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let console = connection(4_203);
    let opened = open(&host, &ids, console);
    let reader = reader_of(&opened);
    host.end_connection_for_test(console)
        .expect("the connection ends");
    assert_eq!(
        header_of(&reader).status.state,
        SurfaceState::Ended {
            end: EndWord::ConnectionClosed
        }
    );
    // Gone with its connection: another connection no longer finds it.
    let asked = send(
        &host,
        &ids,
        connection(4_213),
        RuntimeOperation::LiveViewStatus {
            view_id: Some(opened.view_id),
        },
    );
    assert_refused(&asked, "live_view_unknown");
    host.close().expect("close host");
}

#[test]
fn s2_g4_past_its_lease_a_view_ends_expired_and_a_renewal_keeps_it() {
    let root = TempDir::new().expect("tempdir");
    let clock = manual_clock();
    let host = lone_host(&root, &clock, configured_state());
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let console = connection(4_204);
    let lease = LiveViewRequest {
        ttl_ms: 2_000,
        ..LiveViewRequest::default()
    };
    let kept = open_of(&host, &ids, console, ALIAS, lease);
    let lapsing = open_of(&host, &ids, console, ALIAS, lease);
    let lapsing_reader = reader_of(&lapsing);

    clock.advance(1_500);
    let renewed = send(
        &host,
        &ids,
        console,
        RuntimeOperation::RenewLiveView {
            view_id: kept.view_id,
        },
    );
    let Some(RuntimeResult::LiveViewRenewed { renewed }) = renewed.result() else {
        panic!("a renewal: {renewed:?}");
    };
    assert_eq!(
        renewed.expires_at_unix_ms,
        POLICY_NOW_UNIX_MS + 1_500 + 2_000
    );

    // 3 000 ms after the open: the renewed view lives, the other one's lease ran out.
    clock.advance(1_500);
    let living = status_of(&host, &ids, console, kept.view_id);
    assert_eq!(living.state, LiveViewState::Paused, "{living:?}");
    assert_eq!(living.end, None);
    let lapsed = status_of(&host, &ids, console, lapsing.view_id);
    assert_eq!(
        (lapsed.state, lapsed.end),
        (LiveViewState::Ended, Some(LiveViewEnd::Expired))
    );
    assert_eq!(
        header_of(&lapsing_reader).status.state,
        SurfaceState::Ended {
            end: EndWord::Expired
        }
    );
    // An ended view takes no renewal.
    let late = send(
        &host,
        &ids,
        console,
        RuntimeOperation::RenewLiveView {
            view_id: lapsing.view_id,
        },
    );
    assert_refused(&late, "live_view_unknown");

    // Past its renewed lease the first one ends too.
    clock.advance(600);
    let ended = status_of(&host, &ids, console, kept.view_id);
    assert_eq!(ended.end, Some(LiveViewEnd::Expired), "{ended:?}");
    host.close().expect("close host");
}

#[test]
fn s2_g5_views_open_up_to_the_configured_limit_and_one_more_is_refused() {
    let root = TempDir::new().expect("tempdir");
    let clock = manual_clock();
    let host = lone_host(&root, &clock, configured_state());
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    // `live_view.max_streams`, the defaults file's 2: from two connections, one device.
    let first = open(&host, &ids, connection(4_205));
    open(&host, &ids, connection(4_215));
    let refused = send(
        &host,
        &ids,
        connection(4_225),
        RuntimeOperation::OpenLiveView {
            instance_alias: ALIAS.to_owned(),
            request: LiveViewRequest::default(),
        },
    );
    assert_refused(&refused, "live_view_streams_exhausted");
    assert_eq!(refused.outcome().value("limit_count"), Some(&json!(2)));
    // One closed, one opens again.
    let closed = send(
        &host,
        &ids,
        connection(4_205),
        RuntimeOperation::CloseLiveView {
            view_id: first.view_id,
        },
    );
    assert_eq!(closed.state(), RuntimeReceiptState::Completed, "{closed:?}");
    open(&host, &ids, connection(4_225));
    host.close().expect("close host");
}

#[test]
fn s2_g6_a_fenced_application_pauses_its_devices_view_instance_fenced() {
    let root = TempDir::new().expect("tempdir");
    let clock = manual_clock();
    let host = lone_host(&root, &clock, configured_state());
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let console = connection(4_206);
    let opened = open(&host, &ids, console);
    let reader = reader_of(&opened);
    host.fence_instance_awaiting_person_for_test(
        ALIAS,
        actingcommand_contract::codes::SharedCode::CaptureBackendOperationFailed.code(),
    )
    .expect("the application is fenced");
    let fenced = status_of(&host, &ids, console, opened.view_id);
    assert_eq!(
        (fenced.state, fenced.pause),
        (LiveViewState::Paused, Some(LiveViewPause::InstanceFenced)),
        "{fenced:?}"
    );
    assert_eq!(
        header_of(&reader).status.state,
        SurfaceState::Paused {
            pause: PauseWord::InstanceFenced,
            until_unix_ms: None
        }
    );
    host.close().expect("close host");
}

#[test]
fn s2_g7_at_the_level_that_defers_dispatch_a_view_pauses_host_busy() {
    let root = TempDir::new().expect("tempdir");
    let clock = manual_clock();
    let host = lone_host(&root, &clock, configured_state());
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let console = connection(4_207);
    let opened = open(&host, &ids, console);
    let reader = reader_of(&opened);
    // Host responsiveness samples of 4 000 basis points, two a level, until the whole host's
    // directive defers dispatch (Suspended or higher).
    let spacing = 2_000;
    let samples = 12;
    for index in 0..samples {
        host.observe_performance_control_for_test(crate::PerformanceControlObservation {
            observed_at_unix_ms: POLICY_NOW_UNIX_MS - (samples - 1 - index) * spacing,
            host_responsiveness_basis_points: Some(4_000),
            third_party_pressure_basis_points: None,
            foreground_fullscreen: false,
        })
        .expect("a host responsiveness sample");
        if host
            .performance_control_directive(ALIAS)
            .expect("the directive")
            .suspend_requested
        {
            break;
        }
    }
    let directive = host
        .performance_control_directive(ALIAS)
        .expect("the directive");
    assert!(directive.suspend_requested, "{directive:?}");
    let busy = status_of(&host, &ids, console, opened.view_id);
    assert_eq!(
        (busy.state, busy.pause),
        (LiveViewState::Paused, Some(LiveViewPause::HostBusy)),
        "{busy:?}"
    );
    assert_eq!(
        (busy.fps_cap, busy.fps_cap_reason),
        (0, LiveViewFpsCapReason::PerformanceLevel)
    );
    let header = header_of(&reader);
    assert_eq!(
        header.status.state,
        SurfaceState::Paused {
            pause: PauseWord::HostBusy,
            until_unix_ms: None
        }
    );
    assert_eq!(header.status.level, directive.level);
    host.close().expect("close host");
}

#[test]
fn s2_g8_a_close_answers_the_views_two_counts_as_its_surface_holds_them() {
    let root = TempDir::new().expect("tempdir");
    let clock = manual_clock();
    let host = lone_host(&root, &clock, configured_state());
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let console = connection(4_208);
    let opened = open(&host, &ids, console);
    let reader = reader_of(&opened);
    run_task(&host, &ids, &root, console, "counted");
    let receipt = send(
        &host,
        &ids,
        console,
        RuntimeOperation::CloseLiveView {
            view_id: opened.view_id,
        },
    );
    let Some(RuntimeResult::LiveViewClosed { closed }) = receipt.result() else {
        panic!("a close: {receipt:?}");
    };
    assert_eq!(closed.view_id, opened.view_id);
    assert!(closed.frames_delivered >= 1, "{closed:?}");
    let header = header_of(&reader);
    assert_eq!(
        header.status.state,
        SurfaceState::Ended {
            end: EndWord::Closed
        }
    );
    assert_eq!(
        (header.frames_delivered, header.frames_dropped),
        (closed.frames_delivered, closed.frames_dropped)
    );
    assert_eq!(
        latest_frame(&reader).frame_seq,
        closed.frames_delivered,
        "every frame counted was written"
    );
    // The closed view is told to its connection as ended, and closed only once.
    let told = status_of(&host, &ids, console, opened.view_id);
    assert_eq!(
        (told.end, told.frames_delivered, told.frames_dropped),
        (
            Some(LiveViewEnd::Closed),
            closed.frames_delivered,
            closed.frames_dropped
        )
    );
    let again = send(
        &host,
        &ids,
        console,
        RuntimeOperation::CloseLiveView {
            view_id: opened.view_id,
        },
    );
    assert_refused(&again, "live_view_unknown");
    host.close().expect("close host");
}

#[test]
fn s2_g9_a_request_past_a_bound_and_an_unknown_view_are_refused() {
    let root = TempDir::new().expect("tempdir");
    let clock = manual_clock();
    let host = lone_host(&root, &clock, configured_state());
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let console = connection(4_209);
    // S0's refusal stays: a rate past 60, sent as a client that skipped its own check.
    let valid = RuntimeRequest::new(
        ids.mint_request_id().expect("request id"),
        ids.mint_correlation_id().expect("correlation id"),
        None,
        EventActor::Cli,
        EventSource::Cli,
        SENT_AT,
        RuntimeOperation::OpenLiveView {
            instance_alias: ALIAS.to_owned(),
            request: LiveViewRequest {
                edge: LiveViewEdge::Scaled { max_edge: 640 },
                ..LiveViewRequest::default()
            },
        },
    )
    .expect("runtime request");
    let mut wire = serde_json::to_value(valid).expect("request JSON");
    wire["operation"]["request"]["max_fps"] = json!(61);
    let past = serde_json::from_value::<RuntimeRequest>(wire).expect("the frame decodes");
    let refused = host
        .process_request_for_test(&past, console)
        .expect("the request is answered");
    assert_refused(&refused, "invalid_live_view_request");
    assert!(
        host.query_persisted_events_for_test(EventQuery {
            request_id: Some(past.request_id()),
            ..EventQuery::default()
        })
        .expect("records")
        .is_empty(),
        "nothing is recorded"
    );
    // A view no one opened: each request that names one is refused.
    for operation in [
        RuntimeOperation::RenewLiveView { view_id: 99 },
        RuntimeOperation::CloseLiveView { view_id: 99 },
        RuntimeOperation::LiveViewStatus { view_id: Some(99) },
    ] {
        let unknown = send(&host, &ids, console, operation);
        assert_refused(&unknown, "live_view_unknown");
    }
    // Without a view id, a connection that opened none reads none.
    let none = send(
        &host,
        &ids,
        console,
        RuntimeOperation::LiveViewStatus { view_id: None },
    );
    let Some(RuntimeResult::LiveViewStatusRead { status }) = none.result() else {
        panic!("a status read: {none:?}");
    };
    assert!(status.views.is_empty(), "{status:?}");
    host.close().expect("close host");
}

#[test]
fn s2_g10_a_frame_another_applications_session_on_the_device_takes_reaches_the_view() {
    let root = TempDir::new().expect("tempdir");
    let clock = manual_clock();
    let (a, b) = (instance_id(), instance_id());
    let device = a.min(b);
    let host = RuntimeHost::start(
        config(&root)
            .with_runtime_clock(clock.clone())
            .with_stuck_recovery(recovery_off(&[ALIAS, OTHER]))
            .with_device_keys(BTreeMap::from([(a, device), (b, device)]))
            .with_device_group_names(BTreeMap::from([
                (ALIAS.to_owned(), GROUP.to_owned()),
                (OTHER.to_owned(), GROUP.to_owned()),
            ])),
        Arc::new(FakeProvider::from_entries([
            (ALIAS.to_owned(), a, configured_state()),
            (OTHER.to_owned(), b, configured_state()),
        ])),
    )
    .expect("the device group's host");
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let console = connection(4_210);
    // The view names one application; the other one's session takes the frame.
    let opened = open(&host, &ids, console);
    let reader = reader_of(&opened);
    let observed = send(
        &host,
        &ids,
        connection(4_220),
        RuntimeOperation::ObserveReadonly {
            instance_alias: OTHER.to_owned(),
        },
    );
    assert_eq!(
        observed.state(),
        RuntimeReceiptState::Completed,
        "{observed:?}"
    );
    let status = status_of(&host, &ids, console, opened.view_id);
    assert_eq!(status.instance_alias, ALIAS);
    assert!(status.frames_delivered >= 1, "{status:?}");
    let frame = latest_frame(&reader);
    assert_eq!(frame.meta.session_alias.as_deref(), Some(OTHER));
    assert_eq!(
        (frame.meta.device.width(), frame.meta.device.height()),
        FRAME
    );
    // No pause for a device another application holds: the view is the device's.
    assert_ne!(status.pause, Some(LiveViewPause::InstanceFenced));
    let value = serde_json::to_value(&status).expect("status JSON");
    assert_eq!(value["instance_alias"], Value::from(ALIAS));
    host.close().expect("close host");
}
