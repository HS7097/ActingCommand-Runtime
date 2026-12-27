// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #382 A-4, apps key 6 "Policy cycle (#369, #372)" (test plan v2.2 §3.7 row A-4,
// test-ci-plan.md:202; inventory-apps.md key 6 and gaps G5, G6; APPS-I7, the actingd cycle
// harness). Wave-17 ruling 11: G5 row 1 cannot occur (the evaluator selects at most one intent per
// instance per round) and is not written; G5 rows 2-3 and G6a are written here; G6b is not written
// in 0.12 (no admission hook is defined). Every expected value comes from the cited requirement,
// not from what the code does today.
//
// G5 row 2: in one cycle a scheduled run on instance A fails, and instance B's intent in the same
// cycle still runs (model-369-queue v3.1 §3.3 W-1 "After a failed run (review M-6)": "Other
// instances' intents still run"; §7 S4 test; test plan A-4 "另一实例照常").
// G5 row 3: `failed_runs` makes the driver evaluate again at once, and that evaluation defers the
// instance its ladder holds after the failed run's lease hand-off with `dispatch_instance_held`
// and writes nothing for it (model-369-queue v3.1 §3.3 W-1, §6 steps 1-3; test plan A-4
// "failed_runs 立即重评时把被持有的实例按 dispatch_instance_held 延期").
// G6a: when the cycle's budget runs out, the intents not yet attempted are reported in
// `actingd policy_cycle_yielded attempted=<i> remaining=<N>` and write no ledger fact, and the
// first intent is always attempted (test plan A-4 G6 "预算让出时未尝试的意图记进
// policy_cycle_yielded … remaining=N"; inventory-apps G6; Workflow #191 A1, "Every cycle attempts
// its first intent"). The budget is read through the seam `execute_policy_cycle_with`.
//
// The harness (APPS-I7): actingd's own cycle (`initialize_policy`, `execute_policy_cycle`, the
// driver's `apply_policy_cycle_result`) against an in-process Runtime on a manual Runtime clock
// and fake physical devices, with the policy bootstrap of a configuration that names no catalog
// (composer mode, contracts/standard-pack-schedule.md): the Runtime composes the rules from the
// `schedule.json` of the one game root below its standard-pack root and runs each rule's package
// from there. The rules are the task of contracts/scheduling/examples/catalog-a in that file's
// form (tests/support/standard_pack_schedule.rs). Every wait returns as soon as its message
// arrives; `GATE_WAIT` only bounds a broken run.

use super::schedule_fixture::{
    bundle, pool, producing, rule, schedule_with_pools, write_json, write_route_package,
};
use super::*;
use actingcommand_contract::{
    ApplicationLifecycleAction, BackendOpenEntry, CaptureGeometryObservation, EventPayload,
    EventType, FencedWrite, IdentifierIssuer, InstanceId, InstanceStuckRecovery, LeaseId,
    PolicyPayload,
};
use actingcommand_device::{
    CaptureBackend, DeviceCloseAuthority, DeviceError, DeviceResourceCloseOutcome, DeviceResult,
    Frame, FrameMemoryBudget, InputBackend, OpenedBackend,
};
use actingcommand_ledger::{GlobalLedger, GlobalLedgerEvidenceConfig, PersistedEvent};
use actingcommand_policy::{
    EvaluationFacts, EvaluationResources, HostResourceSnapshot, InstanceSnapshot,
    PoolValueSnapshot, STANDARD_PACK_OPERATION_ID, SchedulingDecisionState,
};
use actingcommand_runtime_host::{
    ExecutionBackendProvider, ForegroundApplicationObservation, PolicyInputSnapshot,
    ResolvedExecutionInstance, RuntimeClock, RuntimeClockSample, RuntimeHostConfig,
    RuntimeHostResult,
};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use tempfile::TempDir;

