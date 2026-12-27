// SPDX-License-Identifier: AGPL-3.0-only

// The console's live view, slice S5 (since 0.12.193; `ledger` 20; the coordinator's rulings of
// 12-20, questions 4 and 5; contracts/live-view.md, "The two records of a view"), on a real host
// with a fake device: the ledger read once the host is closed, when every end is handed over.
// - s5_h1: a view closed, one whose lease ran out, one whose connection ended, one a frame outgrew,
//   one open as the Runtime stops: each has its open and then its end, with the end's word, under
//   the links of its own open and with its channel; and so has a view the hub itself ends
//   `internal_failure` or `stream_failed`, which no test brings about from outside (no slice uses
//   the second yet). `instance_removed` is gate_live_view_s6's s6_h17.
// - s5_h2: the end's two counts are those its close answered, the frames on its surface; the counts
//   of frames taken for an idle view, which no Runtime takes yet, are absent.
// - s5_h3: an open that is refused records nothing.
// - s5_h4: the ledger's writer held in a read, so that it answers nothing, and another thread's
//   ordinary append waiting for it with the fact write gate in hand (the shape in which production
//   stopped on 12-27): a view is opened, renewed, read and closed meanwhile, each request answered;
//   nothing latches, and both records are there once the writer goes on.
// - s5_h5: a Runtime that ended before it recorded a view's end: the ledger keeps the open alone,
//   and the next start writes nothing for it, neither an end nor a close of its scope.
// - s5_h6: any number of views opened and closed in one epoch: the next start writes no
//   `prior_epoch_scope_closed` for their scopes, for 1 view and for 20 alike (#411 P51's case for
//   views; 20 are more than one page of a start's scopes).
// - s5_h7: a scope that holds one record besides a view's two, between them or after them: the next
//   start closes it, once, as it closes any other, and only a view's own records keep a scope out.
// That a host without a view records nothing of one, and one with a view these two records and
// nothing else, is gate_live_view_s2's s2_g2, s3_h2 and s6_h8. No test sleeps; the manual clock
// moves where a time must pass, and s5_h4's waits only bound a broken run.

use super::gate_live_view_s2::{
    ALIAS, FRAME, assert_refused, configured_state, connection, latest_frame, lone_host,
    longest_lease, manual_clock, observe, of_a_view, open_of, reader_of, recovery_off, request_of,
    run_task, send, status_of,
};
use super::gate_live_view_s3::{FakeStream, INTERVAL_AT_60};
use super::instance_workers::closed_ledger_events;
use super::*;
use actingcommand_contract::{
    AuditInput, CommandPayload, CommandPayloadDraft, EventAction, EventLinksDraft, LiveViewEdge,
    LiveViewEnd, LiveViewEndedPayload, LiveViewOpened, LiveViewRequest, MAX_LIVE_VIEW_TTL_MS,
    OwnerEpoch, PriorEpochCloseFact, PriorEpochScopeClose, RequestId, RuntimeChannel,
    RuntimePayload,
};
use actingcommand_ledger::WriterReadHoldGate;

/// How long s5_h4 waits for what must come; it only ends a broken run.
const GATE_WAIT: Duration = Duration::from_secs(30);
/// s5_h4: how long a caller of the ledger's writer waits for its reply, well past [`GATE_WAIT`].
const REPLY_TIMEOUT: Duration = Duration::from_secs(600);

/// The view a view's record names.
fn view_of(event: &PersistedEvent) -> Option<u64> {
    match event.payload() {
        EventPayload::Command(CommandPayload::Received(opened)) => opened.view_id(),
        EventPayload::Runtime(RuntimePayload::LiveViewEnded(ended)) => Some(ended.view_id()),
        _ => None,
    }
}

