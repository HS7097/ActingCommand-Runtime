// SPDX-License-Identifier: AGPL-3.0-only

/// What the name of a live view's writer thread begins with; the view's id follows
/// (`host/live_view.rs`).
const VIEW_WRITER_THREAD: &str = "actingd-live-view-";

struct ManualRuntimeClock {
    unix_ms: AtomicU64,
    monotonic_ms: AtomicU64,
    samples: AtomicU64,
    /// How often each live view's writer thread sampled this clock, by the thread's name: it does so
    /// once as it begins to serve its view, so a gate can wait for its next serve
    /// (`gate_live_view_s2::writer_served`).
    view_writers: std::sync::Mutex<BTreeMap<String, u64>>,
}

impl ManualRuntimeClock {
    fn new(unix_ms: u64, monotonic_ms: u64) -> Self {
        Self {
            unix_ms: AtomicU64::new(unix_ms),
            monotonic_ms: AtomicU64::new(monotonic_ms),
            samples: AtomicU64::new(0),
            view_writers: std::sync::Mutex::new(BTreeMap::new()),
        }
    }

    /// Counts the sample the current thread takes when it is a live view's writer.
    fn count_view_writer(&self) {
        let current = thread::current();
        let Some(writer) = current
            .name()
            .filter(|name| name.starts_with(VIEW_WRITER_THREAD))
        else {
            return;
        };
        *self
            .view_writers
            .lock()
            .expect("the view writers' samples")
            .entry(writer.to_owned())
            .or_default() += 1;
    }

    /// How often the writer thread of the live view `view_id` sampled this clock (Windows only, as
    /// the gates that ask).
    #[cfg(windows)]
    fn view_writer_samples(&self, view_id: u64) -> u64 {
        self.view_writers
            .lock()
            .expect("the view writers' samples")
            .get(&format!("{VIEW_WRITER_THREAD}{view_id}"))
            .copied()
            .unwrap_or(0)
    }

    fn advance(&self, duration_ms: u64) {
        self.unix_ms.fetch_add(duration_ms, Ordering::SeqCst);
        self.monotonic_ms.fetch_add(duration_ms, Ordering::SeqCst);
    }

    fn set_unix_ms(&self, unix_ms: u64) {
        self.unix_ms.store(unix_ms, Ordering::SeqCst);
    }

    fn set_monotonic_ms(&self, monotonic_ms: u64) {
        self.monotonic_ms.store(monotonic_ms, Ordering::SeqCst);
    }

    fn samples(&self) -> u64 {
        self.samples.load(Ordering::Acquire)
    }

    fn monotonic_ms(&self) -> u64 {
        self.monotonic_ms.load(Ordering::SeqCst)
    }
}

impl RuntimeClock for ManualRuntimeClock {
    fn sample(&self) -> RuntimeHostResult<RuntimeClockSample> {
        self.samples.fetch_add(1, Ordering::AcqRel);
        // Counted before the times are read: a sample counted after the clock moved holds the new
        // time.
        self.count_view_writer();
        Ok(RuntimeClockSample {
            unix_ms: self.unix_ms.load(Ordering::SeqCst),
            monotonic_ms: self.monotonic_ms.load(Ordering::SeqCst),
        })
    }

    // Test plan E-3 (§3.10): a wait of the contained-task kernel moves this clock forward by
    // its duration, in whole milliseconds rounded up, and returns at once.
    fn pause(&self, duration: Duration) {
        let duration_ms = duration.as_nanos().div_ceil(1_000_000);
        self.advance(u64::try_from(duration_ms).unwrap_or(u64::MAX));
    }
}

struct TestClient {
    stream: TcpStream,
    ids: IdentifierIssuer,
    /// #71 FLK-07: the fatal state of the host this client connected to ([`Self::connect`]), so
    /// a receipt it cannot read names what the Runtime under test latched; `None` for a client
    /// connected by address or state root.
    host_fatal: Option<FatalState>,
}

impl TestClient {
    /// The read timeout a connection starts with: a plain request's receipt.
    const READ_TIMEOUT: Duration = Duration::from_secs(2);
    /// #71: the read timeout of a contained run's receipt, which comes when the run ends.
    const RUN_RECEIPT_READ_TIMEOUT: Duration = Duration::from_secs(10);

