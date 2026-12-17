// SPDX-License-Identifier: AGPL-3.0-only

//! LEASE-GONE and CTX (the coordinator's ruling of 12-10; `contracts/runtime-config.md`,
//! "LEASE-GONE"; `contracts/runtime-outcomes.md`, "A breach of one run's own account"; no new
//! code, no ledger word, no configuration key).
//!
//! LEASE-GONE. A run's lease lasts its deadline plus the heartbeat reserve (5 s on the shipped
//! scheduler) and is not renewed while the run runs. A long wait, a device step or a stop could
//! take the run past it; the sweep then took the lapsed lease before the run's end, the terminal
//! found it gone and the whole Runtime stopped. Now:
//! - G1: the sweep leaves a running run's lapsed lease to it until the run's host deadline plus
//!   the end grace (`host_claims.run_end_grace_ms`, 120 s by default), and expires it after that
//!   bound as any lapsed lease;
//! - G2: every end of a run whose lease the scheduler still holds enters its end phase;
//! - G3, G4: a run whose lease is gone when its end begins writes no terminal and nothing that
//!   needs the lease, ends with the scheduler's refusal, not severe, and is told once
//!   (`contained_task_breach_contained`, in the ledger and the daemon's log).
//!
//! The fixture is one instance that keeps its device session across lease ends (no device
//! configuration), on the shipped scheduler, its scheduled run's response deadline 20 s, and a
//! package that taps and waits for a page that never comes, its capture interval 15 s (the shape
//! of the shipped package whose single wait outlasts the reserve). The Runtime clock moves only
//! when the kernel waits, by the wait's length, or when a test moves it; every move samples
//! business capacity, as the capacity monitor does while time passes (the `gate_411_a64.rs`
//! clock). A test's hook runs in place of the first wait after the instance's first input, and
//! moves the clock through that wait itself. No sleep, no wall clock.
//!
//! Fix round 1 (the coordinator's revision, V1): on an instance that closes its session at every
//! lease end (two instances on the Nemu IPC, the `gate_411_a64.rs` and `gate_419_iso5a.rs` shape;
//! a member of a device group of several, the `gate_mapp1d.rs` shape) the close of an end that
//! begins after the lease lapsed is refused by the lapsed lease and fences that instance, as
//! #411 A64's deadline end does: the terminal is written, nothing latches, and the other instance
//! (the other member) still runs. "The next run of the same instance completes" holds only on an
//! instance that keeps its session, the first fixture.
//!
//! CTX. The checks of a scheduled run's context against the run (its request's operation and
//! identity, its instance, the package path its procedure's binding locates) refuse only that run,
//! before any device read or write, with their own code: the dispatch's lease released by its
//! settlement, a `recoverable` failure, nothing latched, one warning.

use super::gate_403::{assert_fence, fence_records, status_fence};
use super::gate_411_a64::nemu_capture;
use super::gate_sched_terminal::settlement_of;
use super::instance_workers::all_events;
use super::*;
use crate::host::{
    AnsweredForTest, ContainedTaskCheckpointPoint, ContainedTaskCheckpointTestControl,
};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    InputFrameReference, InstanceStuckRecovery, RequestId, RuntimePayload,
};
use actingcommand_scheduler::ClaimKind;
use std::sync::{Mutex, OnceLock};

const ALIAS: &str = POLICY_INSTANCE_ALIAS;
/// Fix round 1 (V1): the second instance of the two-Nemu fixture, unavailable to the policy.
const OTHER_ALIAS: &str = "lease-gone.instance.other";
/// Fix round 1 (V1): the device group of the group fixture, and its second member.
const GROUP: &str = "lease-gone.device";
const MEMBER_B: &str = POLICY_INSTANCE_ALIAS_B;
/// The scheduled run's response deadline, and a direct run's: its lease lasts this plus the
/// heartbeat reserve.
const RESPONSE_DEADLINE_MS: u64 = 20_000;
/// The response deadline of the run that follows on the same instance.
const NEXT_RUN_DEADLINE_MS: u64 = 60_000;
/// The package's capture interval: one wait after the tap, longer than the heartbeat reserve.
const CAPTURE_INTERVAL_MS: u64 = 15_000;
/// The end grace in effect, the default of `host_claims.run_end_grace_ms`.
const END_GRACE_MS: u64 = 120_000;
const BREACH_WARNING: &str = "contained_task_breach_contained";
const DEADLINE_EXCEEDED: &str = "contained_task_deadline_exceeded";
/// The CTX tests' second instance, whose direct run goes on while the scheduled run is refused.
const CTX_OTHER: &str = "ctx.instance.other";
/// How long a test waits for a run to reach a point; a bound, not a sleep.
const GATE_WAIT: Duration = Duration::from_secs(60);

/// Samples business capacity once and records it (`RuntimeHost::capacity_sampler_for_test`).
type CapacitySampler = Box<dyn Fn() -> RuntimeHostResult<()> + Send>;
/// What runs in place of the first wait after the instance's first input, given how long the
/// kernel asked to wait; it moves the clock.
type WaitHook = Box<dyn FnOnce(&LapseClock, Duration) + Send>;

/// The daemon's log, as actingd's reporter writes it: the warnings the host records.
#[derive(Default)]
struct DaemonLog {
    warnings: Mutex<Vec<Outcome>>,
}

impl RuntimeDaemonReporter for DaemonLog {
    fn fatal_latched(&self, _outcome: &Outcome) {}

    fn step_skipped(&self, _outcome: &Outcome) {}

    fn warning_recorded(&self, outcome: &Outcome) {
        self.warnings
            .lock()
            .expect("daemon log")
            .push(outcome.clone());
    }
}

impl DaemonLog {
    /// The `failure_code` of each breach warning handed to the log so far.
    fn breaches(&self) -> Vec<String> {
        self.warnings
            .lock()
            .expect("daemon log")
            .iter()
            .filter(|outcome| outcome.code().as_str() == BREACH_WARNING)
            .map(|outcome| {
                outcome
                    .value("failure_code")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default()
                    .to_owned()
            })
            .collect()
    }
}

/// The Runtime clock of the LEASE-GONE tests: it moves only when the kernel waits, by the wait
/// rounded up to the millisecond, or when the test moves it; every move samples capacity. Once
/// armed, the first wait after `device`'s next input runs the hook instead, which moves the clock.
struct LapseClock {
    unix_ms: AtomicU64,
    monotonic_ms: AtomicU64,
    device: Arc<FakeState>,
    sampler: OnceLock<Mutex<CapacitySampler>>,
    /// The hook, and how many inputs the device had taken when it was armed.
    hook: Mutex<Option<(usize, WaitHook)>>,
}

impl LapseClock {
    fn new(unix_ms: u64, device: Arc<FakeState>) -> Self {
        Self {
            unix_ms: AtomicU64::new(unix_ms),
            monotonic_ms: AtomicU64::new(0),
            device,
            sampler: OnceLock::new(),
            hook: Mutex::new(None),
        }
    }

    /// Every later move samples capacity with `sampler`; set once, right after the host starts.
    fn sample_capacity_after_moves(&self, sampler: CapacitySampler) {
        assert!(
            self.sampler.set(Mutex::new(sampler)).is_ok(),
            "the capacity sampler is set once"
        );
    }

    /// The first wait after the device's next input runs `hook` instead.
    fn on_first_wait_after_input(&self, hook: WaitHook) {
        let inputs = self.device.input_count.load(Ordering::Acquire);
        *self.hook.lock().expect("the wait hook") = Some((inputs, hook));
    }

    /// Takes back a hook no wait ran (`true` when there was one), so nothing it holds outlives
    /// the test.
    fn disarm(&self) -> bool {
        self.hook.lock().expect("the wait hook").take().is_some()
    }

    fn advance(&self, duration_ms: u64) {
        self.unix_ms.fetch_add(duration_ms, Ordering::SeqCst);
        self.monotonic_ms.fetch_add(duration_ms, Ordering::SeqCst);
        if let Some(sampler) = self.sampler.get() {
            let sample_capacity = sampler.lock().expect("the capacity sampler's lock");
            (*sample_capacity)().expect("capacity sample at the time the clock moved to");
        }
    }

    /// Moves the clock to `monotonic_ms`, when it is not there yet.
    fn advance_to(&self, monotonic_ms: u64) {
        let now = self.monotonic_ms();
        if monotonic_ms > now {
            self.advance(monotonic_ms - now);
        }
    }

    fn monotonic_ms(&self) -> u64 {
        self.monotonic_ms.load(Ordering::SeqCst)
    }
}

impl RuntimeClock for LapseClock {
    fn sample(&self) -> RuntimeHostResult<RuntimeClockSample> {
        Ok(RuntimeClockSample {
            unix_ms: self.unix_ms.load(Ordering::SeqCst),
            monotonic_ms: self.monotonic_ms.load(Ordering::SeqCst),
        })
    }

    fn pause(&self, duration: Duration) {
        let inputs = self.device.input_count.load(Ordering::Acquire);
        let hook = {
            let mut slot = self.hook.lock().expect("the wait hook");
            match slot.take() {
                Some((armed_at, hook)) if inputs > armed_at => Some(hook),
                other => {
                    *slot = other;
                    None
                }
            }
        };
        match hook {
            Some(hook) => hook(self, duration),
            None => self.advance(
                u64::try_from(duration.as_nanos().div_ceil(1_000_000)).unwrap_or(u64::MAX),
            ),
        }
    }
}

/// The package: one tap from `home` that waits for `terminal`, its captures 15 s apart. On a
/// device that stays on `home` the page never comes; its step timeout (60 s) and task timeout
/// (120 s) outlast the run's deadline (20 s) and the wait, so the run's next check after the wait
/// ends it `contained_task_deadline_exceeded`. On a device that shows `terminal` after the tap the
/// run completes. The frame is the instance's physical 16x9 extent (`physical_task_geometry`).
fn lease_gone_package() -> Vec<u8> {
    let target = |id: &str, expected: [u8; 3]| {
        serde_json::json!({
            "type": "color",
            "id": id,
            "region": {"x": 0, "y": 0, "width": 1, "height": 1},
            "expected": expected
        })
    };
    let page = |id: &str, required: &str| {
        serde_json::json!({
            "id": id,
            "required": [required],
            "optional": [],
            "forbidden": []
        })
    };
    let files = [
        (
            "control.json",
            serde_json::json!({
                "schema_version": "Lab-1y.control.v1",
                "package_id": "neutral.lease-gone.task",
                "execution_mode": "navigable_route",
                "game": "neutral",
                "server": "test",
                "resolution": {"width": 16, "height": 9},
                "entry_task_id": "task",
                "capture_interval_ms": CAPTURE_INTERVAL_MS,
                "step_timeout_ms": 60_000,
                "timeout_ms": 120_000,
                "max_steps": 2
            }),
        ),
        (
            "resources/manifest.json",
            serde_json::json!({"schema_version": "0.3", "entry_task_id": "task"}),
        ),
        (
            "resources/operations/task/task.json",
            serde_json::json!({
                "schema_version": "0.6",
                "task_id": "task",
                "game": "neutral",
                "server_scope": ["test"],
                "coordinate_space": {"width": 16, "height": 9},
                "entry_page": "home",
                "target_page": "terminal",
                "operations": [{
                    "id": "open_terminal",
                    "from": "home",
                    "to": "terminal",
                    "click": {"kind": "point", "x": 1, "y": 0},
                    "unguarded_trusted_coordinate": true,
                    "retryable": false
                }]
            }),
        ),
        (
            "resources/recognition/neutral.test.pack.json",
            serde_json::json!({
                "schema_version": "0.3",
                "game": "neutral",
                "server": "test",
                "coordinate_space": {"width": 16, "height": 9},
                "defaults": {"color_max_distance": 0.0},
                "targets": [
                    target("page/home", [255, 0, 0]),
                    target("page/terminal", [0, 0, 255])
                ]
            }),
        ),
        (
            "resources/recognition/neutral.test.pages.json",
            serde_json::json!({
                "schema_version": "0.3",
                "pages": [
                    page("neutral/home", "page/home"),
                    page("neutral/terminal", "page/terminal")
                ]
            }),
        ),
    ];
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, value) in files {
        zip.start_file(path, options).expect("zip entry");
        zip.write_all(&serde_json::to_vec(&value).expect("package JSON"))
            .expect("zip content");
    }
    zip.finish().expect("finish zip").into_inner()
}