/// How the view `view_id` ended, by `events`, a whole ledger: it has two records and no third, its
/// open and then its end, both under the links of the request that opened it and with the channel
/// that request came on (a client's envelope here).
pub(super) fn opened_then_ended(events: &[PersistedEvent], view_id: u64) -> &LiveViewEndedPayload {
    let records = events
        .iter()
        .filter(|event| of_a_view(event) && view_of(event) == Some(view_id))
        .collect::<Vec<_>>();
    let [first, second] = records.as_slice() else {
        panic!("the view {view_id} has two records: {records:?}");
    };
    let EventPayload::Command(CommandPayload::Received(opened)) = first.payload() else {
        panic!("the first is its open: {first:?}");
    };
    let EventPayload::Runtime(RuntimePayload::LiveViewEnded(ended)) = second.payload() else {
        panic!("the second is its end: {second:?}");
    };
    assert_eq!(first.links(), second.links(), "the view {view_id}");
    assert!(
        first.links().request_id().is_some()
            && first.links().correlation_id().is_some()
            && first.links().instance_id().is_some(),
        "{:?}",
        first.links()
    );
    assert_eq!(
        (opened.channel(), opened.via()),
        (Some(RuntimeChannel::Cli), None)
    );
    assert_eq!(
        (ended.channel(), ended.via()),
        (Some(RuntimeChannel::Cli), None)
    );
    ended
}

fn close(host: &RuntimeHost, ids: &IdentifierIssuer, console: ConnectionId, view_id: u64) {
    let closed = send(
        host,
        ids,
        console,
        RuntimeOperation::CloseLiveView { view_id },
    );
    assert_eq!(closed.state(), RuntimeReceiptState::Completed, "{closed:?}");
}

/// The links of a record of `request` about the application `instance`, as a view's two records
/// carry those of its open.
fn links_of(request: &RuntimeRequest, instance: InstanceId) -> EventLinksDraft {
    request
        .validate()
        .expect("a valid request")
        .event_links(Some(instance), None, None)
}

/// A record that is no view's, under `links`, by the host's own append: it holds the fact write
/// gate until the ledger's writer answered, as every record the host waits for.
fn append_another(host: &RuntimeHost, links: EventLinksDraft) -> RuntimeHostResult<PersistedEvent> {
    host.append_pipeline_event_for_test(
        EventSource::Runtime,
        OriginModule::Runtime,
        links,
        CommandPayloadDraft::received(EventAction::RuntimeReadonlyObserve, AuditInput::new()),
    )
}

/// A host of `ALIAS` on `root`, which a later one may follow with the same application.
fn started_again(root: &TempDir, instance: InstanceId) -> RuntimeHost {
    RuntimeHost::start(
        config(root).with_stuck_recovery(recovery_off(&[ALIAS])),
        Arc::new(FakeProvider::one(ALIAS, instance, configured_state())),
    )
    .expect("runtime host")
}

/// `host` closed, then a start on its `root` and its close: the whole ledger after both.
fn after_a_restart(host: RuntimeHost, root: &TempDir, instance: InstanceId) -> Vec<PersistedEvent> {
    host.close().expect("close host");
    let host = started_again(root, instance);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the restarted host");
    closed_ledger_events(root.path())
}

/// The requests of the views `events` holds a record of.
fn requests_of_views(events: &[PersistedEvent]) -> BTreeSet<RequestId> {
    events
        .iter()
        .filter(|event| of_a_view(event))
        .filter_map(|event| event.links().request_id().copied())
        .collect()
}

/// The requests among `requests` whose scopes in the epoch of `owner` a later start closed, one
/// for each close, in order.
fn closed_scopes(
    events: &[PersistedEvent],
    owner: OwnerEpoch,
    requests: &BTreeSet<RequestId>,
) -> Vec<RequestId> {
    let mut closed = events
        .iter()
        .filter_map(scope_close)
        .filter(|close| close.subject.owner == owner)
        .filter_map(|close| close.subject.request)
        .filter(|request| requests.contains(request))
        .collect::<Vec<_>>();
    closed.sort();
    closed
}

/// The close of an earlier epoch's scope `event` records, when it is one.
fn scope_close(event: &PersistedEvent) -> Option<&PriorEpochScopeClose> {
    let EventPayload::Runtime(RuntimePayload::LifecycleObserved(payload)) = event.payload() else {
        return None;
    };
    match payload.prior_epoch_close() {
        Some(PriorEpochCloseFact::ScopeClosed(close)) => Some(close),
        _ => None,
    }
}