    fn connect(host: &RuntimeHost) -> Self {
        let mut client =
            Self::connect_address(host.runtime_info().socket_addr().expect("runtime address"));
        client.host_fatal = Some(host.fatal_state_for_test().expect("runtime fatal state"));
        client
    }

    fn connect_address(address: std::net::SocketAddr) -> Self {
        let stream = TcpStream::connect(address).expect("connect runtime");
        stream
            .set_read_timeout(Some(Self::READ_TIMEOUT))
            .expect("read timeout");
        stream
            .set_write_timeout(Some(Duration::from_secs(2)))
            .expect("write timeout");
        stream.set_nodelay(true).expect("tcp nodelay");
        Self {
            stream,
            ids: IdentifierIssuer::new().expect("identifier issuer"),
            host_fatal: None,
        }
    }

    /// Gives every later read of this connection, whatever the request, the budget of a run's
    /// receipt instead of `READ_TIMEOUT`. A run sent with [`Self::send`] or [`Self::send_result`]
    /// has that budget without this call; it is for the other requests whose receipt can take
    /// longer (a queued command, a stop) and for a test that reads its frames itself.
    fn set_receipt_read_timeout(&self) {
        self.stream
            .set_read_timeout(Some(Self::RUN_RECEIPT_READ_TIMEOUT))
            .expect("receipt timeout");
    }

    /// Raises the read timeout to a run's budget when `request` starts a contained run, and
    /// returns the connection's own timeout, to be put back once the receipt is read. `None`,
    /// with nothing changed, for any other request and for a connection that already waits as
    /// long: a longer wait a test set itself is never shortened.
    fn raise_read_timeout_for_run(&self, request: &RuntimeRequest) -> Option<Duration> {
        if !matches!(
            request.operation(),
            RuntimeOperation::RunContainedTask { .. } | RuntimeOperation::RunInstanceTask { .. }
        ) {
            return None;
        }
        let own = self.stream.read_timeout().expect("own read timeout")?;
        if own >= Self::RUN_RECEIPT_READ_TIMEOUT {
            return None;
        }
        self.set_receipt_read_timeout();
        Some(own)
    }

    fn request(&self, operation: RuntimeOperation) -> RuntimeRequest {
        let correlation_id = self.ids.mint_correlation_id().expect("correlation id");
        self.request_with_correlation(correlation_id, operation)
    }

    fn request_with_correlation(
        &self,
        correlation_id: IssuedCorrelationId,
        operation: RuntimeOperation,
    ) -> RuntimeRequest {
        RuntimeRequest::new(
            self.ids.mint_request_id().expect("request id"),
            correlation_id,
            None,
            EventActor::Cli,
            EventSource::Cli,
            unix_ms_now().expect("wall clock"),
            operation,
        )
        .expect("runtime request")
    }

    fn agent_request(&self, operation: RuntimeOperation) -> RuntimeRequest {
        RuntimeRequest::new(
            self.ids.mint_request_id().expect("request id"),
            self.ids.mint_correlation_id().expect("correlation id"),
            None,
            EventActor::Agent,
            EventSource::Adapter,
            unix_ms_now().expect("wall clock"),
            operation,
        )
        .expect("agent runtime request")
    }

    fn governance_request(&self, operation: RuntimeOperation) -> RuntimeRequest {
        RuntimeRequest::new(
            self.ids.mint_request_id().expect("request id"),
            self.ids.mint_correlation_id().expect("correlation id"),
            None,
            EventActor::User,
            EventSource::Ui,
            unix_ms_now().expect("wall clock"),
            operation,
        )
        .expect("governance runtime request")
    }

    fn send(&mut self, request: &RuntimeRequest) -> RuntimeReceipt {
        self.send_result(request).unwrap_or_else(|error| {
            panic!(
                "runtime receipt: {error:?}; native read context: {}; {}",
                error
                    .diagnostics()
                    .native_detail()
                    .map_or("unavailable", |detail| detail.text()),
                self.host_fatal_context(),
            )
        })
    }