const GATE_WAIT: Duration = Duration::from_secs(120);
// The runtime-host policy fixtures' instant, 2023-11-14 12:00 UTC: inside catalog-a's activity
// windows (08:00-22:00 UTC), at an occurrence of its hourly clock trigger.
const POLICY_NOW_UNIX_MS: u64 = 1_699_963_200_000;
const SALT: &[u8] = b"gate-382-a4-salt";
const GAME: &str = "neutral";
// The game root's return-home package of instance A's server, the ladder's first rung.
const RETURN_HOME: &str = "neutral.cycle.return-home";
// The screen of the packages and of the frames (c4_support::page_frame).
const SCREEN: (u32, u32) = (16, 9);
// The first pixel of each page the packages recognize (c4_support::page_frame).
const HOME: [u8; 3] = [255, 0, 0];
const TERMINAL: [u8; 3] = [0, 0, 255];

// One configured instance: its alias, its static identity, the rule composed for it with the
// rule's package and pool, and its fake device's serial.
struct Fixture {
    alias: &'static str,
    server: &'static str,
    host: &'static str,
    task: &'static str,
    package: &'static str,
    pool: &'static str,
    serial: &'static str,
}

// Two servers of the one game, so each instance has a rule and a package of its own. The rules are
// alike but for their ids: both are judged by one net benefit, so the instances take turns, and of
// two never dispatched the one of the smaller alias goes first. A's intent is the first cycle's
// first.
static INSTANCES: [Fixture; 2] = [
    Fixture {
        alias: "fixture-instance-a",
        server: "test",
        host: "fixture-host-a",
        task: "fixture.observe",
        package: "neutral.cycle.task",
        pool: "fixture-pool-a",
        serial: "TESTSERIAL0001",
    },
    Fixture {
        alias: "fixture-instance-b",
        server: "test-b",
        host: "fixture-host-b",
        task: "fixture.observe-b",
        package: "neutral.cycle.task-b",
        pool: "fixture-pool-b",
        serial: "TESTSERIAL0002",
    },
];

// The Runtime clock (HOST-I2, EXEC-I3): its wall time moves 1 ms at every reading, so records keep
// strictly increasing times; its monotonic time moves only by the contained-task kernel's waits
// (`pause`), which return at once. It never reads the wall clock.
pub(super) struct CycleClock {
    unix_ms: AtomicU64,
    monotonic_ms: AtomicU64,
}

impl RuntimeClock for CycleClock {
    fn sample(&self) -> RuntimeHostResult<RuntimeClockSample> {
        Ok(RuntimeClockSample {
            unix_ms: self.unix_ms.fetch_add(1, Ordering::SeqCst) + 1,
            monotonic_ms: self.monotonic_ms.load(Ordering::SeqCst),
        })
    }

    fn pause(&self, duration: Duration) {
        let duration_ms = duration.as_nanos().div_ceil(1_000_000);
        self.monotonic_ms.fetch_add(
            u64::try_from(duration_ms).unwrap_or(u64::MAX),
            Ordering::SeqCst,
        );
    }
}

impl CycleClock {
    // The wall time of the last reading, taking none: the driver's own clock reading.
    pub(super) fn now_unix_ms(&self) -> u64 {
        self.unix_ms.load(Ordering::SeqCst)
    }

    // Moves the wall time on to `unix_ms`, never back, as the daemon's clock gets there while
    // the driver waits. The monotonic time, and with it every lease, does not move.
    pub(super) fn advance_to(&self, unix_ms: u64) {
        self.unix_ms.fetch_max(unix_ms, Ordering::SeqCst);
    }
}

// What a fake device shows.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Screen {
    // `home` at every capture: a tap never opens `terminal`, so a run fails
    // `page_confirmation_failed`.
    Stuck,
    // `home` until the device's first tap, `terminal` from then on: a run completes.
    Opens,
}

// The taps a fake device saw: how many, the lease of the first, and whether its hold was taken.
#[derive(Default)]
struct Taps {
    count: usize,
    first_lease: Option<LeaseId>,
    held: bool,
}

// Row 3's hold: the first tap under a lease other than the device's first tap's lease (a rung run
// on the ladder's key, model-369 §6 step 3) reports itself on `reached` and waits for `release`.
// Until then the ladder holds its key.
pub(super) struct Hold {
    reached: Mutex<mpsc::Sender<()>>,
    release: Mutex<mpsc::Receiver<()>>,
}