#[test]
fn s5_h1_each_way_a_view_ends_is_recorded_once_after_its_open_with_its_word() {
    let root = TempDir::new().expect("tempdir");
    let clock = manual_clock();
    let state = configured_state();
    let stream = FakeStream::handed_by(&state, FRAME, 5);
    let host = lone_host(&root, &clock, Arc::clone(&state));
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let console = connection(4_501);
    // The session hands its stream, which an original view is sized by.
    observe(&host, &ids, console, ALIAS);
    let open = |connection: ConnectionId, request: LiveViewRequest| -> LiveViewOpened {
        open_of(&host, &ids, connection, ALIAS, request)
    };
    let mut ended = Vec::new();

    let closed = open(console, longest_lease());
    close(&host, &ids, console, closed.view_id);
    ended.push((closed.view_id, LiveViewEnd::Closed));

    let lapsed = open(
        console,
        LiveViewRequest {
            ttl_ms: 2_000,
            ..LiveViewRequest::default()
        },
    );
    clock.advance(2_000);
    let status = status_of(&host, &ids, console, lapsed.view_id);
    assert_eq!(status.end, Some(LiveViewEnd::Expired), "{status:?}");
    ended.push((lapsed.view_id, LiveViewEnd::Expired));

    let leaving = connection(4_511);
    let left = open(leaving, longest_lease());
    host.end_connection_for_test(leaving)
        .expect("the connection ends");
    ended.push((left.view_id, LiveViewEnd::ConnectionClosed));

    let original = open(
        console,
        LiveViewRequest {
            edge: LiveViewEdge::Original {},
            ttl_ms: MAX_LIVE_VIEW_TTL_MS,
            ..LiveViewRequest::default()
        },
    );
    let status = status_of(&host, &ids, console, original.view_id);
    assert_eq!((status.end, status.frames_delivered), (None, 1));
    stream.publish((FRAME.0 * 8, FRAME.1 * 8), 6);
    clock.advance(INTERVAL_AT_60);
    let status = status_of(&host, &ids, console, original.view_id);
    assert_eq!(status.end, Some(LiveViewEnd::GeometryOutgrew), "{status:?}");
    ended.push((original.view_id, LiveViewEnd::GeometryOutgrew));

    for end in [LiveViewEnd::InternalFailure, LiveViewEnd::StreamFailed] {
        let failing = open(console, longest_lease());
        host.end_live_view_for_test(failing.view_id, end)
            .expect("the hub ends the view");
        ended.push((failing.view_id, end));
    }

    let last = open(console, longest_lease());
    ended.push((last.view_id, LiveViewEnd::RuntimeStopping));
    host.close().expect("close host");

    let events = closed_ledger_events(root.path());
    for (view_id, end) in &ended {
        assert_eq!(opened_then_ended(&events, *view_id).end(), *end);
    }
    let requests = requests_of_views(&events);
    assert_eq!(requests.len(), ended.len(), "each view under its own open");
    let of_views = events.iter().filter(|event| of_a_view(event)).count();
    assert_eq!(of_views, 2 * ended.len());
}

#[test]
fn s5_h2_an_end_carries_the_counts_its_close_answered_and_none_without_a_source() {
    let root = TempDir::new().expect("tempdir");
    let clock = manual_clock();
    let host = lone_host(&root, &clock, configured_state());
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let console = connection(4_502);
    observe(&host, &ids, console, ALIAS);
    let opened = open_of(&host, &ids, console, ALIAS, longest_lease());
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
    assert!(closed.frames_delivered >= 1, "{closed:?}");
    assert_eq!(latest_frame(&reader).frame_seq, closed.frames_delivered);
    host.close().expect("close host");

    let events = closed_ledger_events(root.path());
    let ended = opened_then_ended(&events, opened.view_id);
    assert_eq!(ended.end(), LiveViewEnd::Closed);
    assert_eq!(
        (ended.frames_delivered(), ended.frames_dropped()),
        (closed.frames_delivered, closed.frames_dropped)
    );
    assert_eq!(
        (ended.idle_captures(), ended.captures_failed()),
        (None, None)
    );
}

