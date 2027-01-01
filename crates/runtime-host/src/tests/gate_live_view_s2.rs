// SPDX-License-Identifier: AGPL-3.0-only

// The console's live view, slice S2 (since 0.12.182; the coordinator's rulings of 12-20, and of
// 12-20 on S2; contracts/live-view.md), on a real host with a fake device and the Runtime's manual
// clock, the console's side read through the surface crate's reader. Where a view must show a
// frame, an observation takes one of the device before the view opens, so that the open knows the
// device's size and makes the spare frames the session's worker copies into (the rulings on S2,
// items 1 and 5).
// - s2_g1: a view opened, then a task run: the surface holds the run's frames, their numbers
//   growing, the device's size, the picture's and the alias of the session that took them; the
//   answer names the backend the session uses.
// - s2_g2: the same task run on two hosts, one with a view open (opened, renewed, read and closed
//   around the run) and one without: the host without one holds no record of a view, the other the
//   view's own two and no third (since S5: its open and its end, both under the open's request;
//   none names the renew, the read or the close); those two left aside, each host's whole ledger,
//   every record's whole content with its ids, times, positions (a diagnostic artifact's size
//   counts without the digits of those it holds) and temporary root normalised, is the same record
//   by record; the device took the same frames and inputs (the rulings on S2, item 2).
// - s2_g3: the connection that opened a view ends: the view ends `connection_closed`.
// - s2_g4: the manual clock past a view's lease ends it `expired`; renewed, it does not end.
// - s2_g5: views open up to `live_view.max_streams`; one more is refused; a connection that did
//   not open a view neither renews nor closes it (item 8).
// - s2_g6: a fenced application: `paused` `instance_fenced`.
// - s2_g7: the host's level where dispatch is deferred: `paused` `host_busy`, cap 0.
// - s2_g8: a close answers the view's two counts, as its surface holds them.
// - s2_g9: a request past a bound is still S0's `invalid_live_view_request`; an unknown view is
//   refused `live_view_unknown`.
// - s2_g10: another application's session on the same device takes a frame: it reaches the view.
// No test reads the wall clock or sleeps; the views' writers read the manual clock. A view whose
// lease ran out may be ended by its writer's thread, so s2_g4 waits, within a bound, for the header
// to say so (`ended_header_of`). The writer's thread may also be in the middle of a serve it began
// before the test moved the clock, fenced the application or raised the host's level: s2_g1, s2_g6
// and s2_g7 wait, within the same bound, for its next one before they check (`writer_served`).
// The helpers marked `pub(super)` serve the S3, S5 and S6 gates too (`gate_live_view_s3`,
// `gate_live_view_s5`, `gate_live_view_s6`), so the gates open, read and compare views and ledgers
// the same way;
// `gate_unknown_screen_s2` compares two hosts' ledgers by the same normalisation
// (`normalised_ledger`).

use super::instance_workers::wait_until_or;
use super::*;
use actingcommand_contract::{
    EventAction, InstanceStuckRecovery, LiveViewEdge, LiveViewEnd, LiveViewFpsCapReason,
    LiveViewOpened, LiveViewPause, LiveViewRequest, LiveViewSource, LiveViewState,
    LiveViewStatusEntry, MAX_LIVE_VIEW_TTL_MS,
};
use actingcommand_live_view_surface::{
    EndWord, FrameRead, FrameSource, HeaderRead, HeaderSnapshot, LiveFrame, PauseWord, SurfaceName,
    SurfaceReader, ViewState as SurfaceState,
};
use serde_json::{Value, json};

pub(super) const ALIAS: &str = "node.a";
/// Another application on the same device (s2_g10).
const OTHER: &str = "node.b";
const GROUP: &str = "device.one";
/// The envelope time of every request, the manual clock's start.
const SENT_AT: u64 = POLICY_NOW_UNIX_MS;
/// The frame the fake device's task geometry gives.
pub(super) const FRAME: (u32, u32) = (16, 9);
/// How many reads of the surface a test tries while the writer is in the slot it reads.
const READ_TRIES: usize = 1_000;