    /// #71 FLK-07: what the Runtime under test had latched when a receipt could not be read:
    /// `latched_fatal=<code> during <operation> (<the condition as actingd's daemon line carries
    /// it, with its causes>)`, or `latched_fatal=none`; then `shutdown_requested=<flag>`.
    fn host_fatal_context(&self) -> String {
        let Some(fatal) = &self.host_fatal else {
            return "latched_fatal=unavailable; shutdown_requested=unavailable".to_owned();
        };
        let latched = match fatal.current() {
            Ok(Some(error)) => format!(
                "{} during {} ({})",
                error.code(),
                error.operation(),
                error.daemon_outcome()
            ),
            Ok(None) => "none".to_owned(),
            Err(read) => format!("unreadable ({read})"),
        };
        format!(
            "latched_fatal={latched}; shutdown_requested={}",
            fatal.is_shutdown_requested()
        )
    }

    fn send_result(&mut self, request: &RuntimeRequest) -> RuntimeHostResult<RuntimeReceipt> {
        let own_read_timeout = self.raise_read_timeout_for_run(request);
        let mut read_branch = "not_read";
        let result = (|| {
            write_frame(&mut self.stream, request, DEFAULT_RUNTIME_MAX_FRAME_BYTES)?;
            read_branch = "read_error";
            let frame = match read_frame(&mut self.stream, DEFAULT_RUNTIME_MAX_FRAME_BYTES)? {
                FrameRead::Data(frame) => {
                    read_branch = "Data";
                    frame
                }
                missing @ (FrameRead::Idle | FrameRead::Closed) => {
                    read_branch = if matches!(missing, FrameRead::Idle) {
                        "Idle"
                    } else {
                        "Closed"
                    };
                    return Err(RuntimeHostError::request(
                        crate::codes::test_spellings::TestCode::TestReceiptMissing,
                        crate::codes::test_spellings::TestLocation::ReadTestReceipt,
                        RuntimeErrorCode::ProtocolInvalid,
                    ));
                }
            };
            // Only after a frame: a read that failed is reported as it is, with nothing in front.
            if let Some(own) = own_read_timeout {
                self.stream
                    .set_read_timeout(Some(own))
                    .expect("own read timeout");
            }
            let receipt = serde_json::from_slice::<RuntimeReceipt>(&frame).map_err(|_| {
                RuntimeHostError::request(
                    crate::codes::test_spellings::TestCode::TestReceiptInvalid,
                    crate::codes::test_spellings::TestLocation::ReadTestReceipt,
                    RuntimeErrorCode::ProtocolInvalid,
                )
            })?;
            receipt.validate().map_err(|_| {
                RuntimeHostError::request(
                    crate::codes::test_spellings::TestCode::TestReceiptInvalid,
                    crate::codes::test_spellings::TestLocation::ReadTestReceipt,
                    RuntimeErrorCode::ProtocolInvalid,
                )
            })?;
            Ok(receipt)
        })();
        result.map_err(|error: RuntimeHostError| {
            error.with_native_detail(format!(
                "frame_read={read_branch}; operation={:?}; request_id_json={:?}; correlation_id_json={:?}",
                request.operation(),
                serde_json::to_string(&request.request_id()),
                serde_json::to_string(&request.correlation_id()),
            ))
        })
    }

    fn acquire(&mut self, alias: &str) -> (RuntimeRequest, LeaseToken) {
        let request = self.request(RuntimeOperation::acquire_lease(
            alias,
            self.ids.mint_holder_id().expect("holder id"),
        ));
        let receipt = self.send(&request);
        let RuntimeResult::LeaseGranted { token } = receipt.result().expect("lease result") else {
            panic!("expected lease grant");
        };
        (request, token.clone())
    }

    fn queue(
        &mut self,
        alias: &str,
        priority: LeasePriority,
        timeout_ms: u64,
    ) -> (RuntimeRequest, LeaseQueueStatus) {
        let request = self.request(RuntimeOperation::queue_lease(
            alias,
            self.ids.mint_holder_id().expect("holder id"),
            LeaseQueuePolicy::new(priority, timeout_ms).expect("queue policy"),
        ));
        let receipt = self.send(&request);
        let RuntimeResult::LeaseQueued { status } = receipt.result().expect("queue result") else {
            panic!("expected queued lease");
        };
        (request, status.clone())
    }
}