#[test]
fn s5_h3_an_open_that_is_refused_records_nothing() {
    let root = TempDir::new().expect("tempdir");
    let clock = manual_clock();
    let host = lone_host(&root, &clock, configured_state());
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let console = connection(4_503);
    // `live_view.max_streams`, the defaults file's 2.
    let views = [(); 2].map(|()| open_of(&host, &ids, console, ALIAS, longest_lease()));
    let request = request_of(
        &ids,
        RuntimeOperation::OpenLiveView {
            instance_alias: ALIAS.to_owned(),
            request: longest_lease(),
        },
    );
    let refused = host
        .process_request_for_test(&request, console)
        .expect("the request is answered");
    assert_refused(&refused, "live_view_streams_exhausted");
    host.close().expect("close host");

    let events = closed_ledger_events(root.path());
    assert!(
        events
            .iter()
            .all(|event| event.links().request_id() != Some(&request.request_id())),
        "no record names the refused open"
    );
    for view in &views {
        let ended = opened_then_ended(&events, view.view_id);
        assert_eq!(ended.end(), LiveViewEnd::RuntimeStopping);
    }
}

#[test]
fn s5_h4_a_ledger_that_answers_nothing_holds_up_no_view_and_stops_nothing() {
    let root = TempDir::new().expect("tempdir");
    let clock = manual_clock();
    let instance = instance_id();
    let host = RuntimeHost::start(
        config(&root)
            .with_runtime_clock(clock.clone())
            .with_stuck_recovery(recovery_off(&[ALIAS]))
            .with_frame_cleaner_held_for_test()
            .with_ledger_reply_timeout(REPLY_TIMEOUT),
        Arc::new(FakeProvider::one(ALIAS, instance, configured_state())),
    )
    .expect("runtime host");
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let console = connection(4_504);
    let other = links_of(&request_of(&ids, RuntimeOperation::status()), instance);
    let hold = WriterReadHoldGate::arm(root.path()).expect("read hold");
    let gate_held = || {
        host.fact_write_gate_held_for_test()
            .expect("the fact write gate")
    };
    let (answered, waited) = thread::scope(|scope| {
        let (host, ids) = (&host, &ids);
        let read = scope.spawn(move || host.query_persisted_events_for_test(EventQuery::default()));
        assert!(hold.wait_held(GATE_WAIT), "the writer is in a read");
        // Another thread's ordinary append takes the fact write gate and waits for the held writer.
        let append = scope.spawn(move || append_another(host, other));
        let limit = Instant::now() + GATE_WAIT;
        while !gate_held() {
            assert!(Instant::now() < limit, "the append takes the gate");
            thread::yield_now();
        }
        let (tell, told) = mpsc::channel();
        scope.spawn(move || {
            let opened = open_of(host, ids, console, ALIAS, longest_lease());
            let view_id = opened.view_id;
            let renew = RuntimeOperation::RenewLiveView { view_id };
            let renewed = send(host, ids, console, renew);
            let status = status_of(host, ids, console, view_id);
            close(host, ids, console, view_id);
            let _ = tell.send((view_id, renewed, status));
        });
        // The four requests are answered while the writer and the gate are held; one that waited
        // for a record, or took the gate, would be answered only once the writer is let go.
        let answered = told.recv_timeout(GATE_WAIT);
        let waited = gate_held() && !append.is_finished();
        hold.release();
        let _read = read.join().expect("the read's thread");
        append
            .join()
            .expect("the append's thread")
            .expect("the append is answered once the writer goes on");
        (answered, waited)
    });
    let (view_id, renewed, status) =
        answered.expect("the four requests are answered while the ledger's writer is held");
    assert!(waited, "the append held the gate until the writer went on");
    assert_eq!(
        (renewed.state(), renewed.outcome().code().as_str()),
        (
            RuntimeReceiptState::Completed,
            "request_renew_live_view_completed"
        ),
        "{renewed:?}"
    );
    assert_eq!((status.view_id, status.end), (view_id, None), "{status:?}");
    assert!(host.fatal_error().expect("runtime health").is_none());
    assert!(!host.is_shutdown_requested().expect("shutdown flag"));
    host.close().expect("close host");

    let events = closed_ledger_events(root.path());
    let ended = opened_then_ended(&events, view_id);
    assert_eq!(ended.end(), LiveViewEnd::Closed);
}

