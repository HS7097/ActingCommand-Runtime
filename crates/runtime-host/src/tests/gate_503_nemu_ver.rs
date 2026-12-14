// SPDX-License-Identifier: AGPL-3.0-only

//! #503 NEMU-VER (0.12.123). Three runs of 12-03 in production: a paired open read
//! `MuMuManager version` again, the read answered something the Nemu input could not use within a
//! tenth of a second, the run failed `paired_backend_open_failed` with `capture_open_cause`
//! `manager_version_failed`, the capture's recovery ladder restarted the application and the task
//! waited out ten minutes. Required state (`contracts/device-binding.md`, "Backends"):
//!
//! - the version is the installation's: the registry reads it once per binding, before the
//!   binding's first paired open, keeps it, and a later paired open reads nothing; a rebinding
//!   drops it and the next paired open reads again;
//! - a read whose answer cannot be used, neither past its bound nor below the floor, is read
//!   again, three reads in all, one second and then two seconds apart on the Runtime clock;
//! - a version step that still fails ends as before, with its problem
//!   (`manager_version_problem`), the program's exit code and `attempts`;
//! - a read past its bound and a version below the floor are not read again.
//!
//! The registry is real; its `MuMuManager version` read is a script of answers as the device
//! layer's read gives them, its clock a manual Runtime clock, and its paired open a fake that
//! opens no device. Nothing runs `MuMuManager`, adb or the vendor library; nothing sleeps.

use super::gate_503_open_cause;
use super::gate_hs3 as hs3;
use super::*;
use actingcommand_contract::outcome::Outcome;
use actingcommand_device::{
    AdbConfig, CaptureBackendChoice, CaptureBackendConfig, CaptureOpenCause, DeviceTarget,
    DeviceWaitExpired, FrameMemoryBudget, MaaTouchConfig, ManagerVersionFailure,
    ManagerVersionProblem, MumuManagerVersion, NemuAppIndex, TouchBackendChoice,
    TouchBackendConfig, mumu_instance_port,
};
use actingcommand_execution_kernel::DiscoveredInstanceBinding;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::sync::Mutex;

const ALIAS: &str = "nemu-ver.instance";
const PACKAGE: &str = "neutral.application";
const MUMU_MANAGER: &str = "neutral-mumu-manager";
/// The MuMu index the instance is discovered at.
const INDEX: u16 = 6;
const PAIRED_OPEN_FAILED: &str = "paired_backend_open_failed";
/// The manual Runtime clock's start, in milliseconds.
const CLOCK_START_MS: u64 = 10_000;

/// A registration with Nemu touch and Nemu capture, bound through discovery to `INDEX` on its
/// base port (so the port check reads nothing), whose file names the application index (so no
/// application state is read): the only `MuMuManager` read of its paired open is the version's.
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
    .with_nemu_app_index(NemuAppIndex::try_from(0_u32).expect("index"))
    .expect("an index with Nemu touch")
}

/// A version the Nemu input accepts.
fn accepted() -> MumuManagerVersion {
    MumuManagerVersion::parse("6.5.7.0").expect("a four-part version")
}

/// The fake `MuMuManager version` read: each read is counted and answers the next failure of
/// `script`, then the accepted version.
fn scripted_reads(
    script: Vec<DeviceError>,
    reads: Arc<AtomicUsize>,
) -> impl Fn(&CaptureBackendConfig, Duration) -> DeviceResult<MumuManagerVersion> + Send + Sync + 'static
{
    let script = Mutex::new(VecDeque::from(script));
    move |_, _| {
        reads.fetch_add(1, Ordering::AcqRel);
        match script.lock().expect("version script").pop_front() {
            Some(failure) => Err(failure),
            None => Ok(accepted()),
        }
    }
}

/// A read whose answer the Nemu input cannot use for `problem`, as the device layer's read names
/// it.
fn unusable(problem: ManagerVersionProblem, exit_code: Option<i32>) -> DeviceError {
    DeviceError::fatal("fixture: MuMuManager version gave no usable answer")
        .with_manager_version_failure(ManagerVersionFailure::once(problem, exit_code))
}