impl Hold {
    fn wait(&self) -> DeviceResult<()> {
        self.reached
            .lock()
            .map_err(|_| DeviceError::fatal("hold signal poisoned"))?
            .send(())
            .map_err(|_| DeviceError::fatal("the test no longer waits for the hold"))?;
        self.release
            .lock()
            .map_err(|_| DeviceError::fatal("hold release poisoned"))?
            .recv_timeout(GATE_WAIT)
            .map_err(|_| DeviceError::fatal("the test did not release the hold"))
    }
}

// A fake physical device; its sessions share its state.
struct Device {
    instance_id: InstanceId,
    serial: &'static str,
    screen: Screen,
    taps: Mutex<Taps>,
    hold: Option<Hold>,
}

impl Device {
    fn frame(&self) -> DeviceResult<Frame> {
        let opened = self.screen == Screen::Opens
            && self
                .taps
                .lock()
                .map_err(|_| DeviceError::fatal("fake device state poisoned"))?
                .count
                > 0;
        crate::c4_support::page_frame(if opened { TERMINAL } else { HOME })
    }

    fn tap(&self, witness: &FencedWrite) -> DeviceResult<()> {
        let lease = witness.token().lease_id();
        let hold = {
            let mut taps = self
                .taps
                .lock()
                .map_err(|_| DeviceError::fatal("fake device state poisoned"))?;
            taps.count += 1;
            let first = *taps.first_lease.get_or_insert(lease);
            let hold = first != lease && !taps.held;
            taps.held |= hold;
            hold
        };
        match &self.hold {
            Some(point) if hold => point.wait(),
            _ => Ok(()),
        }
    }
}

struct DeviceInput(Arc<Device>);

impl InputBackend for DeviceInput {
    fn tap(&mut self, witness: &FencedWrite, _x: i32, _y: i32) -> DeviceResult<()> {
        self.0.tap(witness)
    }

    fn long_tap(
        &mut self,
        _witness: &FencedWrite,
        _x: i32,
        _y: i32,
        _duration_ms: u64,
    ) -> DeviceResult<()> {
        Ok(())
    }

    fn swipe(
        &mut self,
        _witness: &FencedWrite,
        _x1: i32,
        _y1: i32,
        _x2: i32,
        _y2: i32,
        _duration_ms: u64,
    ) -> DeviceResult<()> {
        Ok(())
    }

    fn key(&mut self, _witness: &FencedWrite, _key: &str) -> DeviceResult<()> {
        Ok(())
    }

    fn text(&mut self, _witness: &FencedWrite, _text: &str) -> DeviceResult<()> {
        Ok(())
    }

    fn reset(&mut self, _witness: &FencedWrite) -> DeviceResult<()> {
        Ok(())
    }

    fn close_once(
        &mut self,
        _authority: DeviceCloseAuthority,
    ) -> DeviceResult<DeviceResourceCloseOutcome> {
        Ok(DeviceResourceCloseOutcome::confirmed(0))
    }
}

struct DeviceCapture(Arc<Device>);

impl CaptureBackend for DeviceCapture {
    fn capture(&mut self) -> DeviceResult<Frame> {
        self.0.frame()
    }

    fn observe_geometry(
        &mut self,
        _deadline: std::time::Instant,
    ) -> DeviceResult<CaptureGeometryObservation> {
        // The same 16x9 extent as the frames.
        Ok(crate::c4_support::physical_geometry_16x9(self.0.serial))
    }

    fn close_once(
        &mut self,
        _authority: DeviceCloseAuthority,
    ) -> DeviceResult<DeviceResourceCloseOutcome> {
        Ok(DeviceResourceCloseOutcome::confirmed(0))
    }
}

// The fake physical instances by alias. The assigned application is always in the foreground;
// application control is never asked for.
struct CycleProvider(BTreeMap<String, Arc<Device>>);