fn runtime_request(ids: &IdentifierIssuer, operation: RuntimeOperation) -> RuntimeRequest {
    RuntimeRequest::new(
        ids.mint_request_id().expect("request id"),
        ids.mint_correlation_id().expect("correlation id"),
        None,
        EventActor::Cli,
        EventSource::Cli,
        unix_ms_now().expect("wall clock"),
        operation,
    )
    .expect("runtime request")
}

fn event_types_for_request(
    host: &RuntimeHost,
    ids: &IdentifierIssuer,
    connection_id: ConnectionId,
    request_id: actingcommand_contract::RequestId,
) -> Vec<EventType> {
    let mut cursor: Option<RuntimeEventQueryCursor> = None;
    let mut event_types = Vec::new();
    loop {
        let query = runtime_request(
            ids,
            RuntimeOperation::QueryEvents {
                query: EventQuery {
                    request_id: Some(request_id),
                    ..EventQuery::default()
                },
                profile: ProjectionProfile::Forensic,
                page: RuntimeEventQueryPageRequest::new(128, cursor.clone()).expect("event page"),
            },
        );
        let receipt = host
            .process_request_for_test(&query, connection_id)
            .expect("event query");
        let RuntimeResult::EventPage { page } = receipt.result().expect("events result") else {
            panic!("expected event projection");
        };
        event_types.extend(page.events().iter().map(|event| event.event_type));
        cursor = page.next_cursor().cloned();
        if !page.has_more() {
            return event_types;
        }
    }
}

fn event_types_for_correlation(
    client: &mut TestClient,
    correlation_id: actingcommand_contract::CorrelationId,
) -> Vec<EventType> {
    projected_events(
        client,
        EventQuery {
            correlation_id: Some(correlation_id),
            ..EventQuery::default()
        },
    )
    .into_iter()
    .map(|event| event.event_type)
    .collect()
}

/// Test plan v2.2 §4 #22 (HOST-R4): `required` occur among `events` in this order; other events
/// may sit between them, so an added incidental record does not fail the test.
fn assert_events_in_order(events: &[EventType], required: &[EventType]) {
    let mut remaining = events.iter();
    for wanted in required {
        assert!(
            remaining.any(|event| event == wanted),
            "{wanted:?} is missing or out of order: required {required:?} in {events:?}"
        );
    }
}

/// Test plan v2.2 §4 #22 (HOST-R4): `required` occur in this order, and the request has exactly
/// one terminal: exactly one of its events is one of `terminals`, the types that can end it
/// (rootcause-B F4, "each request still gets exactly one terminal"; C0 freeze §6.1, a receipt is
/// the projection of one durable terminal).
fn assert_events_in_order_with_one_terminal(
    events: &[EventType],
    required: &[EventType],
    terminals: &[EventType],
) {
    assert_events_in_order(events, required);
    let found = events
        .iter()
        .filter(|event| terminals.contains(event))
        .count();
    assert_eq!(
        found, 1,
        "exactly one terminal of {terminals:?} is required in {events:?}"
    );
}

fn projected_events(
    client: &mut TestClient,
    query: EventQuery,
) -> Vec<actingcommand_contract::ProjectedEvent> {
    let mut cursor: Option<RuntimeEventQueryCursor> = None;
    let mut events = Vec::new();
    loop {
        let request = client.request(RuntimeOperation::QueryEvents {
            query: query.clone(),
            profile: ProjectionProfile::Forensic,
            page: RuntimeEventQueryPageRequest::new(128, cursor.clone()).expect("event page"),
        });
        let receipt = client.send(&request);
        let RuntimeResult::EventPage { page } = receipt.result().expect("events result") else {
            panic!("expected event projection");
        };
        events.extend_from_slice(page.events());
        cursor = page.next_cursor().cloned();
        if !page.has_more() {
            return events;
        }
    }
}

fn project_snapshot(host: &RuntimeHost, request: ProjectInterfaceRequest) -> ProjectLedgerSnapshot {
    let mut client = TestClient::connect(host);
    let request = client.request(RuntimeOperation::ProjectInterface { request });
    let receipt = client.send(&request);
    let RuntimeResult::ProjectInterface { response } = receipt.result().expect("project result")
    else {
        panic!("expected project interface response")
    };
    response
        .snapshot()
        .expect("current project snapshot")
        .clone()
}