/// The read past its bound, as the device layer's command run ends it.
fn past_its_bound() -> DeviceError {
    DeviceError::fatal("fixture: MuMuManager version timed out after its bound")
        .with_wait_expired(DeviceWaitExpired::Command)
        .with_manager_version_failure(ManagerVersionFailure::once(
            ManagerVersionProblem::Timeout,
            None,
        ))
}

/// One registry of `registration()` and what a test reads of it.
struct Bench {
    registry: ExecutionBackendRegistry,
    /// Every version read.
    reads: Arc<AtomicUsize>,
    /// The application index of every paired open the fake opener was handed.
    opened: hs3::Opened,
    /// The registry's Runtime clock.
    clock: Arc<ManualRuntimeClock>,
}

impl Bench {
    /// The registry whose version reads answer `script` and whose paired open fails with
    /// `hs3::no_device` once it is reached.
    fn new(script: Vec<DeviceError>) -> Self {
        let reads = Arc::new(AtomicUsize::new(0));
        let opened = hs3::Opened::default();
        let clock = Arc::new(ManualRuntimeClock::new(CLOCK_START_MS, CLOCK_START_MS));
        let registry = ExecutionBackendRegistry::new([registration()])
            .expect("registry")
            .with_manager_version_reader(scripted_reads(script, Arc::clone(&reads)))
            .with_runtime_clock(clock.clone())
            .with_nemu_session_opener(hs3::opener(Arc::clone(&opened), hs3::no_device));
        Self {
            registry,
            reads,
            opened,
            clock,
        }
    }

    fn reads(&self) -> usize {
        self.reads.load(Ordering::Acquire)
    }

    /// How long the registry's Runtime clock waited.
    fn waited_ms(&self) -> u64 {
        self.clock.monotonic_ms() - CLOCK_START_MS
    }
}

fn value(outcome: &Outcome, key: &str) -> Option<Value> {
    outcome.value(key).cloned()
}

/// The open's version step failed: named as before, with `problem`, `exit_code` and `attempts`,
/// and nothing opened.
fn assert_version_step(
    bench: &Bench,
    error: &DeviceError,
    cause: CaptureOpenCause,
    problem: ManagerVersionProblem,
    attempts: u32,
) {
    let failure = error
        .capture_open_failure()
        .expect("the version step names the failure");
    assert_eq!(failure.cause, cause, "{error:?}");
    assert!(failure.elapsed.is_some(), "the step's time: {error:?}");
    assert_eq!(failure.application_id.as_deref(), Some(PACKAGE));
    assert_eq!(failure.instance_index, Some(i64::from(INDEX)));
    let version = failure
        .manager_version
        .expect("the version step says which way it failed");
    assert_eq!(version.problem, problem, "{error:?}");
    assert_eq!(version.attempts, attempts, "{error:?}");
    assert!(
        hs3::opened_indices(&bench.opened).is_empty(),
        "nothing opens after a version step that fails"
    );
}

// ---- 1. A read that fails and then answers: the run goes on, nothing failed is recorded.

/// The paired device of the fake provider's instance: its paired open goes through a real
/// registry entry, whose fake open marks the open done; the fake provider's own backends then
/// serve the session (a test opens no device).
struct Paired {
    registry: ExecutionBackendRegistry,
    opened: Arc<AtomicBool>,
}

impl FakePairedDevice for Paired {
    fn open(&self, instance_alias: &str, memory: Option<&FrameMemoryBudget>) -> DeviceResult<()> {
        self.opened.store(false, Ordering::Release);
        match self.registry.open_nemu_session(instance_alias, memory) {
            Ok(_) => Ok(()),
            Err(_) if self.opened.swap(false, Ordering::AcqRel) => Ok(()),
            Err(failure) => Err(failure),
        }
    }

    fn switch(
        &self,
        instance_alias: &str,
        touch: TouchBackendChoice,
        capture: CaptureBackendChoice,
    ) -> DeviceResult<Option<u32>> {
        self.registry
            .switch_instance_backends(instance_alias, touch, capture)
    }

    fn resolved_index(&self, instance_alias: &str) -> Option<u32> {
        self.registry.resolved_nemu_app_index(instance_alias)
    }