impl CycleProvider {
    fn device(&self, instance_alias: &str) -> DeviceResult<Arc<Device>> {
        self.0
            .get(instance_alias)
            .cloned()
            .ok_or_else(|| DeviceError::fatal("unknown fake instance"))
    }
}

impl ExecutionBackendProvider for CycleProvider {
    fn instance_aliases(&self) -> Vec<String> {
        self.0.keys().cloned().collect()
    }

    fn resolve(&self, instance_alias: &str) -> Option<ResolvedExecutionInstance> {
        self.0
            .get(instance_alias)
            .map(|device| ResolvedExecutionInstance::new(device.instance_id, device.serial))
    }

    fn open_input(
        &self,
        instance_alias: &str,
    ) -> DeviceResult<OpenedBackend<Box<dyn InputBackend>>> {
        let input: Box<dyn InputBackend> = Box::new(DeviceInput(self.device(instance_alias)?));
        Ok(OpenedBackend::unobserved(input, BackendOpenEntry::Input))
    }

    fn open_capture(
        &self,
        instance_alias: &str,
        _memory: Option<&FrameMemoryBudget>,
    ) -> DeviceResult<OpenedBackend<Box<dyn CaptureBackend>>> {
        let capture: Box<dyn CaptureBackend> =
            Box::new(DeviceCapture(self.device(instance_alias)?));
        Ok(OpenedBackend::unobserved(
            capture,
            BackendOpenEntry::Capture,
        ))
    }

    fn observe_foreground_application(
        &self,
        _instance_alias: &str,
    ) -> DeviceResult<ForegroundApplicationObservation> {
        Ok(crate::c4_support::neutral_foreground())
    }

    fn control_application(
        &self,
        _witness: &FencedWrite,
        _instance_alias: &str,
        _action: ApplicationLifecycleAction,
    ) -> DeviceResult<()> {
        Err(DeviceError::fatal(
            "the fake device controls no application",
        ))
    }
}

// The game root below `packs`, as the standard packs are placed: `bundle.json`, `schedule.json`
// with one rule for each of `instances` (instance B's only with B), whose package takes one click
// from `home` to `terminal` and which produces into the instance's own pool, and the packages. With
// `ladder` the bundle also names the return-home package of instance A's server, of the same click.
fn place_game_root(packs: &Path, instances: &[Fixture], ladder: bool) {
    let game = packs.join(GAME);
    let home = instances
        .iter()
        .take(usize::from(ladder))
        .map(|instance| (RETURN_HOME, instance.server))
        .collect::<Vec<_>>();
    let mut listed = Vec::new();
    for (package, server) in instances
        .iter()
        .map(|instance| (instance.package, instance.server))
        .chain(home.iter().copied())
    {
        write_route_package(&game.join(package), package, (GAME, server), SCREEN);
        listed.push(bundle(GAME, server, &[package])["packs"][0].clone());
    }
    let mut index = bundle(GAME, instances[0].server, &[]);
    index["packs"] = Value::Array(listed);
    index["maintenance"] = home
        .iter()
        .map(|(package, server)| {
            json!({"package_id": package, "server": server, "uses": ["return_home"]})
        })
        .collect::<Value>();
    write_json(&game.join("bundle.json"), &index);
    let rules = instances
        .iter()
        .map(|instance| producing(rule(instance.task, instance.package, false), instance.pool))
        .collect::<Vec<_>>();
    let pools = instances
        .iter()
        .map(|instance| pool(instance.pool, instance.server))
        .collect::<Vec<_>>();
    write_json(
        &game.join("schedule.json"),
        &schedule_with_pools(&rules, &pools),
    );
}

fn facts(instances: &[Fixture]) -> EvaluationFacts {
    EvaluationFacts {
        ledger_position: 0,
        fact_snapshot_id: "snapshot:gate-382-a4".to_owned(),
        facts: Vec::new(),
        outcomes: Vec::new(),
        tasks: Vec::new(),
        instances: instances
            .iter()
            .map(|instance| InstanceSnapshot {
                instance_id: instance.alias.to_owned(),
                server_id: instance.server.to_owned(),
                game_id: GAME.to_owned(),
                host_id: instance.host.to_owned(),
                available: true,
                capability_operation_ids: vec![STANDARD_PACK_OPERATION_ID.to_owned()],
                preferred_task_ids: Vec::new(),
            })
            .collect(),
        priority_offsets: Vec::new(),
    }
}