/// A fake device whose capture backend the configuration names (`adb_screencap`), whose frames
/// are the task geometry's 16 × 9 and whose capture after an input shows the next page.
pub(super) fn configured_state() -> Arc<FakeState> {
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
pub(super) fn recovery_off(aliases: &[&str]) -> BTreeMap<String, InstanceStuckRecovery> {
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
pub(super) fn lone_host(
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

pub(super) fn manual_clock() -> Arc<ManualRuntimeClock> {
    Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0))
}

pub(super) fn connection(number: u64) -> ConnectionId {
    ConnectionId::new(number).expect("connection")
}

/// `operation` as a client's request, with its envelope.
pub(super) fn request_of(ids: &IdentifierIssuer, operation: RuntimeOperation) -> RuntimeRequest {
    RuntimeRequest::new(
        ids.mint_request_id().expect("request id"),
        ids.mint_correlation_id().expect("correlation id"),
        None,
        EventActor::Cli,
        EventSource::Cli,
        SENT_AT,
        operation,
    )
    .expect("runtime request")
}

/// `operation` as the request of `connection`, with a client's envelope.
pub(super) fn send(
    host: &RuntimeHost,
    ids: &IdentifierIssuer,
    connection: ConnectionId,
    operation: RuntimeOperation,
) -> RuntimeReceipt {
    host.process_request_for_test(&request_of(ids, operation), connection)
        .expect("the request is answered")
}

/// A read-only observation of `instance_alias` by `connection`: its session takes a frame of the
/// device.
pub(super) fn observe(
    host: &RuntimeHost,
    ids: &IdentifierIssuer,
    connection: ConnectionId,
    alias: &str,
) {
    let observed = send(
        host,
        ids,
        connection,
        RuntimeOperation::ObserveReadonly {
            instance_alias: alias.to_owned(),
        },
    );
    assert_eq!(
        observed.state(),
        RuntimeReceiptState::Completed,
        "{observed:?}"
    );
}

/// A view of `instance_alias`'s device of `request`, opened by `connection`.
pub(super) fn open_of(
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
        (receipt.state(), receipt.outcome().code().as_str()),
        (
            RuntimeReceiptState::Completed,
            "request_open_live_view_completed"
        ),
        "{receipt:?}"
    );
    let Some(RuntimeResult::LiveViewOpened { opened }) = receipt.result() else {
        panic!("an opened view: {receipt:?}");
    };
    assert!(opened.is_well_formed(), "{opened:?}");
    (**opened).clone()
}

/// The request of a scaled view of `ALIAS`'s device whose lease is the longest the contract
/// allows.
pub(super) fn longest_lease() -> LiveViewRequest {
    LiveViewRequest {
        ttl_ms: MAX_LIVE_VIEW_TTL_MS,
        ..LiveViewRequest::default()
    }
}

/// A scaled view of `ALIAS`'s device whose lease is the longest the contract allows.
fn open(host: &RuntimeHost, ids: &IdentifierIssuer, connection: ConnectionId) -> LiveViewOpened {
    open_of(host, ids, connection, ALIAS, longest_lease())
}