/// The shipped heartbeat reserve: how long a run's lease lasts past its deadline.
fn reserve_ms() -> u64 {
    SchedulerConfig::default().maximum_client_heartbeat_interval_ms
}

/// The records of `event_type` linked to `lease_id`.
fn lease_records(host: &RuntimeHost, event_type: EventType, lease_id: LeaseId) -> usize {
    host.query_persisted_events_for_test(EventQuery {
        event_type: Some(event_type),
        lease_id: Some(lease_id),
        ..EventQuery::default()
    })
    .expect("the lease's records")
    .len()
}

/// Every task terminal among `records`, in ledger order: its type and its outcome's code (none
/// for a success).
fn terminals(records: &[PersistedEvent]) -> Vec<(EventType, Option<String>)> {
    records
        .iter()
        .filter_map(|event| match event.payload() {
            EventPayload::Task(TaskPayload::Semantic(payload)) => match payload.fact() {
                TaskSemanticFact::TerminalCommitted { outcome, .. } => Some((
                    event.event_type(),
                    outcome
                        .as_ref()
                        .map(|outcome| outcome.code().as_str().to_owned()),
                )),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// The task terminals of the run `run_id`.
fn run_terminals(host: &RuntimeHost, run_id: RunId) -> Vec<(EventType, Option<String>)> {
    terminals(
        &host
            .query_persisted_events_for_test(EventQuery {
                run_id: Some(run_id),
                ..EventQuery::default()
            })
            .expect("the run's records"),
    )
}

/// The task terminals linked to the request `request_id` (a direct run's).
fn request_terminals(
    host: &RuntimeHost,
    request_id: RequestId,
) -> Vec<(EventType, Option<String>)> {
    terminals(
        &host
            .query_persisted_events_for_test(EventQuery {
                request_id: Some(request_id),
                ..EventQuery::default()
            })
            .expect("the request's records"),
    )
}

/// The `failure_code` of every breach warning of the ledger, in order.
fn recorded_breaches(host: &RuntimeHost) -> Vec<String> {
    host.query_persisted_events_for_test(EventQuery {
        event_type: Some(EventType::RuntimeFailed),
        ..EventQuery::default()
    })
    .expect("runtime.failed records")
    .into_iter()
    .filter_map(|event| match event.payload() {
        EventPayload::Runtime(RuntimePayload::Failed(record))
            if record.outcome().code().as_str() == BREACH_WARNING =>
        {
            Some(
                record
                    .outcome()
                    .value("failure_code")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
            )
        }
        _ => None,
    })
    .collect()
}

/// Nothing latched and no stop was requested.
fn assert_runtime_runs(host: &RuntimeHost) {
    assert!(
        host.fatal_error().expect("runtime health").is_none(),
        "the Runtime latched"
    );
    assert!(
        !host.is_shutdown_requested().expect("shutdown state"),
        "a stop was requested"
    );
}

/// Fix round 1 (V1): `alias` (`instance`) is fenced with `lease_expired` as its cause, in the
/// status and in the one fence record of the ledger, which names it.
fn assert_fenced_once(host: &RuntimeHost, alias: &str, instance: InstanceId) {
    let lease_expired = RuntimeErrorCode::LeaseExpired.as_str();
    let fence = status_fence(host, alias).expect("the instance's fence");
    assert_eq!(fence.cause.as_str(), lease_expired, "{fence:?}");
    let events = all_events(host);
    let fences = fence_records(&events);
    let [(fence_record, fence_outcome)] = fences.as_slice() else {
        panic!("one fence record: {fences:#?}");
    };
    assert_eq!(fence_record.links().instance_id(), Some(&instance));
    assert_fence(fence_outcome, instance, lease_expired);
}

/// `code` is the scheduler's refusal of a lease it no longer holds.
fn is_lease_gone(code: &str) -> bool {
    code == RuntimeErrorCode::LeaseMissing.as_str()
        || code == RuntimeErrorCode::LeaseMismatch.as_str()
}

/// A direct run of the package at `package` on `ALIAS`, with `deadline_ms` as its response
/// deadline.
fn direct_request(package: &Path, deadline_ms: u64) -> RuntimeRequest {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    runtime_request(
        &ids,
        RuntimeOperation::run_contained_task(
            ALIAS,
            ids.mint_holder_id().expect("holder"),
            ContainedTaskRequest::new(package.display().to_string())
                .expect("task request")
                .with_response_deadline_ms(deadline_ms)
                .expect("bounded response deadline"),
        ),
    )
}

/// The next direct run on `ALIAS`: the device shows `home` until the run's tap and `terminal`
/// after it, so the run completes.
fn next_run(
    host: &RuntimeHost,
    device: &FakeState,
    package: &Path,
    connection: u64,
) -> RuntimeReceipt {
    device.transition_capture_after_inputs.store(
        device.input_count.load(Ordering::Acquire) + 1,
        Ordering::Release,
    );
    host.process_request_for_test(
        &direct_request(package, NEXT_RUN_DEADLINE_MS),
        ConnectionId::new(connection).expect("connection"),
    )
    .expect("the next run's receipt")
}

/// The run completed on `terminal`.
fn assert_completed_on_terminal(receipt: &RuntimeReceipt) {
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    assert!(
        matches!(
            receipt.result(),
            Some(RuntimeResult::ContainedTaskCompleted {
                task_result: TaskOutcome::Success,
                ..
            })
        ),
        "{receipt:?}"
    );
}

/// Fix round 1 (V1): which instances the fixture registers.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shape {
    /// The instance alone, with no device configuration: it keeps its session across lease ends.
    KeepsSession,
    /// The instance and `OTHER_ALIAS`, both capturing through the Nemu IPC, so every lease end
    /// closes the instance's session (the multi-Nemu gate, `keeps_device_session`), as on a host
    /// with several emulator instances; `OTHER_ALIAS` is unavailable to the policy and is given a
    /// direct run's package.
    TwoNemu,
}

/// The started host with the instance, the catalog active.
struct Fixture {
    _root: TempDir,
    host: Arc<RuntimeHost>,
    clock: Arc<LapseClock>,
    instance: InstanceId,
    device: Arc<FakeState>,
    package: PathBuf,
    log: Arc<DaemonLog>,
    /// The policy's facts the fixture evaluates with.
    facts: EvaluationFacts,
    /// `Shape::TwoNemu`: the other instance's direct run's package.
    other_package: Option<String>,
}

/// One scheduled run admitted on `ALIAS`.
struct Admitted {
    context: Box<PolicyRunContext>,
    request: ContainedTaskRequest,
    /// The run's lease as its admission granted it.
    lease: LeaseToken,
    /// The run's host deadline on the Runtime clock.
    deadline_ms: u64,
}

fn fixture() -> Fixture {
    fixture_of(Shape::KeepsSession)
}

fn fixture_of(shape: Shape) -> Fixture {
    let root = TempDir::new().expect("tempdir");
    let package = root.path().join("lease-gone-task.zip");
    fs::write(&package, lease_gone_package()).expect("write package");
    // The device shows `home` until a test makes it show `terminal`.
    let device = Arc::new(FakeState::default());
    device.physical_task_geometry.store(true, Ordering::Release);
    let instance = instance_id();
    let clock = Arc::new(LapseClock::new(POLICY_NOW_UNIX_MS, Arc::clone(&device)));
    let log = Arc::new(DaemonLog::default());
    let mut facts = policy_facts();
    let config = config(&root)
        .with_runtime_clock(clock.clone())
        .with_scheduler(SchedulerConfig::default())
        .with_scheduled_procedures(["procedure.observe".to_owned()])
        .with_stuck_recovery(BTreeMap::from([(
            ALIAS.to_owned(),
            InstanceStuckRecovery {
                enabled: false,
                cooldown_secs: 600,
            },
        )]))
        .with_daemon_reporter(log.clone());
    let (config, provider, other_package) = match shape {
        Shape::KeepsSession => (
            config,
            FakeProvider::one(ALIAS, instance, Arc::clone(&device)),
            None,
        ),
        Shape::TwoNemu => {
            // As `gate_411_a64.rs` builds it: the policy's identities are the registered aliases,
            // only the instance available to it.
            let other_state = Arc::new(FakeState::default());
            let other_package = super::gate_369s5::direct_run_package(&root, &other_state);
            let mut other_identity = facts.instances[0].clone();
            other_identity.instance_id = OTHER_ALIAS.to_owned();
            other_identity.available = false;
            facts.instances.push(other_identity);
            let provider = FakeProvider::from_entries([
                (ALIAS.to_owned(), instance, Arc::clone(&device)),
                (OTHER_ALIAS.to_owned(), instance_id(), other_state),
            ]);
            let resolved = provider
                .resolve(ALIAS)
                .expect("the instance")
                .with_configuration(nemu_capture("TESTSERIAL0001"));
            let other_resolved = provider
                .resolve(OTHER_ALIAS)
                .expect("the other instance")
                .with_configuration(nemu_capture("TESTSERIAL0002"));
            (
                config.with_policy_inputs(PolicyInputSnapshot::new(
                    facts.clone(),
                    policy_resources(),
                )),
                provider
                    .with_resolved_for(ALIAS, resolved)
                    .with_resolved_for(OTHER_ALIAS, other_resolved),
                Some(other_package),
            )
        }
    };
    let host = RuntimeHost::start(config, Arc::new(provider)).expect("runtime host");
    clock.sample_capacity_after_moves(host.capacity_sampler_for_test().expect("capacity owner"));
    clock.advance(0);
    host.activate_policy_catalog(&policy_sources(1))
        .expect("activate policy catalog");
    Fixture {
        _root: root,
        host: Arc::new(host),
        clock,
        instance,
        device,
        package,
        log,
        facts,
        other_package,
    }
}

impl Fixture {
    /// Admits the instance's scheduled run of the package.
    fn admit(&self) -> Admitted {
        let cycle = self
            .host
            .evaluate_policy_cycle_with_test_inputs(
                &self.facts,
                &policy_resources(),
                EvaluationTime {
                    unix_ms: POLICY_NOW_UNIX_MS,
                    monotonic_ms: POLICY_NOW_UNIX_MS,
                },
                7,
                PolicyTrigger::FactsChanged,
            )
            .expect("evaluate policy dispatch");
        let evaluation = cycle.evaluation.as_ref().expect("policy evaluation");
        let intent = evaluation
            .dispatch_intents
            .iter()
            .find(|intent| intent.instance_id == ALIAS)
            .unwrap_or_else(|| panic!("the instance's dispatch intent: {evaluation:#?}"))
            .clone();
        let reasons = evaluation
            .reason_chains
            .iter()
            .find(|chain| chain.id == intent.reason_chain_id)
            .expect("dispatch reason chain")
            .clone();
        record_policy_approval(&self.host, &intent);
        let request = ContainedTaskRequest::new(self.package.display().to_string())
            .expect("contained task request")
            .with_response_deadline_ms(RESPONSE_DEADLINE_MS)
            .expect("bounded response deadline");
        let PolicyDispatchAdmission::Granted { context } = self
            .host
            .admit_scheduled_policy_dispatch(
                &intent,
                &reasons,
                &policy_context(&self.host, &intent),
                &request,
            )
            .expect("policy admission")
        else {
            panic!("expected a policy run context")
        };
        let lease = context.lease_token().clone();
        let deadline_ms = self.clock.monotonic_ms() + RESPONSE_DEADLINE_MS;
        assert_eq!(
            lease.expires_at_monotonic_ms(),
            deadline_ms + reserve_ms(),
            "the admitted lease lasts the reserve past the run's deadline"
        );
        Admitted {
            context,
            request,
            lease,
            deadline_ms,
        }
    }

    /// The next run on the same instance completes, after the takeover cooldown a lease's end
    /// may have started; nothing latches.
    fn assert_next_run_completes(&self, connection: u64) {
        self.clock
            .advance(SchedulerConfig::default().takeover_cooldown_ms + 1);
        let receipt = next_run(&self.host, &self.device, &self.package, connection);
        assert_completed_on_terminal(&receipt);
        assert_runtime_runs(&self.host);
    }

    /// Fix round 1 (V1), `Shape::TwoNemu`: the close at the instance's lease end met its lapsed
    /// lease: the instance is fenced with `lease_expired` as its cause, in the status and in the
    /// one fence record of the ledger, which names it (the `gate_411_a64.rs` check).
    fn assert_fenced_by_the_lapse(&self) {
        assert_fenced_once(&self.host, ALIAS, self.instance);
    }

    /// Fix round 1 (V1), `Shape::TwoNemu`: the other instance is not fenced, and its direct run,
    /// sent on `connection`, completes; nothing latches.
    fn assert_other_runs(&self, connection: u64) {
        let package = self
            .other_package
            .clone()
            .expect("the two-Nemu fixture's other instance");
        assert_eq!(status_fence(&self.host, OTHER_ALIAS), None);
        let ids = IdentifierIssuer::new().expect("identifier issuer");
        let receipt = self
            .host
            .process_request_for_test(
                &runtime_request(
                    &ids,
                    RuntimeOperation::run_contained_task(
                        OTHER_ALIAS,
                        ids.mint_holder_id().expect("holder"),
                        ContainedTaskRequest::new(package).expect("task request"),
                    ),
                ),
                ConnectionId::new(connection).expect("connection"),
            )
            .expect("the other instance's run receipt");
        assert_completed_on_terminal(&receipt);
        assert_runtime_runs(&self.host);
    }

    /// Closes the host once every hook that shared it has run.
    fn close(self) {
        assert!(!self.clock.disarm(), "a wait hook was armed and never ran");
        let Ok(host) = Arc::try_unwrap(self.host) else {
            panic!("a hook still holds the host");
        };
        host.close().expect("close host");
    }

    /// Fix round 1 (V1): closes the host as [`Self::close`] does, without asserting how the close
    /// went: the session a fence still keeps is the fence's own paths', not the subject of the test
    /// that ends so (the `gate_458_close_isolates.rs` close).
    fn close_unchecked(self) {
        assert!(!self.clock.disarm(), "a wait hook was armed and never ran");
        let Ok(host) = Arc::try_unwrap(self.host) else {
            panic!("a hook still holds the host");
        };
        let _closed = host.close();
    }
}

/// What a sweep tick inside a run found: whether the tick succeeded, how many `lease.expired`
/// the run's lease had then, and whether nothing had latched.
type Tick = (bool, usize, bool);

/// Runs one sweep tick on `host` and reads what it left of `lease_id`.
fn sweep_tick(host: &RuntimeHost, lease_id: LeaseId) -> Tick {
    let ticked = host.expire_due_leases_for_test().is_ok();
    (
        ticked,
        lease_records(host, EventType::LeaseExpired, lease_id),
        host.fatal_error().expect("runtime health").is_none(),
    )
}

/// What a long wait's hook saw: the sweep tick inside the wait, and how long the kernel asked to
/// wait (ms, rounded up).
type LongWait = (Tick, u64);

/// Test 1's timeline (timeline ①) armed on `fixture` for the admitted run: in place of the run's
/// first wait after its tap the clock moves to half a second before the run's deadline, then past
/// its lease's end, where a sweep tick runs, then to the end of a wait of the package's capture
/// interval from where it started. Returns what the hook saw, once it ran.
fn arm_long_wait(fixture: &Fixture, admitted: &Admitted) -> Arc<Mutex<Option<LongWait>>> {
    let lease_id = admitted.lease.lease_id();
    let (deadline, lease_end) = (
        admitted.deadline_ms,
        admitted.lease.expires_at_monotonic_ms(),
    );
    let seen = Arc::new(Mutex::new(None));
    let (hook_host, hook_seen) = (Arc::clone(&fixture.host), Arc::clone(&seen));
    fixture.clock.on_first_wait_after_input(Box::new(
        move |clock: &LapseClock, asked: Duration| {
            let started = deadline - 500;
            clock.advance_to(started);
            clock.advance_to(lease_end + 1);
            let tick = sweep_tick(&hook_host, lease_id);
            clock.advance_to(started + CAPTURE_INTERVAL_MS);
            let asked_ms = u64::try_from(asked.as_nanos().div_ceil(1_000_000)).unwrap_or(u64::MAX);
            *hook_seen.lock().expect("what the hook saw") = Some((tick, asked_ms));
        },
    ));
    seen
}

/// The ruling's test 1 (timeline ①, the shape of the shipped package): an unpaced scheduled run
/// taps and waits 15 s for its page, the wait starting half a second before its deadline. Inside
/// the wait the lease's end passes and a sweep tick runs: the lease is left to the run (no
/// `lease.expired`, nothing latched). After the wait the run ends
/// `contained_task_deadline_exceeded`, not fatal: its one terminal is `task.failed` of that code,
/// its lease released once and never expired, nothing latched, no warning; the next run of the
/// same instance completes. Fix round 1 (V9): the wait the kernel asked for, in whose place the
/// hook ran, is the package's capture interval, 15 s, so the timeline is the package's own.
#[test]
fn lease_gone_1_a_long_wait_past_the_lease_end_keeps_the_lease_and_the_run_ends_at_its_deadline() {
    let fixture = fixture();
    let admitted = fixture.admit();
    let lease_id = admitted.lease.lease_id();
    let tick = arm_long_wait(&fixture, &admitted);

    let error = fixture
        .host
        .run_scheduled_contained_task(&admitted.context, &admitted.request)
        .expect_err("the run reaches its deadline");

    assert_eq!(
        *tick.lock().expect("the tick"),
        Some(((true, 0, true), CAPTURE_INTERVAL_MS)),
        "the sweep left the lapsed lease to the running run, inside the package's own wait"
    );
    assert!(!error.is_fatal(), "{error:?}");
    assert_eq!(error.code(), DEADLINE_EXCEEDED, "{error:?}");
    assert_runtime_runs(&fixture.host);
    assert_eq!(
        run_terminals(&fixture.host, admitted.context.run_id()),
        vec![(EventType::TaskFailed, Some(DEADLINE_EXCEEDED.to_owned()))]
    );
    assert_eq!(
        lease_records(&fixture.host, EventType::LeaseReleased, lease_id),
        1,
        "the run released its lease once"
    );
    assert_eq!(
        lease_records(&fixture.host, EventType::LeaseExpired, lease_id),
        0
    );
    assert!(fixture.log.breaches().is_empty());
    fixture.assert_next_run_completes(7_001);
    fixture.close();
}

/// The ruling's test 2 (timeline ②): the run's tap is a device step whose write runs past the
/// lease's end. The sweep is not held: after the write returned the run's next check ends it at its
/// deadline, and a sweep tick runs in the moment between the end of its execution and its end phase
/// (the `ExecutionEnded` checkpoint), where the lease is the running run's: the tick leaves it. The
/// run ends as in test 1: its deadline's code, one `task.failed` of it, its lease released once and
/// never expired, nothing latched; the next run of the same instance completes. (`gate_419_iso5a`'s
/// test (c), which holds the sweep in that moment, is unchanged.)
#[test]
fn lease_gone_2_an_input_past_the_lease_end_with_the_sweep_free_ends_at_the_deadline() {
    let fixture = fixture();
    let admitted = fixture.admit();
    let lease_id = admitted.lease.lease_id();
    let lease_end = admitted.lease.expires_at_monotonic_ms();
    let write_clock = Arc::clone(&fixture.clock);
    *fixture.device.input_hook.lock().expect("input hook") = Some(Box::new(move || {
        write_clock.advance_to(lease_end + 1);
    }));
    let tick = Arc::new(Mutex::new(None));
    let (hook_host, hook_tick) = (Arc::clone(&fixture.host), Arc::clone(&tick));
    let ended = fixture
        .host
        .run_at_leased_checkpoint_for_test(
            ContainedTaskCheckpointPoint::ExecutionEnded,
            fixture.instance,
            lease_id,
            move |_| {
                *hook_tick.lock().expect("the tick") = Some(sweep_tick(&hook_host, lease_id));
            },
        )
        .expect("arm the end of the run's execution");

    let error = fixture
        .host
        .run_scheduled_contained_task(&admitted.context, &admitted.request)
        .expect_err("the run passed its deadline in its tap");

    assert_eq!(ended.consumed(), 1, "the run's execution ended");
    drop(ended);
    assert_eq!(fixture.device.input_count.load(Ordering::Acquire), 1);
    assert_eq!(
        *tick.lock().expect("the tick"),
        Some((true, 0, true)),
        "the sweep left the lapsed lease to the running run"
    );
    assert!(!error.is_fatal(), "{error:?}");
    assert_eq!(error.code(), DEADLINE_EXCEEDED, "{error:?}");
    assert_runtime_runs(&fixture.host);
    assert_eq!(
        run_terminals(&fixture.host, admitted.context.run_id()),
        vec![(EventType::TaskFailed, Some(DEADLINE_EXCEEDED.to_owned()))]
    );
    assert_eq!(
        lease_records(&fixture.host, EventType::LeaseReleased, lease_id),
        1
    );
    assert_eq!(
        lease_records(&fixture.host, EventType::LeaseExpired, lease_id),
        0
    );
    fixture.assert_next_run_completes(7_002);
    fixture.close();
}

/// The ruling's test 3 (timeline ③), for a cancel and for a pause: the run is asked to stop while
/// its tap's write is in flight, and the write runs past the lease's end. The run ends with the
/// stop's code, not its deadline's. Its end enters the end phase on its lapsed lease (G2): at the
/// start of its end work the clock passes the run's deadline plus the end grace, past what the
/// sweep leaves a running run, and a sweep tick still leaves the lease to the end. Its one
/// `task.failed` carries the stop's code, its lease is released once and never expired, nothing
/// latches. Fix round 1 (V9): the next run of the same instance then completes, after either stop.
#[test]
fn lease_gone_3_a_stop_then_a_step_past_the_lease_end_ends_with_the_stop_and_its_terminal() {
    for (pause, code) in [
        (false, RuntimeErrorCode::ContainedTaskCancelled.as_str()),
        (true, RuntimeErrorCode::ContainedTaskPaused.as_str()),
    ] {
        let fixture = fixture();
        let admitted = fixture.admit();
        let lease_id = admitted.lease.lease_id();
        let past_running_bound = admitted.deadline_ms + END_GRACE_MS + 1;
        let asked = arm_stop_in_the_tap(&fixture, &admitted, pause);
        let tick = Arc::new(Mutex::new(None));
        let (hook_host, hook_clock, hook_tick) = (
            Arc::clone(&fixture.host),
            Arc::clone(&fixture.clock),
            Arc::clone(&tick),
        );
        let end_work = fixture
            .host
            .run_at_leased_checkpoint_for_test(
                ContainedTaskCheckpointPoint::EndWork,
                fixture.instance,
                lease_id,
                move |_| {
                    hook_clock.advance_to(past_running_bound);
                    *hook_tick.lock().expect("the tick") = Some(sweep_tick(&hook_host, lease_id));
                },
            )
            .expect("arm the end work");

        let error = fixture
            .host
            .run_scheduled_contained_task(&admitted.context, &admitted.request)
            .expect_err("the stopped run does not complete");

        assert!(
            asked.load(Ordering::SeqCst),
            "pause {pause}: the stop was asked"
        );
        assert_eq!(
            end_work.consumed(),
            1,
            "pause {pause}: the run's end work ran"
        );
        assert_eq!(
            *tick.lock().expect("the tick"),
            Some((true, 0, true)),
            "pause {pause}: the end phase kept the lapsed lease"
        );
        assert!(!error.is_fatal(), "pause {pause}: {error:?}");
        assert_eq!(error.code(), code, "pause {pause}: {error:?}");
        assert_runtime_runs(&fixture.host);
        assert_eq!(
            run_terminals(&fixture.host, admitted.context.run_id()),
            vec![(EventType::TaskFailed, Some(code.to_owned()))],
            "pause {pause}"
        );
        assert_eq!(
            lease_records(&fixture.host, EventType::LeaseReleased, lease_id),
            1,
            "pause {pause}"
        );
        assert_eq!(
            lease_records(&fixture.host, EventType::LeaseExpired, lease_id),
            0,
            "pause {pause}"
        );
        drop(end_work);
        fixture.assert_next_run_completes(7_003 + u64::from(pause));
        fixture.close();
    }
}

/// Test 3's stop armed on `fixture` for the admitted run: the run's tap's write asks the run to
/// stop (a cancel, or with `pause` an instance pause's drain) and runs past the lease's end.
/// Returns whether the stop found the run, once the write ran.
fn arm_stop_in_the_tap(fixture: &Fixture, admitted: &Admitted, pause: bool) -> Arc<AtomicBool> {
    let lease_end = admitted.lease.expires_at_monotonic_ms();
    let (write_host, write_clock, instance) = (
        Arc::clone(&fixture.host),
        Arc::clone(&fixture.clock),
        fixture.instance,
    );
    let asked = Arc::new(AtomicBool::new(false));
    let write_asked = Arc::clone(&asked);
    *fixture.device.input_hook.lock().expect("input hook") = Some(Box::new(move || {
        write_asked.store(
            write_host
                .stop_executing_run_for_test(instance, pause)
                .expect("ask the run to stop"),
            Ordering::SeqCst,
        );
        write_clock.advance_to(lease_end + 1);
    }));
    asked
}

/// Fix round 1 (V3): the checkpoint at the end of a run's execution, and what it counted there of
/// the `scheduler.admitted` records of the run's lease.
type AdmissionsAtEnd = (
    ContainedTaskCheckpointTestControl,
    Arc<Mutex<Option<usize>>>,
);

/// Fix round 1 (V3): counts, at the end of the run's execution on `fixture`'s instance (before its
/// end phase), the `scheduler.admitted` records of the lease `lease_id`. A renewal of the lease
/// appends one (its admission) whether the scheduler grants it or refuses it; nothing else of a
/// scheduled run's end appends one before its explicit release, which appends one only once its
/// lease validated.
fn arm_admissions_at_the_end(fixture: &Fixture, lease_id: LeaseId) -> AdmissionsAtEnd {
    let counted = Arc::new(Mutex::new(None));
    let (hook_host, hook_counted) = (Arc::clone(&fixture.host), Arc::clone(&counted));
    let control = fixture
        .host
        .run_at_leased_checkpoint_for_test(
            ContainedTaskCheckpointPoint::ExecutionEnded,
            fixture.instance,
            lease_id,
            move |_| {
                *hook_counted.lock().expect("the admissions") = Some(lease_records(
                    &hook_host,
                    EventType::SchedulerAdmitted,
                    lease_id,
                ));
            },
        )
        .expect("arm the end of the run's execution");
    (control, counted)
}

/// Fix round 1 (V3): the run's execution ended, and its end appended no admission of its lease
/// after it (nor a `lease.renewed`): its end attempted no renewal.
fn assert_no_renewal_after(fixture: &Fixture, lease_id: LeaseId, at_end: &AdmissionsAtEnd) {
    let (control, counted) = at_end;
    assert_eq!(control.consumed(), 1, "the run's execution ended");
    let counted: Option<usize> = *counted.lock().expect("the admissions");
    assert_eq!(
        lease_records(&fixture.host, EventType::SchedulerAdmitted, lease_id),
        counted.expect("counted at the end of the run's execution"),
        "the lapsed lease's end appended no admission: it attempted no renewal"
    );
    assert_eq!(
        lease_records(&fixture.host, EventType::LeaseRenewed, lease_id),
        0
    );
}

/// Fix round 1 (V9), test 3's success: the run's tap brings the device to its target page, and at
/// the end of its execution (before its end phase) the clock passes the lease's end; a sweep tick
/// there leaves the lease to the running run. The run succeeded with its lease lapsed, still held:
/// its end enters an end phase that attempts no renewal (V3), and its success terminal is written
/// (one `task.completed`). Its release then meets the lapsed lease at its validation and is
/// refused, `lease_expired` (the scheduler's denial, not fatal); its clean-up ends the lease as a
/// failed run's lease end does. So the run's receipt is that refusal, `lease_expired`, not fatal;
/// it settles once (one `policy.execution_recorded`, from its success terminal); its lease is
/// released once, never renewed and never expired; nothing latches; the next run of the same
/// instance completes.
#[test]
fn lease_gone_3_a_success_whose_lease_lapsed_before_its_end_keeps_its_terminal() {
    let fixture = fixture();
    let admitted = fixture.admit();
    let lease_id = admitted.lease.lease_id();
    let lease_end = admitted.lease.expires_at_monotonic_ms();
    fixture
        .device
        .transition_capture_after_inputs
        .store(1, Ordering::Release);
    let tick = Arc::new(Mutex::new(None));
    let counted = Arc::new(Mutex::new(None));
    let (hook_host, hook_clock, hook_tick, hook_counted) = (
        Arc::clone(&fixture.host),
        Arc::clone(&fixture.clock),
        Arc::clone(&tick),
        Arc::clone(&counted),
    );
    let ended = fixture
        .host
        .run_at_leased_checkpoint_for_test(
            ContainedTaskCheckpointPoint::ExecutionEnded,
            fixture.instance,
            lease_id,
            move |_| {
                *hook_counted.lock().expect("the admissions") = Some(lease_records(
                    &hook_host,
                    EventType::SchedulerAdmitted,
                    lease_id,
                ));
                hook_clock.advance_to(lease_end + 1);
                *hook_tick.lock().expect("the tick") = Some(sweep_tick(&hook_host, lease_id));
            },
        )
        .expect("arm the end of the run's execution");

    let error = fixture
        .host
        .run_scheduled_contained_task(&admitted.context, &admitted.request)
        .expect_err("the release meets the lapsed lease");

    let at_end = (ended, counted);
    assert_no_renewal_after(&fixture, lease_id, &at_end);
    drop(at_end);
    assert_eq!(
        *tick.lock().expect("the tick"),
        Some((true, 0, true)),
        "the sweep left the lapsed lease to the running run"
    );
    assert!(!error.is_fatal(), "{error:?}");
    assert_eq!(
        error.code(),
        RuntimeErrorCode::LeaseExpired.as_str(),
        "{error:?}"
    );
    assert_runtime_runs(&fixture.host);
    assert_eq!(
        run_terminals(&fixture.host, admitted.context.run_id()),
        vec![(EventType::TaskCompleted, None)]
    );
    assert_eq!(
        fixture
            .host
            .query_persisted_events_for_test(EventQuery {
                event_type: Some(EventType::PolicyExecutionRecorded),
                run_id: Some(admitted.context.run_id()),
                ..EventQuery::default()
            })
            .expect("the run's settlement")
            .len(),
        1,
        "the run settles once"
    );
    assert_eq!(
        lease_records(&fixture.host, EventType::LeaseReleased, lease_id),
        1
    );
    assert_eq!(
        lease_records(&fixture.host, EventType::LeaseExpired, lease_id),
        0
    );
    fixture.assert_next_run_completes(7_005);
    fixture.close();
}

/// What test 4's hook saw: the `lease.expired` of the stuck run's lease after the tick past the
/// bound, and the receipt of the run that took the instance meanwhile.
type TakenOver = (usize, RuntimeReceipt);

/// Arms test 4's hook on `fixture`: in place of the run's wait after its tap, the clock passes
/// `bound` (the run's deadline plus the end grace); a sweep tick expires the lease; after the
/// takeover cooldown another run takes the instance and completes. The run then returns.
fn arm_takeover(fixture: &Fixture, lease_id: LeaseId, bound: u64) -> Arc<Mutex<Option<TakenOver>>> {
    let seen = Arc::new(Mutex::new(None));
    let (host, device, package, hook_seen) = (
        Arc::clone(&fixture.host),
        Arc::clone(&fixture.device),
        fixture.package.clone(),
        Arc::clone(&seen),
    );
    fixture.clock.on_first_wait_after_input(Box::new(
        move |clock: &LapseClock, _asked: Duration| {
            clock.advance_to(bound + 1);
            host.expire_due_leases_for_test()
                .expect("a sweep tick past the bound");
            let expired = lease_records(&host, EventType::LeaseExpired, lease_id);
            clock.advance(SchedulerConfig::default().takeover_cooldown_ms + 1);
            let other = next_run(&host, &device, &package, 7_104);
            *hook_seen.lock().expect("what the hook saw") = Some((expired, other));
        },
    ));
    seen
}

/// The ruling's test 4 (G1's bound, G3, G4), a scheduled run: the run waits after its tap and does
/// not come back until past its deadline plus the end grace. Then a sweep tick expires its lease
/// (once), and after the takeover cooldown another run takes the instance and completes. The stuck
/// run then returns: it writes no terminal, its failure is the lease's refusal (`lease_missing` or
/// `lease_mismatch`), not fatal; nothing latches; the instance is not fenced; the other run's
/// lease was released once and never expired, its one terminal a success; one warning, in the
/// ledger and the daemon's log, its `failure_code` the lease's code; the run settles as a run
/// without a terminal (its settlement's code the lease's, `recoverable`), with the release its
/// settlement wrote.
#[test]
fn lease_gone_4_past_the_deadline_and_the_grace_the_lease_is_taken_and_the_late_end_writes_nothing()
{
    let fixture = fixture();
    let admitted = fixture.admit();
    let lease_id = admitted.lease.lease_id();
    let seen = arm_takeover(&fixture, lease_id, admitted.deadline_ms + END_GRACE_MS);

    let error = fixture
        .host
        .run_scheduled_contained_task(&admitted.context, &admitted.request)
        .expect_err("the stuck run's lease is gone");

    let (expired, other) = seen
        .lock()
        .expect("what the hook saw")
        .take()
        .expect("the hook ran");
    assert_eq!(expired, 1, "the sweep took the lease past the bound");
    assert_completed_on_terminal(&other);
    assert!(!error.is_fatal(), "{error:?}");
    assert!(is_lease_gone(error.code()), "{error:?}");
    assert_runtime_runs(&fixture.host);
    assert_eq!(status_fence(&fixture.host, ALIAS), None);
    assert!(
        run_terminals(&fixture.host, admitted.context.run_id()).is_empty(),
        "the stuck run wrote no terminal"
    );
    let other_grants = fixture
        .host
        .query_persisted_events_for_test(EventQuery {
            event_type: Some(EventType::LeaseGranted),
            request_id: Some(other.request_id()),
            ..EventQuery::default()
        })
        .expect("the other run's grant");
    let [other_grant] = other_grants.as_slice() else {
        panic!("one grant of the other run: {other_grants:?}");
    };
    let other_lease = *other_grant
        .links()
        .lease_id()
        .expect("the other run's lease");
    assert_ne!(other_lease, lease_id);
    assert_eq!(
        lease_records(&fixture.host, EventType::LeaseReleased, other_lease),
        1,
        "the other run's lease released once, by the other run"
    );
    assert_eq!(
        lease_records(&fixture.host, EventType::LeaseExpired, other_lease),
        0
    );
    let events = all_events(&fixture.host);
    assert_eq!(fixture.log.breaches(), vec![error.code().to_owned()]);
    assert_eq!(
        recorded_breaches(&fixture.host),
        vec![error.code().to_owned()]
    );
    let (_, settled) = settlement_of(&events, admitted.context.run_id());
    assert_eq!(settled.outcome.code().as_str(), error.code());
    assert_eq!(settled.original_class, PolicyFailureClass::Recoverable);
    assert_eq!(
        lease_records(&fixture.host, EventType::LeaseExpired, lease_id),
        1
    );
    fixture.close();
}

/// The ruling's test 5 (G1): while the sweep leaves a running run's lapsed lease to it, the run
/// reaches the device no more. On the run object of a scheduled run, before its kernel's first
/// request, the clock passes the lease's end and a sweep tick leaves the lease; a capture and an
/// input of the run are then each refused with its deadline's code, and the device takes no frame
/// and no input, then or to the run's end. The run ends at its deadline, its terminal written and
/// its lease released, nothing latched.
#[test]
fn lease_gone_5_a_run_whose_lease_the_sweep_leaves_it_reaches_the_device_no_more() {
    let fixture = fixture();
    let admitted = fixture.admit();
    let lease_id = admitted.lease.lease_id();
    let lease_end = admitted.lease.expires_at_monotonic_ms();
    type Answers = (
        Tick,
        (usize, usize),
        Result<(), AnsweredForTest>,
        Result<(), AnsweredForTest>,
        (usize, usize),
    );
    let answers: Arc<Mutex<Option<Answers>>> = Arc::new(Mutex::new(None));
    let (hook_host, hook_clock, hook_device, hook_answers) = (
        Arc::clone(&fixture.host),
        Arc::clone(&fixture.clock),
        Arc::clone(&fixture.device),
        Arc::clone(&answers),
    );
    fixture
        .host
        .before_run_kernel_for_test(ALIAS, move |run| {
            hook_clock.advance_to(lease_end + 1);
            let tick = sweep_tick(&hook_host, lease_id);
            let counts = || {
                (
                    hook_device.capture_count.load(Ordering::Acquire),
                    hook_device.input_count.load(Ordering::Acquire),
                )
            };
            let before = counts();
            let capture = run.capture();
            let input = run.input(InputAction::Tap { x: 1, y: 0 });
            *hook_answers.lock().expect("the answers") =
                Some((tick, before, capture, input, counts()));
        })
        .expect("the run object hook");

    let error = fixture
        .host
        .run_scheduled_contained_task(&admitted.context, &admitted.request)
        .expect_err("the run is past its deadline");

    let (tick, before, capture, input, after) = answers
        .lock()
        .expect("the answers")
        .take()
        .expect("the hook ran");
    assert_eq!(tick, (true, 0, true), "the sweep left the lapsed lease");
    for answer in [&capture, &input] {
        let refused = answer.as_ref().expect_err("refused");
        assert_eq!(refused.code.as_str(), DEADLINE_EXCEEDED, "{refused:?}");
        assert!(!refused.poison_runtime, "{refused:?}");
    }
    assert_eq!(before, (0, 0));
    assert_eq!(after, before, "no frame and no input during the requests");
    assert_eq!(
        (
            fixture.device.capture_count.load(Ordering::Acquire),
            fixture.device.input_count.load(Ordering::Acquire),
        ),
        (0, 0),
        "no frame and no input to the run's end"
    );
    assert_eq!(error.code(), DEADLINE_EXCEEDED, "{error:?}");
    assert_runtime_runs(&fixture.host);
    assert_eq!(
        run_terminals(&fixture.host, admitted.context.run_id()),
        vec![(EventType::TaskFailed, Some(DEADLINE_EXCEEDED.to_owned()))]
    );
    assert_eq!(
        lease_records(&fixture.host, EventType::LeaseReleased, lease_id),
        1
    );
    fixture.close();
}

/// The ruling's test 7: a direct run (not dispatched by the policy) through tests 1 and 4.
/// - Test 1's wait: the sweep leaves the lapsed lease to the run; the run's one terminal carries
///   `contained_task_deadline_exceeded`. A direct run's deadline is a cancellation of the run
///   (`ContainedTaskCancellationReason::DeadlineExceeded`, the `gate_0122_pk1b.rs` receipt), so
///   its end writes the cancelled terminal and then releases its lease, as a cancelled direct run
///   does; that release meets the lapsed lease at its validation (its end grace's renewal was
///   refused, so the end runs under the lapsed token) and is the scheduler's denial: fix round 1
///   (V9), the receipt is `Denied`, `lease_expired`, not fatal, and the release's clean-up (a
///   backend failure's lease end) ends the lease, as a direct run whose end met its lease lapsed
///   ended before. No lease lapses into an expiry, nothing latches, and the next run of the
///   instance completes.
/// - Test 4's stuck run: past its deadline plus the end grace the sweep takes the lease, another
///   run takes the instance and completes; the stuck run's receipt is `Failed` with the lease's
///   refusal, not fatal, with no terminal of its request; nothing latches, the instance is not
///   fenced, one warning.
#[test]
fn lease_gone_7_a_direct_run_through_the_long_wait_and_the_stuck_end() {
    let fixture = fixture();
    let first = direct_request(&fixture.package, RESPONSE_DEADLINE_MS);
    let deadline = fixture.clock.monotonic_ms() + RESPONSE_DEADLINE_MS;
    let lease_end = deadline + reserve_ms();
    let tick = Arc::new(Mutex::new(None));
    let (hook_host, hook_tick) = (Arc::clone(&fixture.host), Arc::clone(&tick));
    fixture.clock.on_first_wait_after_input(Box::new(
        move |clock: &LapseClock, _asked: Duration| {
            let started = deadline - 500;
            clock.advance_to(started);
            clock.advance_to(lease_end + 1);
            let ticked = hook_host.expire_due_leases_for_test().is_ok();
            let expiries = hook_host
                .query_persisted_events_for_test(EventQuery {
                    event_type: Some(EventType::LeaseExpired),
                    ..EventQuery::default()
                })
                .expect("the expiries")
                .len();
            *hook_tick.lock().expect("the tick") = Some((ticked, expiries));
            clock.advance_to(started + CAPTURE_INTERVAL_MS);
        },
    ));

    let receipt = fixture
        .host
        .process_request_for_test(&first, ConnectionId::new(7_201).expect("connection"))
        .expect("the run's receipt");

    assert_eq!(
        *tick.lock().expect("the tick"),
        Some((true, 0)),
        "the sweep left the lapsed lease to the running run"
    );
    assert_eq!(receipt.state(), RuntimeReceiptState::Denied, "{receipt:?}");
    assert_eq!(
        receipt.outcome().code().as_str(),
        RuntimeErrorCode::LeaseExpired.as_str(),
        "{receipt:?}"
    );
    assert!(
        !receipt.error_projection().expect("the run's failure").fatal,
        "{receipt:?}"
    );
    let first_terminals = request_terminals(&fixture.host, first.request_id());
    let [(_, Some(code))] = first_terminals.as_slice() else {
        panic!("one terminal with an outcome: {first_terminals:?}");
    };
    assert_eq!(code, DEADLINE_EXCEEDED);
    assert!(
        fixture
            .host
            .query_persisted_events_for_test(EventQuery {
                event_type: Some(EventType::LeaseExpired),
                ..EventQuery::default()
            })
            .expect("the expiries")
            .is_empty(),
        "no lease lapsed into an expiry"
    );
    assert_runtime_runs(&fixture.host);
    fixture.assert_next_run_completes(7_202);

    // Test 4's stuck run, now a direct one.
    fixture
        .device
        .transition_capture_after_inputs
        .store(0, Ordering::Release);
    let stuck = direct_request(&fixture.package, RESPONSE_DEADLINE_MS);
    let stuck_deadline = fixture.clock.monotonic_ms() + RESPONSE_DEADLINE_MS;
    // No lease had expired before: the hook counts the stuck run's expiry among all of them.
    let seen = Arc::new(Mutex::new(None));
    let (host, device, package, hook_seen) = (
        Arc::clone(&fixture.host),
        Arc::clone(&fixture.device),
        fixture.package.clone(),
        Arc::clone(&seen),
    );
    fixture.clock.on_first_wait_after_input(Box::new(
        move |clock: &LapseClock, _asked: Duration| {
            clock.advance_to(stuck_deadline + END_GRACE_MS + 1);
            host.expire_due_leases_for_test()
                .expect("a sweep tick past the bound");
            let expired = host
                .query_persisted_events_for_test(EventQuery {
                    event_type: Some(EventType::LeaseExpired),
                    ..EventQuery::default()
                })
                .expect("the expiries")
                .len();
            clock.advance(SchedulerConfig::default().takeover_cooldown_ms + 1);
            let other = next_run(&host, &device, &package, 7_204);
            *hook_seen.lock().expect("what the hook saw") = Some((expired, other));
        },
    ));

    let receipt = fixture
        .host
        .process_request_for_test(&stuck, ConnectionId::new(7_203).expect("connection"))
        .expect("the stuck run's receipt");

    let (expired, other): TakenOver = seen
        .lock()
        .expect("what the hook saw")
        .take()
        .expect("the hook ran");
    assert_eq!(
        expired, 1,
        "the sweep took the stuck run's lease past the bound"
    );
    assert_completed_on_terminal(&other);
    assert_eq!(receipt.state(), RuntimeReceiptState::Failed, "{receipt:?}");
    assert!(
        is_lease_gone(receipt.outcome().code().as_str()),
        "{receipt:?}"
    );
    assert!(
        !receipt.error_projection().expect("the run's failure").fatal,
        "{receipt:?}"
    );
    assert!(
        request_terminals(&fixture.host, stuck.request_id()).is_empty(),
        "the stuck run wrote no terminal"
    );
    assert_runtime_runs(&fixture.host);
    assert_eq!(status_fence(&fixture.host, ALIAS), None);
    assert_eq!(
        fixture.log.breaches(),
        vec![receipt.outcome().code().as_str().to_owned()]
    );
    fixture.close();
}

/// Every `lease.expired` record of `host`'s ledger.
fn expiries(host: &RuntimeHost) -> usize {
    host.query_persisted_events_for_test(EventQuery {
        event_type: Some(EventType::LeaseExpired),
        ..EventQuery::default()
    })
    .expect("the expiries")
    .len()
}

/// Fix round 1 (V1): the end of a scheduled run of the two-Nemu fixture that began with its lease
/// lapsed, as the coordinator's revision accepts it: the run's own code, not fatal, nothing
/// latched, its one `task.failed` of that code, its lease released once by its own end and never
/// expired, and the instance fenced by the lapse, once.
fn assert_ended_and_fenced(
    fixture: &Fixture,
    admitted: &Admitted,
    error: &RuntimeHostError,
    code: &str,
) {
    let lease_id = admitted.lease.lease_id();
    assert!(!error.is_fatal(), "{error:?}");
    assert_eq!(error.code(), code, "{error:?}");
    assert_runtime_runs(&fixture.host);
    assert_eq!(
        run_terminals(&fixture.host, admitted.context.run_id()),
        vec![(EventType::TaskFailed, Some(code.to_owned()))]
    );
    assert_eq!(
        lease_records(&fixture.host, EventType::LeaseReleased, lease_id),
        1,
        "the run's own end released its lease once"
    );
    assert_eq!(
        lease_records(&fixture.host, EventType::LeaseExpired, lease_id),
        0
    );
    fixture.assert_fenced_by_the_lapse();
}

/// Fix round 1 (V1): the ruling's test 1 on an instance that closes its session at every lease end
/// (`Shape::TwoNemu`). The same long wait past the lease's end, the sweep tick inside it leaving
/// the lease. The run ends at its deadline as in test 1, and its end grace's renewal is refused, so
/// its end runs under the lapsed lease: the close of its session at its lease end meets that lease
/// (#411 A64) and fences the instance, with `lease_expired`, by one fence record; nothing latches.
/// The other instance's direct run then completes. (The coordinator's revision accepts this fence;
/// "the next run of the same instance completes" is test 1's, on an instance that keeps its
/// session.)
#[test]
fn lease_gone_1_on_a_session_closed_at_every_lease_end_the_long_wait_fences_only_its_instance() {
    let fixture = fixture_of(Shape::TwoNemu);
    let admitted = fixture.admit();
    let tick = arm_long_wait(&fixture, &admitted);

    let error = fixture
        .host
        .run_scheduled_contained_task(&admitted.context, &admitted.request)
        .expect_err("the run reaches its deadline");

    assert_eq!(
        *tick.lock().expect("the tick"),
        Some(((true, 0, true), CAPTURE_INTERVAL_MS)),
        "the sweep left the lapsed lease to the running run"
    );
    assert_ended_and_fenced(&fixture, &admitted, &error, DEADLINE_EXCEEDED);
    fixture.assert_other_runs(7_011);
    fixture.close();
}

/// Fix round 1 (V1): the ruling's test 2 on `Shape::TwoNemu`. The run's tap's write runs past the
/// lease's end and the free sweep's tick at the end of its execution leaves the lease (the moment
/// `gate_419_iso5a.rs`'s test (c) holds the sweep in). The run ends at its deadline, its end runs
/// under the lapsed lease, and the close at its lease end fences the instance once, with
/// `lease_expired`; nothing latches, and the other instance's direct run completes.
#[test]
fn lease_gone_2_on_a_session_closed_at_every_lease_end_the_input_fences_only_its_instance() {
    let fixture = fixture_of(Shape::TwoNemu);
    let admitted = fixture.admit();
    let lease_id = admitted.lease.lease_id();
    let lease_end = admitted.lease.expires_at_monotonic_ms();
    let write_clock = Arc::clone(&fixture.clock);
    *fixture.device.input_hook.lock().expect("input hook") = Some(Box::new(move || {
        write_clock.advance_to(lease_end + 1);
    }));
    let tick = Arc::new(Mutex::new(None));
    let (hook_host, hook_tick) = (Arc::clone(&fixture.host), Arc::clone(&tick));
    let ended = fixture
        .host
        .run_at_leased_checkpoint_for_test(
            ContainedTaskCheckpointPoint::ExecutionEnded,
            fixture.instance,
            lease_id,
            move |_| {
                *hook_tick.lock().expect("the tick") = Some(sweep_tick(&hook_host, lease_id));
            },
        )
        .expect("arm the end of the run's execution");

    let error = fixture
        .host
        .run_scheduled_contained_task(&admitted.context, &admitted.request)
        .expect_err("the run passed its deadline in its tap");

    assert_eq!(ended.consumed(), 1, "the run's execution ended");
    drop(ended);
    assert_eq!(fixture.device.input_count.load(Ordering::Acquire), 1);
    assert_eq!(
        *tick.lock().expect("the tick"),
        Some((true, 0, true)),
        "the sweep left the lapsed lease to the running run"
    );
    assert_ended_and_fenced(&fixture, &admitted, &error, DEADLINE_EXCEEDED);
    fixture.assert_other_runs(7_012);
    fixture.close();
}

/// Fix round 1 (V1, V2, V3): the ruling's test 3 on `Shape::TwoNemu`, for a cancel and for a
/// pause. The stop is asked in the tap's write, which runs past the lease's end: the run ends with
/// the stop's code, not at its deadline, its lease already lapsed. Its end enters an end phase
/// that attempts no renewal (V3), and its close at its lease end meets the lapsed lease: that close
/// is #461's and #475's (V2: such an end phase is not #411 A64's), so it is recorded once, fences
/// the instance with `lease_expired` (one fence record) and is owed, the lease ends handing the
/// device to no one, and the session is then closed under a session close ahead. The run's one
/// `task.failed` carries the stop's code, its lease is released once and never expired, nothing
/// latches, and the other instance's direct run completes.
#[test]
fn lease_gone_3_on_a_session_closed_at_every_lease_end_a_stop_fences_only_its_instance() {
    for (pause, code) in [
        (false, RuntimeErrorCode::ContainedTaskCancelled.as_str()),
        (true, RuntimeErrorCode::ContainedTaskPaused.as_str()),
    ] {
        let fixture = fixture_of(Shape::TwoNemu);
        let admitted = fixture.admit();
        let lease_id = admitted.lease.lease_id();
        let asked = arm_stop_in_the_tap(&fixture, &admitted, pause);
        let at_end = arm_admissions_at_the_end(&fixture, lease_id);

        let error = fixture
            .host
            .run_scheduled_contained_task(&admitted.context, &admitted.request)
            .expect_err("the stopped run does not complete");

        assert!(
            asked.load(Ordering::SeqCst),
            "pause {pause}: the stop was asked"
        );
        assert_no_renewal_after(&fixture, lease_id, &at_end);
        assert_ended_and_fenced(&fixture, &admitted, &error, code);
        fixture.assert_other_runs(7_013 + u64::from(pause));
        fixture.close_unchecked();
    }
}

/// Fix round 1 (V1, the coordinator's addendum): timeline ② on a member of a device group of
/// several (the `gate_mapp1d.rs` shape: two members on one device key, each closing its session at
/// every lease end so that two members' sessions are never open together, as the members of one
/// handset). A direct run of the member: its tap's write runs past the lease's end, and a sweep
/// tick at the end of its execution leaves the lease to the running run. The run ends at its
/// deadline: its one terminal carries `contained_task_deadline_exceeded`; its end grace's renewal
/// is refused, so its release meets the lapsed lease and is refused (the receipt `Denied`,
/// `lease_expired`, not fatal, as in test 7); its clean-up's close of the member's session meets the
/// lapsed lease (#411 A64) and fences that member only, by one fence record with `lease_expired`,
/// and the session is closed under a session close ahead; no lease is expired by the sweep and
/// nothing latches. The other member then gets the device: a fence of a refused close holds no
/// device (Workflow #437 G1: only a member's own unconfirmed close does, `holds_device`), so, past
/// the takeover cooldown, a claim of the other member on the free device is granted at once, with
/// that member's own lease.
#[test]
fn lease_gone_2_on_a_group_member_the_input_past_the_lease_end_fences_only_that_member() {
    let root = TempDir::new().expect("tempdir");
    let package = root.path().join("lease-gone-task.zip");
    fs::write(&package, lease_gone_package()).expect("write package");
    let (member, other) = (instance_id(), instance_id());
    let device_key = member.min(other);
    let state = Arc::new(FakeState::default());
    state.physical_task_geometry.store(true, Ordering::Release);
    let clock = Arc::new(LapseClock::new(POLICY_NOW_UNIX_MS, Arc::clone(&state)));
    let host = Arc::new(
        RuntimeHost::start(
            config(&root)
                .with_runtime_clock(clock.clone())
                .with_scheduler(SchedulerConfig::default())
                .with_stuck_recovery(
                    [ALIAS, MEMBER_B]
                        .into_iter()
                        .map(|alias| {
                            (
                                alias.to_owned(),
                                InstanceStuckRecovery {
                                    enabled: false,
                                    cooldown_secs: 600,
                                },
                            )
                        })
                        .collect(),
                )
                .with_device_keys(BTreeMap::from([(member, device_key), (other, device_key)]))
                .with_device_group_names(BTreeMap::from([
                    (ALIAS.to_owned(), GROUP.to_owned()),
                    (MEMBER_B.to_owned(), GROUP.to_owned()),
                ])),
            Arc::new(FakeProvider::from_entries([
                (ALIAS.to_owned(), member, Arc::clone(&state)),
                (MEMBER_B.to_owned(), other, Arc::new(FakeState::default())),
            ])),
        )
        .expect("the device group's host"),
    );
    clock.sample_capacity_after_moves(host.capacity_sampler_for_test().expect("capacity owner"));
    clock.advance(0);
    let run = direct_request(&package, RESPONSE_DEADLINE_MS);
    let write_clock = Arc::clone(&clock);
    *state.input_hook.lock().expect("input hook") = Some(Box::new(move || {
        // Past the lease's end however long the run's start took: the lease lasts the response
        // deadline plus the reserve from its grant (or a renewal after a switch), both before the
        // tap, and the run's deadline plus the end grace is still ahead.
        write_clock.advance(RESPONSE_DEADLINE_MS + reserve_ms() + 1);
    }));
    let tick = Arc::new(Mutex::new(None));
    let (hook_host, hook_tick) = (Arc::clone(&host), Arc::clone(&tick));
    let ended = host
        .run_at_request_checkpoint_for_test(
            ContainedTaskCheckpointPoint::ExecutionEnded,
            run.request_id(),
            member,
            move |_| {
                let ticked = hook_host.expire_due_leases_for_test().is_ok();
                *hook_tick.lock().expect("the tick") = Some((
                    ticked,
                    expiries(&hook_host),
                    hook_host.fatal_error().expect("runtime health").is_none(),
                ));
            },
        )
        .expect("arm the end of the member's run's execution");

    let receipt = host
        .process_request_for_test(&run, ConnectionId::new(7_021).expect("connection"))
        .expect("the member's run's receipt");

    assert_eq!(ended.consumed(), 1, "the member's run's execution ended");
    drop(ended);
    assert_eq!(
        *tick.lock().expect("the tick"),
        Some((true, 0, true)),
        "the sweep left the lapsed lease to the running run"
    );
    assert_eq!(state.input_count.load(Ordering::Acquire), 1);
    assert_eq!(receipt.state(), RuntimeReceiptState::Denied, "{receipt:?}");
    assert_eq!(
        receipt.outcome().code().as_str(),
        RuntimeErrorCode::LeaseExpired.as_str(),
        "{receipt:?}"
    );
    assert!(
        !receipt.error_projection().expect("the run's failure").fatal,
        "{receipt:?}"
    );
    let terminals = request_terminals(&host, run.request_id());
    let [(_, Some(code))] = terminals.as_slice() else {
        panic!("one terminal with an outcome: {terminals:?}");
    };
    assert_eq!(code, DEADLINE_EXCEEDED);
    assert_eq!(expiries(&host), 0, "no lease lapsed into an expiry");
    assert_runtime_runs(&host);
    assert_fenced_once(&host, ALIAS, member);
    assert_eq!(status_fence(&host, MEMBER_B), None);
    clock.advance(SchedulerConfig::default().takeover_cooldown_ms + 1);
    let claim = host
        .request_host_claim_for_test(MEMBER_B, ClaimKind::SelfCheck)
        .expect("the other member's claim");
    let token = claim.granted.clone().unwrap_or_else(|| {
        panic!("the other member's claim is granted on the free device: {claim:?}")
    });
    assert_eq!(token.instance_id(), other);
    host.release_host_claim_for_test(&claim, &token)
        .expect("the claim's lease end");
    assert_runtime_runs(&host);
    let Ok(host) = Arc::try_unwrap(host) else {
        panic!("a hook still holds the host");
    };
    // The fence and the session it keeps are the fence's own paths', not this test's subject.
    let _closed = host.close();
}

/// Fix round 1 (V5; the review's M4): a run whose lease the sweep took past its deadline plus its
/// end grace, settled late, leaves the instance's new holder alone. The scheduled run waits after
/// its tap; in place of that wait the clock passes the bound, a sweep tick expires the lease and,
/// past the takeover cooldown, a client acquires the instance's lease and takes a frame (a
/// read-only observation's, which its input may name). Then the stuck run returns: it writes no
/// terminal, and its settlement ends the lease's record under the run's old token, a holder's own
/// end of a lease the scheduler no longer holds, which does nothing now (before, on an instance
/// that keeps its session, it forgot the session's input frames: the new holder's). The new
/// holder's tap on its frame then completes, and its release too; nothing latches.
#[test]
fn lease_gone_8_a_late_settlement_leaves_the_new_holders_frame_and_its_tap_completes() {
    let fixture = fixture();
    let admitted = fixture.admit();
    let lease_id = admitted.lease.lease_id();
    let bound = admitted.deadline_ms + END_GRACE_MS;
    let holder = ConnectionId::new(7_801).expect("the new holder's connection");
    let seen = Arc::new(Mutex::new(None));
    let (host, hook_seen) = (Arc::clone(&fixture.host), Arc::clone(&seen));
    fixture.clock.on_first_wait_after_input(Box::new(
        move |clock: &LapseClock, _asked: Duration| {
            clock.advance_to(bound + 1);
            host.expire_due_leases_for_test()
                .expect("a sweep tick past the bound");
            let expired = lease_records(&host, EventType::LeaseExpired, lease_id);
            clock.advance(SchedulerConfig::default().takeover_cooldown_ms + 1);
            let ids = IdentifierIssuer::new().expect("identifier issuer");
            let acquired = host
                .process_request_for_test(
                    &runtime_request(
                        &ids,
                        RuntimeOperation::acquire_lease(
                            ALIAS,
                            ids.mint_holder_id().expect("holder"),
                        ),
                    ),
                    holder,
                )
                .expect("the new holder's lease");
            let Some(RuntimeResult::LeaseGranted { token }) = acquired.result() else {
                panic!("the new holder's lease: {acquired:?}");
            };
            let token = token.clone();
            let observed = host
                .process_request_for_test(
                    &runtime_request(
                        &ids,
                        RuntimeOperation::ObserveReadonly {
                            instance_alias: ALIAS.to_owned(),
                        },
                    ),
                    ConnectionId::new(7_802).expect("connection"),
                )
                .expect("the new holder's frame");
            let Some(RuntimeResult::ReadonlyObservationCompleted { observation }) =
                observed.result()
            else {
                panic!("the observation: {observed:?}");
            };
            let frame = InputFrameReference {
                frame_id: observation
                    .artifact()
                    .frame_id
                    .expect("an observed frame has its id"),
                width: observation.width(),
                height: observation.height(),
            };
            *hook_seen.lock().expect("what the hook saw") = Some((expired, token, frame));
        },
    ));

    let error = fixture
        .host
        .run_scheduled_contained_task(&admitted.context, &admitted.request)
        .expect_err("the stuck run's lease is gone");

    let (expired, token, frame) = seen
        .lock()
        .expect("what the hook saw")
        .take()
        .expect("the hook ran");
    assert_eq!(
        expired, 1,
        "the sweep took the stuck run's lease past the bound"
    );
    assert!(!error.is_fatal(), "{error:?}");
    assert!(is_lease_gone(error.code()), "{error:?}");
    assert!(
        run_terminals(&fixture.host, admitted.context.run_id()).is_empty(),
        "the stuck run wrote no terminal"
    );
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let tap = fixture
        .host
        .process_request_for_test(
            &runtime_request(
                &ids,
                RuntimeOperation::Input {
                    token: token.clone(),
                    action: InputAction::Tap { x: 1, y: 0 },
                    frame: Some(frame),
                    named_application_id: None,
                },
            ),
            holder,
        )
        .expect("the new holder's tap");
    assert_eq!(tap.state(), RuntimeReceiptState::Completed, "{tap:?}");
    assert_eq!(
        fixture.device.input_count.load(Ordering::Acquire),
        2,
        "the stuck run's tap, then the new holder's"
    );
    let released = fixture
        .host
        .process_request_for_test(
            &runtime_request(&ids, RuntimeOperation::ReleaseLease { token }),
            holder,
        )
        .expect("the new holder's release");
    assert_eq!(
        released.state(),
        RuntimeReceiptState::Completed,
        "{released:?}"
    );
    assert_runtime_runs(&fixture.host);
    assert_eq!(status_fence(&fixture.host, ALIAS), None);
    fixture.close();
}

/// The CTX tests' host: `POLICY_INSTANCE_ALIAS` and `CTX_OTHER` (unavailable to the policy), both
/// device instances whose display is observed and that show their target page after their first
/// input, on a manual clock; the procedure bound at `bound`, a copy of the package at `named` and
/// another at `other_package`; the catalog active. Fix round 1 (V7): both instances are device
/// instances, no longer fixture simulations: a client's direct run of a fixture simulation is
/// refused at the request's door (`fixture_execution_scope_forbidden`, denied, before any claim or
/// frame), so `CTX_OTHER`'s run never took the frame `while_other_runs` waits for, and the test
/// waited out its bound; and a direct run needs a device instance whose display is observed.
struct CtxFixture {
    _root: TempDir,
    host: RuntimeHost,
    clock: Arc<ManualRuntimeClock>,
    scheduled: Arc<FakeState>,
    other: Arc<FakeState>,
    bound: PathBuf,
    named: PathBuf,
    other_package: PathBuf,
    facts: EvaluationFacts,
    log: Arc<DaemonLog>,
}

/// The fixture's procedure manifest, `procedure.observe` bound at `package`.
fn manifest_binding(package: &Path) -> ProcedureManifest {
    ProcedureManifest::new(
        [
            "procedure.observe",
            "procedure.observe-b",
            "procedure.detect",
        ]
        .map(|procedure_ref| {
            let binding = ProcedureBinding::new(
                procedure_ref,
                "operation.observe",
                vec!["after_observation".to_owned()],
            )
            .expect("procedure binding");
            if procedure_ref == "procedure.observe" {
                binding.with_package_path(package.to_string_lossy())
            } else {
                binding
            }
        }),
    )
    .expect("procedure manifest")
}

fn ctx_fixture() -> CtxFixture {
    let root = TempDir::new().expect("tempdir");
    let bytes = neutral_contained_task_package(true);
    let [bound, named, other_package] =
        ["ctx-bound.zip", "ctx-named.zip", "ctx-other.zip"].map(|name| {
            let path = root.path().join(name);
            fs::write(&path, &bytes).expect("write package");
            path
        });
    let [scheduled, other] = [(), ()].map(|()| {
        let state = Arc::new(FakeState::default());
        state.physical_task_geometry.store(true, Ordering::Release);
        state
            .transition_capture_after_input
            .store(true, Ordering::Release);
        state
    });
    let mut facts = policy_facts();
    let mut other_identity = facts.instances[0].clone();
    other_identity.instance_id = CTX_OTHER.to_owned();
    other_identity.available = false;
    facts.instances.push(other_identity);
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let log = Arc::new(DaemonLog::default());
    let host = RuntimeHost::start(
        config(&root)
            .with_runtime_clock(clock.clone())
            .with_policy_inputs(PolicyInputSnapshot::new(facts.clone(), policy_resources()))
            .with_procedure_manifest(manifest_binding(&bound))
            .with_daemon_reporter(log.clone()),
        Arc::new(FakeProvider::from_entries([
            (
                POLICY_INSTANCE_ALIAS.to_owned(),
                instance_id(),
                Arc::clone(&scheduled),
            ),
            (CTX_OTHER.to_owned(), instance_id(), Arc::clone(&other)),
        ])),
    )
    .expect("runtime host");
    host.activate_policy_catalog(&policy_sources(1))
        .expect("activate policy catalog");
    CtxFixture {
        _root: root,
        host,
        clock,
        scheduled,
        other,
        bound,
        named,
        other_package,
        facts,
        log,
    }
}

/// A scheduled run's request of the package at `package`.
fn request_at(package: &Path) -> ContainedTaskRequest {
    ContainedTaskRequest::new(package.to_string_lossy().into_owned()).expect("task request")
}

impl CtxFixture {
    /// Evaluates at `at` (the Runtime clock moved there first, capacity sampled there) and admits
    /// the scheduled instance's dispatch with `request`: its context, intent and reasons.
    fn admit(
        &self,
        at: u64,
        seed: u64,
        request: &ContainedTaskRequest,
    ) -> (Box<PolicyRunContext>, DispatchIntent, DecisionReasonChain) {
        advance_manual_clock_to(&self.clock, at);
        self.host
            .capacity_sampler_for_test()
            .expect("capacity owner")()
        .expect("capacity sample at the admission time");
        let cycle = self
            .host
            .evaluate_policy_cycle_with_test_inputs(
                &self.facts,
                &policy_resources(),
                EvaluationTime {
                    unix_ms: at,
                    monotonic_ms: at,
                },
                seed,
                PolicyTrigger::FactsChanged,
            )
            .expect("evaluate policy dispatch");
        let evaluation = cycle.evaluation.as_ref().expect("policy evaluation");
        let intent = evaluation
            .dispatch_intents
            .iter()
            .find(|intent| intent.instance_id == POLICY_INSTANCE_ALIAS)
            .unwrap_or_else(|| panic!("the scheduled instance's intent: {evaluation:#?}"))
            .clone();
        let reasons = evaluation
            .reason_chains
            .iter()
            .find(|chain| chain.id == intent.reason_chain_id)
            .expect("dispatch reason chain")
            .clone();
        record_policy_approval(&self.host, &intent);
        let PolicyDispatchAdmission::Granted { context } = self
            .host
            .admit_scheduled_policy_dispatch(
                &intent,
                &reasons,
                &policy_context(&self.host, &intent),
                request,
            )
            .expect("policy admission")
        else {
            panic!("expected a policy run context")
        };
        (context, intent, reasons)
    }

    /// The scheduled instance's device took no frame and no input.
    fn assert_untouched(&self) {
        assert_eq!(
            (
                self.scheduled.capture_count.load(Ordering::Acquire),
                self.scheduled.input_count.load(Ordering::Acquire),
            ),
            (0, 0),
            "no capture and no input"
        );
    }

    /// The refused run's failure is `code`, not fatal, the dispatch's lease released once,
    /// nothing latched and one warning of `code`, in the ledger and the daemon's log.
    fn assert_refused_alone(
        &self,
        error: &RuntimeHostError,
        context: &PolicyRunContext,
        code: &str,
    ) {
        assert_eq!(error.code(), code, "{error:?}");
        assert!(!error.is_fatal(), "{error:?}");
        self.assert_untouched();
        assert_eq!(
            lease_records(
                &self.host,
                EventType::LeaseReleased,
                context.lease_token().lease_id()
            ),
            1,
            "the dispatch's lease released once"
        );
        assert_runtime_runs(&self.host);
        assert_eq!(self.log.breaches(), vec![code.to_owned()]);
        assert_eq!(recorded_breaches(&self.host), vec![code.to_owned()]);
        let (_, settled) = settlement_of(&all_events(&self.host), context.run_id());
        assert_eq!(settled.outcome.code().as_str(), code);
        assert_eq!(settled.original_class, PolicyFailureClass::Recoverable);
    }
}

/// Runs `refused` while a direct run of `package` on `CTX_OTHER`, whose device is `other`, is
/// held at its first frame, then lets that run go on; the other run's receipt. The other run was
/// held for as long as `refused` ran: it is let go by the test, not by its bound. Fix round 1
/// (V7): when the other run takes no first frame within the bound, the failure names what that
/// run answered (its receipt, or its host's refusal), or that it had not answered either.
fn while_other_runs<T>(
    host: &RuntimeHost,
    other: &FakeState,
    package: &Path,
    refused: impl FnOnce() -> T,
) -> (T, RuntimeReceipt) {
    let (entered_tx, entered) = mpsc::channel::<()>();
    let (proceed_tx, proceed) = mpsc::channel::<()>();
    let (released_tx, released) = mpsc::channel::<bool>();
    let (answered_tx, answered) = mpsc::channel::<RuntimeHostResult<RuntimeReceipt>>();
    *other.capture_hook.lock().expect("capture hook") = Some(Box::new(move || {
        let _ = entered_tx.send(());
        let _ = released_tx.send(proceed.recv_timeout(GATE_WAIT).is_ok());
    }));
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let request = runtime_request(
        &ids,
        RuntimeOperation::run_contained_task(
            CTX_OTHER,
            ids.mint_holder_id().expect("holder"),
            request_at(package),
        ),
    );
    thread::scope(|scope| {
        scope.spawn(|| {
            let _ =
                answered_tx.send(host.process_request_for_test(
                    &request,
                    ConnectionId::new(7_301).expect("connection"),
                ));
        });
        if entered.recv_timeout(GATE_WAIT).is_err() {
            let answer = answered.recv_timeout(GATE_WAIT);
            panic!("the other instance's run took no first frame; it answered: {answer:?}");
        }
        let result = refused();
        proceed_tx.send(()).expect("the other run goes on");
        let receipt = answered
            .recv_timeout(GATE_WAIT)
            .expect("the other run answers")
            .expect("the other run's receipt");
        assert_eq!(
            released.recv_timeout(GATE_WAIT),
            Ok(true),
            "the other run was held while the refused run ran, and the test let it go"
        );
        (result, receipt)
    })
}

/// CTX tests 2 and 4 (X1, X2), the package path: the procedure is bound at one path and the
/// scheduled run's request names another. While a direct run of the other instance is held at its
/// first frame, the run is refused with `policy_run_identity_mismatch`, not fatal: its device took
/// no frame and no input, the dispatch's lease is released once, nothing latches, its settlement is
/// a `recoverable` failure of that code, and one warning of it is in the ledger and the daemon's
/// log. The other run then completes. With the binding put right (the procedure bound at the path
/// the request names), the same procedure's next dispatch, once its retry backoff passed, runs to
/// its end and settles; nothing more is told and nothing latches.
#[test]
fn ctx_2_a_package_path_mismatch_fails_only_its_run_and_the_next_dispatch_runs() {
    let fixture = ctx_fixture();
    let named = request_at(&fixture.named);
    let (context, _, _) = fixture.admit(POLICY_NOW_UNIX_MS, 7, &request_at(&fixture.bound));

    let (error, other_receipt) = while_other_runs(
        &fixture.host,
        &fixture.other,
        &fixture.other_package,
        || {
            fixture
                .host
                .run_scheduled_contained_task(&context, &named)
                .expect_err("the run is refused")
        },
    );

    fixture.assert_refused_alone(&error, &context, "policy_run_identity_mismatch");
    assert_completed_on_terminal(&other_receipt);

    fixture
        .host
        .replace_procedure_manifest_for_test(manifest_binding(&fixture.named))
        .expect("bind the procedure at the path the request names");
    let (observed_at, settled) = settlement_of(&all_events(&fixture.host), context.run_id());
    let rerun_at = settled
        .retry_at_unix_ms
        .unwrap_or(observed_at)
        .max(context.admission().activity.next_eligible_unix_ms);
    // The fixture task's trigger is an hourly clock or a fact this fixture never records, and
    // the first dispatch served this hour's occurrence: it is due again from the next one.
    let (next, _, _) = fixture.admit(rerun_at.max(POLICY_NOW_UNIX_MS + 3_600_000), 8, &named);
    let receipt = fixture
        .host
        .run_scheduled_contained_task(&next, &named)
        .expect("the next dispatch runs");
    assert_completed_on_terminal(&receipt);
    fixture
        .host
        .complete_scheduled_policy_run(&next, &receipt)
        .expect("the next dispatch settles");
    assert_eq!(fixture.log.breaches().len(), 1, "nothing more told");
    assert_runtime_runs(&fixture.host);
    fixture.host.close().expect("close host");
}

/// CTX test 3 (X1), the request: a scheduled run whose context carries another request than a
/// lease acquisition (its own request's identity, the operation a release of its lease) is refused
/// with `policy_run_request_invalid`, as in `ctx_2`: no frame, no input, its lease released once,
/// nothing latched, a `recoverable` settlement and one warning. Two checks have no test of their
/// own: `policy_run_lease_instance_mismatch` needs a lease token the admission did not grant
/// (whose settlement then cannot end the lease it did grant), and
/// `policy_run_execution_identity_mismatch` a registered instance that changes between two reads
/// of one run's preparation, with no hook for it. `policy_task_request_invalid` has its own (fix
/// round 1, V6, below).
#[test]
fn ctx_3_a_context_whose_request_acquires_no_lease_fails_only_its_run() {
    let fixture = ctx_fixture();
    let bound = request_at(&fixture.bound);
    let (context, intent, reasons) = fixture.admit(POLICY_NOW_UNIX_MS, 7, &bound);
    let mut request = serde_json::to_value(context.request()).expect("the dispatch's request");
    request["operation"] = serde_json::to_value(RuntimeOperation::ReleaseLease {
        token: context.lease_token().clone(),
    })
    .expect("another operation");
    let request: RuntimeRequest =
        serde_json::from_value(request).expect("the dispatch's request with another operation");
    let forged = PolicyRunContext::new(
        request,
        context.issued_correlation_id(),
        context.issued_run_id(),
        context.issued_task_id(),
        context.catalog().clone(),
        context.lease_token().clone(),
        context.admission().clone(),
        intent,
        reasons,
    )
    .expect("the context with another request");

    let error = fixture
        .host
        .run_scheduled_contained_task(&forged, &bound)
        .expect_err("the run is refused");

    fixture.assert_refused_alone(&error, &forged, "policy_run_request_invalid");
    fixture.host.close().expect("close host");
}

/// Fix round 1 (V6; the review's M5), CTX test 3, the run's own request: the request the policy
/// hands the scheduled run (its second argument) is decoded without a check, as serde builds it,
/// so it can carry a response time of 0, which a run's request does not take. Its package path is
/// the one the procedure's binding locates, so the path's check passes; the run's own request then
/// does not validate (`RuntimeRequest::new` refuses the response time), and the run is refused with
/// `policy_task_request_invalid`, as in `ctx_2`: no frame, no input, its lease released once,
/// nothing latched, a `recoverable` settlement and one warning.
#[test]
fn ctx_3_a_run_request_that_does_not_validate_fails_only_its_run() {
    let fixture = ctx_fixture();
    let (context, _, _) = fixture.admit(POLICY_NOW_UNIX_MS, 7, &request_at(&fixture.bound));
    let invalid: ContainedTaskRequest = serde_json::from_value(serde_json::json!({
        "package_path": fixture.bound.to_string_lossy(),
        "response_deadline_ms": 0,
    }))
    .expect("a run request with no response time, decoded unchecked");

    let error = fixture
        .host
        .run_scheduled_contained_task(&context, &invalid)
        .expect_err("the run is refused");

    fixture.assert_refused_alone(&error, &context, "policy_task_request_invalid");
    fixture.host.close().expect("close host");
}