fn resources(instances: &[Fixture]) -> EvaluationResources {
    EvaluationResources {
        pools: instances
            .iter()
            .map(|instance| PoolValueSnapshot {
                pool_id: instance.pool.to_owned(),
                value: 10,
                observed_at_unix_ms: POLICY_NOW_UNIX_MS,
            })
            .collect(),
        hosts: instances
            .iter()
            .map(|instance| HostResourceSnapshot {
                host_id: instance.host.to_owned(),
                cpu_available_milli: 1_000,
                gpu_available_milli: 1_000,
                io_available_milli: 1_000,
                host_responsiveness_basis_points: 10_000,
                third_party_pressure_basis_points: 0,
                heavy_dispatch_limit: 1,
                active_heavy_dispatches: 0,
                heavy_threshold_milli: actingcommand_policy::DEFAULT_HEAVY_THRESHOLD_MILLI,
            })
            .collect(),
    }
}

// Starts the in-process Runtime on one fake device per screen (instance A, then B) with what
// actingd's configuration assembles in composer mode (config.rs: the policy inputs, the
// standard-pack root, the scheduler workbench on, and a bootstrap that names no catalog, approval
// or scheduled task). Its first policy cycle composes and activates the rules of the game root
// placed here. The first device takes `hold`. With `ladder` each instance keeps its default stuck
// recovery (`recovery_ladder.enabled`) and the game root names a return-home package, the ladder's
// first rung; without it stuck recovery is off for every instance. It also hands back the
// Runtime's clock.
pub(super) fn start(
    root: &Path,
    screens: &[Screen],
    hold: Option<Hold>,
    ladder: bool,
) -> (RuntimeHost, PolicyBootstrap, Arc<CycleClock>) {
    start_with(root, screens, hold, ladder, |config| config)
}

// `start`, with the Runtime's configuration passed through `configure` last (Workflow #427-A fix 1:
// a configuration manifest).
pub(super) fn start_with(
    root: &Path,
    screens: &[Screen],
    mut hold: Option<Hold>,
    ladder: bool,
    configure: impl FnOnce(RuntimeHostConfig) -> RuntimeHostConfig,
) -> (RuntimeHost, PolicyBootstrap, Arc<CycleClock>) {
    let instances = &INSTANCES[..screens.len()];
    let packs = root.join("packages");
    place_game_root(&packs, instances, ladder);
    let clock = Arc::new(CycleClock {
        unix_ms: AtomicU64::new(POLICY_NOW_UNIX_MS),
        monotonic_ms: AtomicU64::new(0),
    });
    let mut config = RuntimeHostConfig::new(root, SALT)
        .with_runtime_clock(clock.clone())
        .with_policy_inputs(PolicyInputSnapshot::new(
            facts(instances),
            resources(instances),
        ))
        .with_standard_packs_root(Some(packs))
        .with_standard_pack_schedule(true);
    if !ladder {
        config = config.with_stuck_recovery(
            instances
                .iter()
                .map(|instance| {
                    (
                        instance.alias.to_owned(),
                        InstanceStuckRecovery {
                            enabled: false,
                            cooldown_secs: 600,
                        },
                    )
                })
                .collect(),
        );
    }
    let issuer = IdentifierIssuer::new().expect("identifier issuer");
    let devices = instances
        .iter()
        .zip(screens)
        .map(|(instance, screen)| {
            let device = Device {
                instance_id: *issuer.mint_instance_id().expect("instance id").transport(),
                serial: instance.serial,
                screen: *screen,
                taps: Mutex::default(),
                hold: hold.take(),
            };
            (instance.alias.to_owned(), Arc::new(device))
        })
        .collect();
    let host = RuntimeHost::start(configure(config), Arc::new(CycleProvider(devices)))
        .expect("the in-process Runtime starts");
    let policy = PolicyBootstrap {
        catalog_approval_ids: Vec::new(),
        catalog: None,
        catalog_transition: None,
        scheduled_tasks: BTreeMap::new(),
        cadence: PolicyCadence::default(),
    };
    (host, policy, clock)
}