fn projected_task_semantic_fact(
    event: &actingcommand_contract::ProjectedEvent,
) -> Option<&TaskSemanticFact> {
    match &event.payload {
        ProjectionPayload::Public(projected) => match projected.as_ref() {
            PublicEventPayload::Task(payload) => payload.task_semantic_fact(),
            _ => None,
        },
        ProjectionPayload::Full(projected) => match projected.as_ref() {
            EventPayload::Task(TaskPayload::Semantic(payload)) => Some(payload.fact()),
            _ => None,
        },
        _ => None,
    }
}

fn wait_until(timeout: Duration, mut predicate: impl FnMut() -> bool) {
    let started = Instant::now();
    while !predicate() {
        assert!(started.elapsed() < timeout, "condition timed out");
        thread::sleep(Duration::from_millis(10));
    }
}

fn assert_input_denied(client: &mut TestClient, token: LeaseToken, expected: RuntimeErrorCode) {
    let request = client.request(RuntimeOperation::Input {
        frame: None,
        token,
        action: InputAction::Tap { x: 10, y: 20 },
    });
    let receipt = client.send(&request);
    assert_eq!(receipt.state(), RuntimeReceiptState::Denied);
    assert_eq!(receipt.error_projection().expect("denial").code, expected);
}

fn concurrent_acquire(
    mut client: TestClient,
    alias: &'static str,
    start: Arc<Barrier>,
    completed: Arc<Barrier>,
) -> thread::JoinHandle<RuntimeReceipt> {
    thread::spawn(move || {
        let request = client.request(RuntimeOperation::acquire_lease(
            alias,
            client.ids.mint_holder_id().expect("holder id"),
        ));
        start.wait();
        let receipt = client.send(&request);
        completed.wait();
        receipt
    })
}

// Ledger revision 3 (Workflow #378 A3): a record's failure is its `outcome`; the operation and
// stage are its location values, foreign text is `raw_text` on its `foreign_*` links.

/// A text value of one outcome node (`operation`, `stage`, `raw_text`, ...).
fn outcome_str<'a>(
    outcome: &'a actingcommand_contract::outcome::Outcome,
    key: &str,
) -> Option<&'a str> {
    outcome.value(key).and_then(serde_json::Value::as_str)
}

/// The outcomes linked to `outcome` by `relation`, in link order.
fn outcome_links(
    outcome: &actingcommand_contract::outcome::Outcome,
    relation: actingcommand_contract::outcome::CauseRelation,
) -> Vec<&actingcommand_contract::outcome::Outcome> {
    outcome
        .causes()
        .iter()
        .filter(|link| *link.relation() == relation)
        .map(actingcommand_contract::outcome::Link::outcome)
        .collect()
}

/// Every foreign text of the outcome and its links, depth first.
fn outcome_raw_texts(outcome: &actingcommand_contract::outcome::Outcome) -> Vec<&str> {
    let mut texts = outcome_str(outcome, "raw_text")
        .into_iter()
        .collect::<Vec<_>>();
    for link in outcome.causes() {
        texts.extend(outcome_raw_texts(link.outcome()));
    }
    texts
}

/// The node of the outcome (itself or a link, depth first) whose foreign text is `text`.
fn outcome_with_raw_text<'a>(
    outcome: &'a actingcommand_contract::outcome::Outcome,
    text: &str,
) -> Option<&'a actingcommand_contract::outcome::Outcome> {
    if outcome_str(outcome, "raw_text") == Some(text) {
        return Some(outcome);
    }
    outcome
        .causes()
        .iter()
        .find_map(|link| outcome_with_raw_text(link.outcome(), text))
}

/// A code as the Runtime receives it from a record or another process (a `CodeStr`).
fn received_code(spelling: &str) -> actingcommand_contract::outcome::CodeStr {
    serde_json::from_value(serde_json::json!(spelling)).expect("a received code")
}

// Workflow #468 S4b: the deadline a gate test hands a read that takes its caller's deadline
// (runtime-client's `list_contained_runs`). A gate file reads no clock (test plan v2.2 §2.1 guard
// 3); this deadline is never reached, so it decides nothing (the form of `admission_deadline`,
// and of runtime-client's `unreached_deadline`).
fn unreached_deadline() -> Instant {
    Instant::now() + Duration::from_secs(60 * 60)
}