/// The view `view_id` as `LiveViewStatus` answers it.
pub(super) fn status_of(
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
pub(super) fn reader_of(opened: &LiveViewOpened) -> SurfaceReader {
    SurfaceReader::open(&SurfaceName::parse(&opened.surface.name).expect("a surface's name"))
        .expect("the console maps the surface")
}

/// The latest frame of `reader`, read again while the writer is in its slot.
pub(super) fn latest_frame(reader: &SurfaceReader) -> LiveFrame {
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
pub(super) fn header_of(reader: &SurfaceReader) -> HeaderSnapshot {
    for _ in 0..READ_TRIES {
        if let HeaderRead::Read(header) = reader.read_header().expect("a header of layout v1") {
            return header;
        }
    }
    panic!("the writer kept the status");
}

/// The header of `reader` once it says that its view ended, whatever the end. The hub marks a view
/// ended first, which `LiveViewStatus` answers from then on, and writes the header's `ended` after
/// it, so while the view's writer thread is the one that ends it a status may be a moment ahead of
/// the header. A wait that gives up says what the header held.
pub(super) fn ended_header_of(reader: &SurfaceReader) -> HeaderSnapshot {
    wait_until_or(
        "the surface's header to say that the view ended",
        || {
            let read = reader.read_header().expect("a header of layout v1");
            matches!(
                read,
                HeaderRead::Read(header)
                    if matches!(header.status.state, SurfaceState::Ended { .. })
            )
        },
        || format!("the header: {:?}", reader.read_header()),
    );
    header_of(reader)
}

/// Waits until the writer thread of the open view `view_id` began a serve after this call, so that
/// none it began before is still under way. A serve reads the clock first, then what the device is
/// doing and its stream, and changes the view last. So one that began before a test moved the
/// clock, or changed what the view shows, may end after the test's own request served the view and
/// undo it until the writer's next serve: the gate shut again on the old time, and the next frame
/// left out; the state, the stream and the tap of before. A test waits here between such a change
/// and what it checks of it.
pub(super) fn writer_served(clock: &ManualRuntimeClock, view_id: u64) {
    let before = clock.view_writer_samples(view_id);
    wait_until_or(
        "the view's writer to begin another serve",
        || clock.view_writer_samples(view_id) > before,
        || format!("the writer of the view {view_id} began {before} serves and no other"),
    );
}

/// The neutral task run directly on `ALIAS` by `connection`, its package under `root`.
pub(super) fn run_task(
    host: &RuntimeHost,
    ids: &IdentifierIssuer,
    root: &TempDir,
    connection: ConnectionId,
    name: &str,
) -> (RuntimeRequest, RuntimeReceipt) {
    let package = root.path().join(format!("{name}.zip"));
    fs::write(&package, neutral_contained_task_package(true)).expect("write the package");
    let request = request_of(
        ids,
        RuntimeOperation::run_contained_task(
            ALIAS,
            ids.mint_holder_id().expect("holder"),
            ContainedTaskRequest::new(package.display().to_string()).expect("task request"),
        ),
    );
    let receipt = host
        .process_request_for_test(&request, connection)
        .expect("the run is answered");
    (request, receipt)
}

/// Whether `receipt` answers a run whose task succeeded.
pub(super) fn succeeded(receipt: &RuntimeReceipt) -> bool {
    matches!(
        receipt.result(),
        Some(RuntimeResult::ContainedTaskCompleted {
            task_result: TaskOutcome::Success,
            ..
        })
    )
}

/// The refusal of `receipt`: Denied with `code`.
pub(super) fn assert_refused(receipt: &RuntimeReceipt, code: &str) {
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
    observe(&host, &ids, console, ALIAS);
    let opened = open(&host, &ids, console);
    assert_eq!(opened.source, LiveViewSource::Work);
    // The backend the session used for the observation's frame, as a run's record names it.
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
    writer_served(&clock, opened.view_id);
    let renewed = send(
        &host,
        &ids,
        console,
        RuntimeOperation::RenewLiveView {
            view_id: opened.view_id,
        },
    );
    assert_eq!(
        (renewed.state(), renewed.outcome().code().as_str()),
        (
            RuntimeReceiptState::Completed,
            "request_renew_live_view_completed"
        ),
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

// ---- s2_g2: two hosts, a view open on one of them.

/// Whether a member named `key` holds what two hosts doing the same work hold apart however alike
/// they are: an instant or a measurement on a real clock, or a ledger position.
fn measured_or_placed(key: &str) -> bool {
    key.ends_with("_unix_ms")
        || key.ends_with("_monotonic_ms")
        || key.ends_with("_us")
        || key.ends_with("_at")
        || key.ends_with("sequence")
        || matches!(
            key,
            "task_timing"
                | "package_load_ms"
                | "elapsed_ms"
                | "duration_ms"
                | "host_remaining_ms"
                | "returned_bytes"
                | "successful_returned_bytes"
                | "local_day"
                | "record_index"
                | "input_ledger_position"
                | "input_fact_revisions"
                | "seed"
        )
}

/// The members of the performance summary record whose value samples the machine, not the
/// Runtime's work (as `gate_ord1c` names them); replaced inside that record only.
const MACHINE_SAMPLES: [&str; 7] = [
    "context",
    "foreground",
    "owned_processes",
    "third_party_high_load",
    "ledger_commits",
    "capacity",
    "pacing",
];

/// The texts of `root`'s path a record may hold: as given, canonical, with forward slashes, and
/// its last component alone; the longest first.
fn root_texts(root: &TempDir) -> Vec<String> {
    let mut texts = vec![root.path().display().to_string()];
    if let Ok(canonical) = root.path().canonicalize() {
        texts.push(canonical.display().to_string());
    }
    let slashed = texts
        .iter()
        .map(|text| text.replace('\\', "/"))
        .collect::<Vec<_>>();
    texts.extend(slashed);
    if let Some(name) = root.path().file_name() {
        texts.push(name.to_string_lossy().into_owned());
    }
    texts.sort_by_key(|text| std::cmp::Reverse(text.len()));
    texts
}

/// One host's ledger normalised: each run of 32 or more lowercase hexadecimal digits (a minted
/// id, a digest) becomes the number of its first appearance in that ledger, so the same id or
/// digest reads the same throughout and two ledgers compare by how their ids link records; the
/// temporary root becomes `<root>`; a measured or placed member's value becomes `<measured>` when
/// it has one (an absent or null member stays as it is).
struct Normaliser {
    roots: Vec<String>,
    seen: BTreeMap<String, usize>,
}

impl Normaliser {
    fn identity(&mut self, run: &str) -> String {
        let next = self.seen.len();
        format!("<id{}>", self.seen.entry(run.to_owned()).or_insert(next))
    }

    fn text(&mut self, text: &str) -> String {
        let mut text = text.to_owned();
        for root in &self.roots {
            text = text.replace(root.as_str(), "<root>");
        }
        let mut written = String::with_capacity(text.len());
        let mut run = String::new();
        for character in text.chars() {
            if matches!(character, '0'..='9' | 'a'..='f') {
                run.push(character);
                continue;
            }
            self.flush(&mut written, &mut run);
            written.push(character);
        }
        self.flush(&mut written, &mut run);
        written
    }

    fn flush(&mut self, written: &mut String, run: &mut String) {
        if run.len() >= 32 {
            let identity = self.identity(run);
            written.push_str(&identity);
        } else {
            written.push_str(run);
        }
        run.clear();
    }

    fn value(&mut self, value: &mut Value, machine: &[&str]) {
        match value {
            Value::Object(members) => {
                for (key, member) in members.iter_mut() {
                    if (measured_or_placed(key) || machine.contains(&key.as_str()))
                        && !member.is_null()
                    {
                        *member = json!("<measured>");
                    } else {
                        self.value(member, machine);
                    }
                }
            }
            Value::Array(items) => {
                for item in items.iter_mut() {
                    self.value(item, machine);
                }
            }
            Value::String(text) => *text = json_shard(self.text(text)),
            Value::Null | Value::Bool(_) | Value::Number(_) => {}
        }
    }
}

/// The object key of a JSON artifact with its two-digit shard as `<shard>`: the shard comes from
/// the digest of the artifact's content, which holds this host's own ids, so it differs between two
/// hosts that wrote the same thing. A frame's shard, from its pixels, stays and is compared.
fn json_shard(text: String) -> String {
    const PREFIX: &str = "artifacts/";
    let Some(found) = text.find(PREFIX) else {
        return text;
    };
    let shard = found + PREFIX.len();
    let bytes = text.as_bytes();
    let hexadecimal = |index: usize| bytes.get(index).is_some_and(u8::is_ascii_hexdigit);
    if text.ends_with(".json")
        && hexadecimal(shard)
        && hexadecimal(shard + 1)
        && bytes.get(shard + 2) == Some(&b'/')
    {
        format!("{}<shard>{}", &text[..shard], &text[shard + 2..])
    } else {
        text
    }
}

/// The size of the diagnostic JSON artifact `artifact` under `root` without the digits of the ledger
/// positions it holds (`source_sequence`: a run's diagnostic names every artifact of the run by the
/// position of its record). One record more before the run, as a view's open is (S5), moves those
/// positions up, and the one that goes from 99 to 100 makes the file a byte longer with the run's
/// own content the same. Every other byte still counts.
fn size_without_positions(root: &TempDir, artifact: &ProjectedArtifactReference) -> usize {
    let content =
        read_projected_verified(root.path(), artifact).expect("a verified diagnostic artifact");
    let content = String::from_utf8(content).expect("a diagnostic JSON artifact");
    let digits = content
        .split(r#""source_sequence":"#)
        .skip(1)
        .map(|after| after.bytes().take_while(u8::is_ascii_digit).count())
        .sum::<usize>();
    content.len() - digits
}

/// Whether `event` is one of a view's two records (S5), its open or its end.
pub(super) fn of_a_view(event: &PersistedEvent) -> bool {
    event.payload().action() == EventAction::RuntimeLiveView
}

/// What one host did, the view open or not: every record of its whole ledger, whole and
/// normalised, but the view's own two and the frame cleaner's retention records, which it writes on
/// its own time; the run's answer and whether the task succeeded; the frames the device took and
/// its inputs; where the view's frames came from as it opened, when one was open.
pub(super) struct RunTrace {
    records: Vec<Value>,
    answer: RuntimeReceiptState,
    pub(super) succeeded: bool,
    captures: usize,
    inputs: Vec<InputAction>,
    pub(super) opened_source: Option<LiveViewSource>,
}

/// Every record of `host`'s whole ledger, whole and normalised ([`Normaliser`]), its temporary root
/// `root`, but a view's own two (S5; the caller looks at those) and the frame cleaner's retention
/// records, which it writes on its own time. Neither left aside moves what is compared: positions
/// are normalised, those in a diagnostic artifact by its size ([`size_without_positions`]).
pub(super) fn normalised_ledger(host: &RuntimeHost, root: &TempDir) -> Vec<Value> {
    let mut normaliser = Normaliser {
        roots: root_texts(root),
        seen: BTreeMap::new(),
    };
    let records = host
        .query_persisted_events_for_test(EventQuery::default())
        .expect("the whole ledger")
        .iter()
        .filter(|event| event.payload().artifact_retention().is_none() && !of_a_view(event))
        .map(|event| {
            let machine: &[&str] = if event.event_type() == EventType::PerformanceSummary {
                &MACHINE_SAMPLES
            } else {
                &[]
            };
            let mut record = serde_json::to_value(event).expect("a record encodes");
            for (index, artifact) in event.artifacts().iter().enumerate() {
                if artifact.kind() == ArtifactKind::DiagnosticJson {
                    record["artifacts"][index]["byte_count"] =
                        json!(size_without_positions(root, &artifact.project(true)));
                }
            }
            normaliser.value(&mut record, machine);
            record
        })
        .collect::<Vec<_>>();
    assert!(!records.is_empty(), "the host recorded");
    records
}

/// How a traced run's host starts: on its root and clock, with its fake device.
pub(super) type StartsHost<'a> =
    &'a dyn Fn(&TempDir, &Arc<ManualRuntimeClock>, Arc<FakeState>) -> RuntimeHost;
/// What a traced run does once its view, whose id it is given, is open and before the task runs.
pub(super) type OnceOpen<'a> =
    &'a dyn Fn(&RuntimeHost, &ManualRuntimeClock, &IdentifierIssuer, ConnectionId, u64);

/// The neutral task run once on a fresh host of the fake device `state` after an observation,
/// with a view open around it (opened before the run; renewed, read and closed after it) or
/// without. With the view, its open is named by the view's two records and by no other, and no
/// record names another of its requests; without one, no record is a view's.
pub(super) fn traced_run_on(state: Arc<FakeState>, with_view: bool) -> RunTrace {
    traced_run_in(
        state,
        with_view.then_some(|_| longest_lease()),
        &lone_host,
        &|_, _, _, _, _| {},
    )
}

/// [`traced_run_on`] on the host `starts` gives, `once_open` done between the open and the run.
pub(super) fn traced_run_in(
    state: Arc<FakeState>,
    view_request: Option<fn(&RuntimeHost) -> LiveViewRequest>,
    starts: StartsHost<'_>,
    once_open: OnceOpen<'_>,
) -> RunTrace {
    let root = TempDir::new().expect("tempdir");
    let clock = manual_clock();
    let host = starts(&root, &clock, Arc::clone(&state));
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let console = connection(4_202);
    observe(&host, &ids, console, ALIAS);
    let mut view_requests = Vec::new();
    let opened = view_request.map(|request_for| {
        let request = request_of(
            &ids,
            RuntimeOperation::OpenLiveView {
                instance_alias: ALIAS.to_owned(),
                request: request_for(&host),
            },
        );
        let receipt = host
            .process_request_for_test(&request, console)
            .expect("the open is answered");
        view_requests.push(request);
        let Some(RuntimeResult::LiveViewOpened { opened }) = receipt.result() else {
            panic!("an opened view: {receipt:?}");
        };
        (opened.view_id, opened.source)
    });
    if let Some((view_id, _)) = opened {
        once_open(&host, &clock, &ids, console, view_id);
    }
    let (_, receipt) = run_task(&host, &ids, &root, console, "traced");
    if let Some((view_id, _)) = opened {
        for operation in [
            RuntimeOperation::RenewLiveView { view_id },
            RuntimeOperation::LiveViewStatus {
                view_id: Some(view_id),
            },
            RuntimeOperation::CloseLiveView { view_id },
        ] {
            let request = request_of(&ids, operation);
            let answered = host
                .process_request_for_test(&request, console)
                .expect("the request is answered");
            assert_eq!(
                answered.state(),
                RuntimeReceiptState::Completed,
                "{answered:?}"
            );
            if let Some(RuntimeResult::LiveViewClosed { closed }) = answered.result() {
                assert!(closed.frames_delivered >= 1, "the view was given a frame");
            }
            view_requests.push(request);
        }
        assert_eq!(
            view_requests.len(),
            4,
            "the open, the renew, the read and the close"
        );
    }
    // S5: the open and the end, both under the open's request; nothing of the other three.
    for (index, request) in view_requests.iter().enumerate() {
        let recorded = host
            .query_persisted_events_for_test(EventQuery {
                request_id: Some(request.request_id()),
                ..EventQuery::default()
            })
            .expect("the request's records")
            .iter()
            .map(PersistedEvent::event_type)
            .collect::<Vec<_>>();
        let expected: &[EventType] = if index == 0 {
            &[
                EventType::CommandReceived,
                EventType::RuntimeLifecycleObserved,
            ]
        } else {
            &[]
        };
        assert_eq!(recorded, expected, "{:?}", request.operation().kind());
    }
    let of_views = host
        .query_persisted_events_for_test(EventQuery::default())
        .expect("the whole ledger")
        .iter()
        .filter(|event| of_a_view(event))
        .count();
    assert_eq!(
        of_views,
        if opened.is_some() { 2 } else { 0 },
        "a view's records"
    );
    let records = normalised_ledger(&host, &root);
    host.close().expect("close host");
    RunTrace {
        records,
        answer: receipt.state(),
        succeeded: succeeded(&receipt),
        captures: state.capture_count.load(Ordering::Acquire),
        inputs: state.input_actions.lock().expect("fake inputs").clone(),
        opened_source: opened.map(|(_, source)| source),
    }
}

#[test]
fn s2_g2_the_same_run_records_the_same_with_a_view_open_or_without() {
    let without = traced_run_on(configured_state(), false);
    let with = traced_run_on(configured_state(), true);
    assert_eq!(with.opened_source, Some(LiveViewSource::Work));
    assert_same_run(&with, &without);
}

/// `with` (a view open) and `without` (none) recorded the same, record by record, whole and
/// normalised; answered the run the same; and the device took the same frames and inputs.
pub(super) fn assert_same_run(with: &RunTrace, without: &RunTrace) {
    let differing = (0..with.records.len().max(without.records.len()))
        .filter(|index| with.records.get(*index) != without.records.get(*index))
        .map(|index| {
            format!(
                "record {index}: with the view {:#?}, without {:#?}",
                with.records.get(index),
                without.records.get(index)
            )
        })
        .collect::<Vec<_>>();
    assert!(
        differing.is_empty() && with.records.len() == without.records.len(),
        "{} records with the view, {} without:\n{}",
        with.records.len(),
        without.records.len(),
        differing.join("\n")
    );
    assert_eq!(with.answer, without.answer, "the run's answer");
    assert_eq!(
        with.captures, without.captures,
        "the view took no frame of its own"
    );
    assert_eq!(with.inputs, without.inputs, "the same inputs");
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
        ended_header_of(&lapsing_reader).status.state,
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
    // A connection that did not open the view neither renews nor closes it.
    for operation in [
        RuntimeOperation::RenewLiveView {
            view_id: first.view_id,
        },
        RuntimeOperation::CloseLiveView {
            view_id: first.view_id,
        },
    ] {
        let foreign = send(&host, &ids, connection(4_215), operation);
        assert_refused(&foreign, "live_view_unknown");
    }
    // Its own connection closes it, and one opens again.
    let closed = send(
        &host,
        &ids,
        connection(4_205),
        RuntimeOperation::CloseLiveView {
            view_id: first.view_id,
        },
    );
    assert_eq!(
        (closed.state(), closed.outcome().code().as_str()),
        (
            RuntimeReceiptState::Completed,
            "request_close_live_view_completed"
        ),
        "{closed:?}"
    );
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
    writer_served(&clock, opened.view_id);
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
    writer_served(&clock, opened.view_id);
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
    observe(&host, &ids, console, ALIAS);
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
    let valid = request_of(
        &ids,
        RuntimeOperation::OpenLiveView {
            instance_alias: ALIAS.to_owned(),
            request: LiveViewRequest {
                edge: LiveViewEdge::Scaled { max_edge: 640 },
                ..LiveViewRequest::default()
            },
        },
    );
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
    assert_eq!(
        none.outcome().code().as_str(),
        "request_live_view_status_completed",
        "{none:?}"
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
    let observer = connection(4_220);
    // The other application's session takes a frame first: the device's size is known when the
    // view opens.
    observe(&host, &ids, observer, OTHER);
    // The view names one application; the other one's session takes the frame.
    let opened = open(&host, &ids, console);
    let reader = reader_of(&opened);
    observe(&host, &ids, observer, OTHER);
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