// The ledger's records as a read-only reader sees them now, each authenticated. The tests read
// records only: the runs' frame material is not read, so the reader never asks for it.
pub(super) fn ledger_events(root: &Path) -> Vec<PersistedEvent> {
    GlobalLedger::open_evidence(
        GlobalLedgerEvidenceConfig::new(root).sqlite_material_not_read(),
        |_| None,
    )
    .expect("the ledger opens read-only")
    .events()
    .to_vec()
}

// The policy dispatch records (intent, admitted, rejected, completed) of one decision.
pub(super) fn dispatch_records<'a>(
    events: &'a [PersistedEvent],
    decision_id: &str,
) -> Vec<&'a PersistedEvent> {
    events
        .iter()
        .filter(|event| match event.payload() {
            EventPayload::Policy(
                PolicyPayload::DispatchIntent(payload)
                | PolicyPayload::DispatchAdmitted(payload)
                | PolicyPayload::DispatchRejected(payload)
                | PolicyPayload::DispatchCompleted(payload),
            ) => payload.decision_id() == decision_id,
            _ => false,
        })
        .collect()
}

// The record of one decision of `event_type`.
pub(super) fn dispatch_record<'a>(
    events: &'a [PersistedEvent],
    decision_id: &str,
    event_type: EventType,
) -> Option<&'a PersistedEvent> {
    dispatch_records(events, decision_id)
        .into_iter()
        .find(|event| event.event_type() == event_type)
}

// The run a decision's intent opened.
pub(super) fn run_of(events: &[PersistedEvent], decision_id: &str) -> RunId {
    dispatch_record(events, decision_id, EventType::PolicyDispatchIntent)
        .and_then(|event| event.links().run_id().copied())
        .unwrap_or_else(|| panic!("the run of decision {decision_id}"))
}

// The records of one run, in ledger order.
pub(super) fn run_records(events: &[PersistedEvent], run_id: RunId) -> Vec<&PersistedEvent> {
    events
        .iter()
        .filter(|event| event.links().run_id() == Some(&run_id))
        .collect()
}

// G5 row 2 (apps key 6): instance A's intent is the cycle's first and its scheduled run fails;
// instance B's intent, after it in the same cycle, is still written, admitted and run to its
// completion (model-369 W-1, review M-6: "Other instances' intents still run").
#[test]
fn gate_382_a4_g5_a_failed_run_leaves_the_other_instances_intent_to_run_in_the_same_cycle() {
    let root = TempDir::new().expect("tempdir");
    let (host, policy, _clock) = start(root.path(), &[Screen::Stuck, Screen::Opens], None, false);

    let execution = initialize_policy(&host, &policy).expect("the cycle runs");
    let pending = &execution.cycle.pending_dispatch_intents;
    assert_eq!(
        pending
            .iter()
            .map(|intent| intent.instance_id.as_str())
            .collect::<Vec<_>>(),
        [INSTANCES[0].alias, INSTANCES[1].alias],
        "one intent per instance, A's first"
    );
    let (failed, other) = (&pending[0].decision_id, &pending[1].decision_id);

    let events = ledger_events(root.path());
    let failed_run = run_of(&events, failed);
    let failed_records = run_records(&events, failed_run);
    let task_failed = failed_records
        .iter()
        .find(|event| event.event_type() == EventType::TaskFailed)
        .unwrap_or_else(|| panic!("A's scheduled run fails: {failed_records:#?}"));
    assert!(
        failed_records
            .iter()
            .all(|event| event.event_type() != EventType::TaskCompleted),
        "A's scheduled run does not complete"
    );

    let intent = dispatch_record(&events, other, EventType::PolicyDispatchIntent)
        .expect("B's intent is still written in the same cycle");
    assert!(
        intent.sequence() > task_failed.sequence(),
        "B's intent follows A's failed run"
    );
    assert!(
        dispatch_record(&events, other, EventType::PolicyDispatchAdmitted).is_some(),
        "B's intent is admitted"
    );
    assert!(
        dispatch_record(&events, other, EventType::PolicyDispatchRejected).is_none(),
        "B's intent is not rejected"
    );
    let other_run = run_of(&events, other);
    assert!(
        run_records(&events, other_run)
            .iter()
            .any(|event| event.event_type() == EventType::TaskCompleted),
        "B's scheduled run completes"
    );
    assert!(
        dispatch_record(&events, other, EventType::PolicyDispatchCompleted).is_some(),
        "B's dispatch completes"
    );
    host.close().expect("the Runtime closes");
}