    fn application(&self, _action: ApplicationLifecycleAction) {}

    fn capture(&self) -> DeviceResult<()> {
        Ok(())
    }
}

// The binding's first version read answers output that is not JSON, the second a version the
// input accepts: a person's read-only capture completes, its paired open having read twice, one
// second apart on the Runtime clock, and no record of the request is a failed paired open; the
// Runtime keeps running.
#[test]
fn nemu_ver_1_a_read_that_fails_then_answers_lets_the_capture_complete_with_no_failure() {
    let reads = Arc::new(AtomicUsize::new(0));
    let clock = Arc::new(ManualRuntimeClock::new(CLOCK_START_MS, CLOCK_START_MS));
    let opened = Arc::new(AtomicBool::new(false));
    let opens = Arc::new(AtomicUsize::new(0));
    let marked = Arc::clone(&opened);
    let counted = Arc::clone(&opens);
    let registry = ExecutionBackendRegistry::new([registration()])
        .expect("registry")
        .with_manager_version_reader(scripted_reads(
            vec![unusable(ManagerVersionProblem::JsonInvalid, None)],
            Arc::clone(&reads),
        ))
        .with_runtime_clock(clock.clone())
        .with_nemu_session_opener(move |_, _, _, _| {
            counted.fetch_add(1, Ordering::AcqRel);
            marked.store(true, Ordering::Release);
            Err(DeviceError::fatal(
                "fixture paired open: the fake provider's backends serve it",
            ))
        });
    let root = TempDir::new().expect("tempdir");
    let state = Arc::new(FakeState::default());
    let host = RuntimeHost::start(
        config(&root),
        Arc::new(FakeProvider::one(ALIAS, instance_id(), Arc::clone(&state))),
    )
    .expect("runtime host");
    *state.paired.lock().expect("fake paired device") = Some(Arc::new(Paired { registry, opened }));
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let request = runtime_request(
        &ids,
        RuntimeOperation::ObserveReadonly {
            instance_alias: ALIAS.to_owned(),
        },
    );

    let receipt = host
        .process_request_for_test(&request, ConnectionId::new(5031).expect("connection"))
        .expect("read-only capture receipt");

    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    assert_eq!(reads.load(Ordering::Acquire), 2, "read again once");
    assert_eq!(
        clock.monotonic_ms() - CLOCK_START_MS,
        1_000,
        "one second on the Runtime clock between the reads"
    );
    assert!(
        opens.load(Ordering::Acquire) >= 1,
        "the paired open went on"
    );
    let failed = host
        .query_persisted_events_for_test(EventQuery {
            request_id: Some(request.request_id()),
            ..EventQuery::default()
        })
        .expect("events of the request")
        .iter()
        .filter_map(|event| event.payload().outcome())
        .filter(|outcome| outcome.code().as_str() == PAIRED_OPEN_FAILED)
        .cloned()
        .collect::<Vec<_>>();
    assert!(failed.is_empty(), "no failed paired open: {failed:?}");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// ---- 2. Three reads that cannot be used: the open fails as before, saying which way.

// Each read exits with an error (exit code 3): three reads, one and two seconds apart, then the
// step fails `manager_version_failed` with `exit_nonzero`, the exit code and `attempts` 3, and
// nothing opens. The host's record of the failed open carries them; nothing is kept, so the
// next paired open reads again.
#[test]
fn nemu_ver_2_three_reads_that_cannot_be_used_fail_naming_the_problem_and_the_attempts() {
    let exited = || unusable(ManagerVersionProblem::ExitNonzero, Some(3));
    let bench = Bench::new(vec![exited(), exited(), exited(), exited()]);

    let error = hs3::open_fails(&bench.registry, ALIAS);

    assert_version_step(
        &bench,
        &error,
        CaptureOpenCause::ManagerVersionFailed,
        ManagerVersionProblem::ExitNonzero,
        3,
    );
    assert_eq!(
        error
            .capture_open_failure()
            .and_then(|failure| failure.manager_version)
            .and_then(|version| version.exit_code),
        Some(3)
    );
    assert_eq!(bench.reads(), 3);
    assert_eq!(bench.waited_ms(), 3_000, "one second, then two");

    let outcome = gate_503_open_cause::recorded(error);
    assert_eq!(
        value(&outcome, "capture_open_cause"),
        Some(json!("manager_version_failed")),
        "{outcome}"
    );
    assert_eq!(
        value(&outcome, "manager_version_problem"),
        Some(json!("exit_nonzero")),
        "{outcome}"
    );
    assert_eq!(value(&outcome, "exit_code"), Some(json!(3)), "{outcome}");
    assert_eq!(value(&outcome, "attempts"), Some(json!(3)), "{outcome}");

    // A failed version step keeps nothing: the next paired open reads again (its first read
    // answers the script's fourth failure, the second the accepted version).
    hs3::open_fails(&bench.registry, ALIAS);
    assert_eq!(bench.reads(), 5);
    assert_eq!(hs3::opened_indices(&bench.opened), vec![0]);
}

// ---- 3. Once per binding.

// The binding's version read once, every later paired open reads nothing and opens.
#[test]
fn nemu_ver_3_a_binding_that_read_its_version_reopens_without_reading_it() {
    let bench = Bench::new(Vec::new());

    for _ in 0..3 {
        hs3::open_fails(&bench.registry, ALIAS);
    }

    assert_eq!(bench.reads(), 1, "one version read for three paired opens");
    assert_eq!(hs3::opened_indices(&bench.opened), vec![0, 0, 0]);
    assert_eq!(bench.waited_ms(), 0);
}

// ---- 4. A rebinding reads again.

// An emulator start rebinds the instance: the next paired open reads the version again, and the
// one after it reads nothing.
#[test]
fn nemu_ver_4_a_rebinding_drops_the_version_and_the_next_open_reads_it_again() {
    let bench = Bench::new(Vec::new());
    hs3::open_fails(&bench.registry, ALIAS);
    assert_eq!(bench.reads(), 1);

    bench
        .registry
        .rebind_discovered_endpoint(ALIAS, Some(mumu_instance_port(INDEX).expect("base port")))
        .expect("rebind after a start");
    hs3::open_fails(&bench.registry, ALIAS);
    hs3::open_fails(&bench.registry, ALIAS);

    assert_eq!(bench.reads(), 2, "read again once after the rebinding");
    assert_eq!(hs3::opened_indices(&bench.opened), vec![0, 0, 0]);
}

// ---- 5 and 6. Not read again.

// A version below the floor is not read again: one read, no wait, `manager_version_failed` with
// `below_minimum` and `attempts` 1.
#[test]
fn nemu_ver_5_a_version_below_the_floor_is_not_read_again() {
    let bench = Bench::new(vec![unusable(ManagerVersionProblem::BelowMinimum, None)]);

    let error = hs3::open_fails(&bench.registry, ALIAS);

    assert_version_step(
        &bench,
        &error,
        CaptureOpenCause::ManagerVersionFailed,
        ManagerVersionProblem::BelowMinimum,
        1,
    );
    assert_eq!(bench.reads(), 1);
    assert_eq!(bench.waited_ms(), 0);
}

// A read past its bound is not read again: one read, no wait, `manager_version_timeout` with
// `timeout` and `attempts` 1.
#[test]
fn nemu_ver_6_a_read_past_its_bound_is_not_read_again() {
    let bench = Bench::new(vec![past_its_bound()]);

    let error = hs3::open_fails(&bench.registry, ALIAS);

    assert_version_step(
        &bench,
        &error,
        CaptureOpenCause::ManagerVersionTimeout,
        ManagerVersionProblem::Timeout,
        1,
    );
    assert_eq!(bench.reads(), 1);
    assert_eq!(bench.waited_ms(), 0);
    let outcome = gate_503_open_cause::recorded(error);
    assert_eq!(
        value(&outcome, "capture_open_cause"),
        Some(json!("manager_version_timeout")),
        "{outcome}"
    );
    assert_eq!(
        value(&outcome, "manager_version_problem"),
        Some(json!("timeout")),
        "{outcome}"
    );
    assert_eq!(value(&outcome, "attempts"), Some(json!(1)), "{outcome}");
    assert_eq!(value(&outcome, "exit_code"), None, "{outcome}");
}