#[test]
fn s5_h5_a_view_whose_runtime_ended_first_keeps_its_open_alone_and_no_start_adds_to_it() {
    let root = TempDir::new().expect("tempdir");
    let instance = instance_id();
    let host = started_again(&root, instance);
    let epoch = host.runtime_info().owner_epoch();
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    host.lose_live_view_ends_for_test()
        .expect("the ends are lost");
    let opened = open_of(&host, &ids, connection(4_505), ALIAS, longest_lease());

    let events = after_a_restart(host, &root, instance);
    let records = events
        .iter()
        .filter(|event| of_a_view(event))
        .collect::<Vec<_>>();
    let [open] = records.as_slice() else {
        panic!("the open alone, no end made up for it: {records:?}");
    };
    assert_eq!(view_of(open), Some(opened.view_id));
    let request = requests_of_views(&events);
    assert_eq!(request.len(), 1, "the open names its request: {open:?}");
    let closed = closed_scopes(&events, epoch, &request);
    assert!(
        closed.is_empty(),
        "the scope of an open alone is not closed"
    );
    let of_request = events
        .iter()
        .filter(|event| event.links().request_id() == open.links().request_id())
        .count();
    assert_eq!(of_request, 1, "no later record names the open's request");
}

/// The scopes of views the start after an epoch of `count` views, each opened and closed, closed.
fn closes_after_views(count: usize) -> usize {
    let root = TempDir::new().expect("tempdir");
    let instance = instance_id();
    let host = started_again(&root, instance);
    let epoch = host.runtime_info().owner_epoch();
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let console = connection(4_506);
    let views = (0..count)
        .map(|_| {
            let opened = open_of(&host, &ids, console, ALIAS, longest_lease());
            close(&host, &ids, console, opened.view_id);
            opened.view_id
        })
        .collect::<Vec<_>>();

    let events = after_a_restart(host, &root, instance);
    for view_id in &views {
        let ended = opened_then_ended(&events, *view_id);
        assert_eq!(ended.end(), LiveViewEnd::Closed);
    }
    let requests = requests_of_views(&events);
    assert_eq!(requests.len(), count, "each view under its own open");
    closed_scopes(&events, epoch, &requests).len()
}

#[test]
fn s5_h6_the_next_start_closes_no_scope_of_any_number_of_views() {
    for count in [1, 20] {
        assert_eq!(
            closes_after_views(count),
            0,
            "the next start closed scopes of views after {count} of them"
        );
    }
}

#[test]
fn s5_h7_a_views_scope_with_one_record_that_is_no_views_is_closed_as_any_other() {
    let root = TempDir::new().expect("tempdir");
    let instance = instance_id();
    let host = started_again(&root, instance);
    let epoch = host.runtime_info().owner_epoch();
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let console = connection(4_507);
    let mut mixed = Vec::new();
    // Another record between the view's two, one after them, and none.
    for (between, after) in [(true, false), (false, true), (false, false)] {
        let request = request_of(
            &ids,
            RuntimeOperation::OpenLiveView {
                instance_alias: ALIAS.to_owned(),
                request: longest_lease(),
            },
        );
        let receipt = host
            .process_request_for_test(&request, console)
            .expect("the request is answered");
        let Some(RuntimeResult::LiveViewOpened { opened }) = receipt.result() else {
            panic!("an opened view: {receipt:?}");
        };
        if between {
            append_another(&host, links_of(&request, instance)).expect("a record between");
        }
        close(&host, &ids, console, opened.view_id);
        if after {
            append_another(&host, links_of(&request, instance)).expect("a record after");
        }
        if between || after {
            mixed.push(request.request_id());
        }
    }

    let events = after_a_restart(host, &root, instance);
    let requests = requests_of_views(&events);
    assert_eq!(requests.len(), 3, "each view under its own open");
    mixed.sort();
    assert_eq!(
        closed_scopes(&events, epoch, &requests),
        mixed,
        "the scopes that hold another record are closed once each, the view's alone is not"
    );
}