// G5 row 3 (apps key 6): the cycle's scheduled run on A fails and its lease end hands A's key to
// A's ladder (model-369 §6 step 1); the cycle reports `failed_runs`, the driver takes the cycle
// and is woken at once, and the evaluation it runs, while the ladder holds A in its first rung,
// defers A's candidate `dispatch_instance_held` with the ladder as its holder and writes no intent
// or rejection for it (§3.3 W-1, §6 step 2).
#[test]
fn gate_382_a4_g5_failed_runs_re_evaluates_at_once_and_defers_the_instance_its_ladder_holds() {
    let root = TempDir::new().expect("tempdir");
    let (reached_sender, reached) = mpsc::channel();
    let (release_sender, release_receiver) = mpsc::channel();
    let hold = Hold {
        reached: Mutex::new(reached_sender),
        release: Mutex::new(release_receiver),
    };
    let (host, policy, clock) = start(root.path(), &[Screen::Stuck], Some(hold), true);
    // Declared after the host, so that a failing assertion drops it first and ends the hold.
    let release = release_sender;
    let instance = INSTANCES[0].alias;

    let execution = initialize_policy(&host, &policy).expect("the cycle runs");
    let [intent] = execution.cycle.pending_dispatch_intents.as_slice() else {
        panic!(
            "one intent: {:#?}",
            execution.cycle.pending_dispatch_intents
        )
    };
    assert_eq!(intent.instance_id, instance);
    assert!(execution.failed_runs, "the cycle reports its failed run");
    reached
        .recv_timeout(GATE_WAIT)
        .expect("A's ladder runs its first rung on its own key");

    // The driver starts on its clock's reading (`drive_policy`).
    let started = clock.now_unix_ms();
    let control = PolicyDriverControl::default();
    let mut schedule = PolicyDriverSchedule::new(policy.cadence.clone(), &execution.cycle, started)
        .expect("the driver's schedule");
    apply_policy_cycle_result(
        &control,
        &mut schedule,
        PolicyTrigger::Recovery,
        Vec::new(),
        started,
        Ok(execution),
    )
    .expect("the driver takes the cycle");
    let PolicyDriverWake::Trigger(trigger, recomputes) =
        control.wait(Duration::ZERO).expect("the driver's wake")
    else {
        panic!("failed_runs wakes the driver at once")
    };
    assert_eq!(trigger, PolicyTrigger::FactsChanged);
    assert!(recomputes.is_empty());

    // The driver runs the woken trigger at once (`handle_policy_driver_trigger`). While the
    // cooldown after the cycle's full evaluation lasts, the Runtime's cadence defers an event
    // trigger (PolicyCadence); the driver keeps it as deferred work and runs it once it is due
    // (`take_due_work`). The Runtime clock moves 1 ms a reading, so the test moves it on to that
    // instant, as the daemon's clock gets there while the driver waits.
    let mut again = execute_policy_cycle(&host, &policy, trigger).expect("the evaluation again");
    if again.cycle.directive.kind == PolicyRecomputeKind::Deferred {
        let due = again.cycle.directive.eligible_at_unix_ms;
        apply_policy_cycle_result(
            &control,
            &mut schedule,
            trigger,
            Vec::new(),
            clock.now_unix_ms(),
            Ok(again),
        )
        .expect("the driver keeps the deferred trigger");
        clock.advance_to(due);
        // #503 CYC-1: the driver's monotonic clock moved with the Runtime clock since its start.
        let (due_trigger, due_recomputes) = schedule
            .take_due_work(due, due.saturating_sub(started))
            .expect("the driver's due work")
            .expect("the deferred trigger is due");
        assert_eq!(due_trigger, PolicyTrigger::FactsChanged);
        assert!(due_recomputes.is_empty());
        again = execute_policy_cycle(&host, &policy, due_trigger).expect("the evaluation again");
    }
    assert!(
        again
            .cycle
            .pending_dispatch_intents
            .iter()
            .all(|pending| pending.instance_id != instance),
        "no intent for the held instance: {:#?}",
        again.cycle.pending_dispatch_intents
    );
    let evaluation = again.cycle.evaluation.as_ref().expect("an evaluation");
    let decision = evaluation
        .decisions
        .iter()
        .find(|decision| {
            decision.task_id == INSTANCES[0].task
                && decision.instance_id.as_deref() == Some(instance)
        })
        .expect("A's decision");
    assert_eq!(
        decision.state,
        SchedulingDecisionState::Deferred,
        "{decision:#?}"
    );
    let held = decision
        .reasons
        .iter()
        .find(|reason| reason.outcome.code().as_str() == "dispatch_instance_held")
        .unwrap_or_else(|| panic!("deferred as held: {decision:#?}"));
    assert_eq!(
        held.outcome.value("holder_kind"),
        Some(&json!("ladder")),
        "{held:#?}"
    );

    let events = ledger_events(root.path());
    let intents = events
        .iter()
        .filter(|event| event.event_type() == EventType::PolicyDispatchIntent)
        .count();
    assert_eq!(intents, 1, "only the failed run's intent is written");
    assert!(
        events
            .iter()
            .all(|event| event.event_type() != EventType::PolicyDispatchRejected),
        "nothing is rejected for the held instance"
    );
    release.send(()).expect("release the ladder's hold");
    host.close().expect("the Runtime closes");
}

// G6a (apps key 6): a cycle whose budget is spent attempts its first intent and yields before the
// second. The yield line reports one attempted and one remaining intent; the attempted intent is
// written and completes; the yielded one writes no ledger fact.
#[test]
fn gate_382_a4_g6a_a_budget_yield_reports_the_unattempted_intents_and_writes_no_fact_for_them() {
    let root = TempDir::new().expect("tempdir");
    let (host, policy, _clock) = start(root.path(), &[Screen::Opens, Screen::Opens], None, false);

    let mut out: Vec<u8> = Vec::new();
    let execution = execute_policy_cycle_with(
        &host,
        &policy,
        PolicyTrigger::Recovery,
        &|| MAX_POLICY_CYCLE_DURATION,
        &mut out,
    )
    .expect("the cycle runs");
    let pending = &execution.cycle.pending_dispatch_intents;
    assert_eq!(pending.len(), 2, "one intent per instance");
    assert_eq!(execution.yielded_intents, 1);

    let report = String::from_utf8(out).expect("stdout text");
    let lines = report.lines().collect::<Vec<_>>();
    let [line] = lines.as_slice() else {
        panic!("one yield line: {report:?}")
    };
    let tokens = line.split_whitespace().collect::<Vec<_>>();
    assert_eq!(tokens[..2], ["actingd", "policy_cycle_yielded"], "{line}");
    assert!(
        tokens.contains(&"attempted=1") && tokens.contains(&"remaining=1"),
        "{line}"
    );

    let events = ledger_events(root.path());
    let first = &pending[0].decision_id;
    assert!(
        dispatch_record(&events, first, EventType::PolicyDispatchIntent).is_some(),
        "the first intent is attempted"
    );
    assert!(
        dispatch_record(&events, first, EventType::PolicyDispatchCompleted).is_some(),
        "the first intent completes"
    );
    assert!(
        dispatch_records(&events, &pending[1].decision_id).is_empty(),
        "the yielded intent writes no ledger fact"
    );
    host.close().expect("the Runtime closes");
}
