// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #515 CATALOG-LOUD fix round 1 (the coordinator's work order of 12-17, the workbench's
// tests): the scheduler workbench's refusal of a composition as a whole while instances are added
// and removed through `ApplyInstanceChange`, the way B1-1b's composer test (5) adds one and
// B1-3a's (11) removes one. Composer mode on `gate_rl1b`'s fixtures: instance A on game A from the
// start; the scripted reader answers each apply with the file the test names, which adds instance C
// to game A (held by its first-start pause, at `released`), removes C, or adds C again. C added
// again has an id of its own: an add of an id `host.start_pause_applied` names is refused, and a
// removal leaves that row (B1-3a, the coordinator's ruling 76); the workbench binds an instance by
// its alias, game and server, so to it C added again is the same instance. Every cycle is the
// host's own evaluation over the policy inputs it holds, one check interval after the last on a
// manual clock (no sleep). The daemon's log is a reporter that keeps the warnings it is handed.

use super::super::gate_rl1b::{
    causes, limit_exceeded_at_pools, schedule_a_crowded, standard_pack_reads_of,
};
use super::*;
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::Code;

/// Instance A, on game A from the start, and instance C, added to game A.
const FIRST: &str = POLICY_INSTANCE_ALIAS;
const ADDED: &str = POLICY_INSTANCE_ALIAS_B;

/// The hash of a configuration file the test names by `digit`.
fn file_hash(digit: char) -> String {
    format!("sha256:{}", digit.to_string().repeat(64))
}

/// The daemon's log as actingd's reporter writes it: the warnings the host hands it, in order.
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
    /// The warnings of `code` handed to the log so far, in order.
    fn of(&self, code: impl Into<Code>) -> Vec<Outcome> {
        let code = code.into();
        self.warnings
            .lock()
            .expect("daemon log")
            .iter()
            .filter(|outcome| outcome.is(code))
            .cloned()
            .collect()
    }
}

/// The test's backend table: it stages an instance as the fake provider of its id resolves it
/// (C's first id the host's own provider, its second id one of its own), and takes every
/// registration and retirement.
struct Staging {
    providers: BTreeMap<InstanceId, Arc<FakeProvider>>,
}

impl InstanceRegistry for Staging {
    fn stage_instance(&self, spec: InstanceSpec) -> RuntimeHostResult<StagedInstance> {
        let resolved = self.providers[&spec.instance_id()]
            .resolve(spec.alias())
            .expect("the fake holds the instance");
        Ok(StagedInstance::for_test(
            spec.alias(),
            spec.instance_id(),
            resolved,
        ))
    }

    fn register_staged(&self, _staged: StagedInstance) -> RuntimeHostResult<()> {
        Ok(())
    }

    fn discover_for_change(&self) -> Result<MumuDiscoveryReport, Box<InstanceDiscoveryFailure>> {
        Err(Box::new(InstanceDiscoveryFailure {
            code: "instance_discovery_unavailable",
            error: actingcommand_device::DeviceError::fatal("no discovery in this test"),
        }))
    }

    fn retire_registered(&self, _alias: &str, _instance_id: InstanceId) -> RuntimeHostResult<()> {
        Ok(())
    }
}

/// One composer host of instance A on game A with its reader, its manual clock and its daemon's
/// log; C's ids (`ids[1]` the first, `ids[2]` the one C is added again with).
struct Workbench {
    host: RuntimeHost,
    reader: Arc<FileReader>,
    clock: Arc<ManualRuntimeClock>,
    log: Arc<DaemonLog>,
    ids: [InstanceId; 3],
    state: TempDir,
    packs: TempDir,
}

impl Workbench {
    /// Game A's root placed with `schedule`, and the host started with instance A alone.
    fn start(schedule: &Value) -> Self {
        let state = TempDir::new().expect("state root");
        let packs = TempDir::new().expect("standard-pack root");
        place(packs.path(), GAME_A, SERVER_A, PACKAGE_1, schedule);
        let ids = [instance_id(), instance_id(), instance_id()];
        let clock = Arc::new(ManualRuntimeClock::new(
            POLICY_NOW_UNIX_MS,
            POLICY_NOW_UNIX_MS,
        ));
        let log = Arc::new(DaemonLog::default());
        let provider = Arc::new(
            FakeProvider::from_entries([
                (FIRST.to_owned(), ids[0], Arc::new(FakeState::default())),
                (ADDED.to_owned(), ids[1], Arc::new(FakeState::default())),
            ])
            .with_inventory([FIRST.to_owned()]),
        );
        let again = Arc::new(FakeProvider::from_entries([(
            ADDED.to_owned(),
            ids[2],
            Arc::new(FakeState::default()),
        )]));
        let staging = Arc::new(Staging {
            providers: BTreeMap::from([(ids[1], Arc::clone(&provider)), (ids[2], again)]),
        });
        let offered: Arc<dyn InstanceRegistry> = staging;
        let unset: Answer = Box::new(|| {
            Err(InstanceChangeRefusal::new(
                InstanceChangeProblem::UnsupportedChange,
            ))
        });
        let reader = FileReader::new(unset);
        let provider: Arc<dyn ExecutionBackendProvider> = provider;
        let host = RuntimeHost::start_with_provider(
            composer_settings(
                config(&state),
                &clock,
                packs.path(),
                &composer_facts(&[(FIRST, GAME_A, SERVER_A)]),
            )
            .with_config_selection(selection(IN_USE))
            .with_instance_order(vec![FIRST.to_owned()])
            .with_instance_reassembler(Arc::clone(&reader) as Arc<dyn InstanceReassembler>)
            .with_daemon_reporter(Arc::clone(&log) as Arc<dyn RuntimeDaemonReporter>),
            move |startup| {
                startup.offer_instance_registry(offered);
                Ok(provider)
            },
        )
        .expect("the workbench host");
        Self {
            host,
            reader,
            clock,
            log,
            ids,
            state,
            packs,
        }
    }

    /// The file whose hash is `file_hash(digit)` applied, its change `kind` of C with the id
    /// `ids[at]`: C added to game A (its entry declaring `start_paused`) or removed, the file's
    /// instances A and, after an add, C. The apply completes.
    fn apply_change(&self, digit: char, kind: InstanceChangeKind, at: usize) {
        let sha256 = file_hash(digit);
        let file = sha256.clone();
        let id = self.ids[at];
        let added = matches!(kind, InstanceChangeKind::Add);
        let (state_root, packs_root) = (self.state.path().to_owned(), self.packs.path().to_owned());
        let clock = Arc::clone(&self.clock);
        self.reader.answer(Box::new(move || {
            let aliases: &[&str] = if added { &[FIRST, ADDED] } else { &[FIRST] };
            let bound = aliases
                .iter()
                .map(|alias| (*alias, GAME_A, SERVER_A))
                .collect::<Vec<_>>();
            let host = composer_settings(
                RuntimeHostConfig::new(&state_root, SALT),
                &clock,
                &packs_root,
                &composer_facts(&bound),
            )
            .with_config_selection(selection(&file))
            .with_instance_order(aliases.iter().map(|alias| (*alias).to_owned()).collect());
            Ok(AppliedConfiguration {
                candidate: ReassembledCandidate {
                    config_sha256: file.clone(),
                    kind,
                    instance: Some((ADDED.to_owned(), id)),
                    changed_members: Vec::new(),
                    manifest: composer_manifest(),
                    discovery_bound: BTreeSet::new(),
                    added_binding: None,
                },
                host: if added {
                    host.with_start_paused(BTreeSet::from([id]))
                } else {
                    host
                },
                added: added.then(|| AddedInstance::Registered(spec_of(ADDED, id))),
                application_id: None,
            })
        }));
        let (receipt, outcome, _) = apply(&self.host, &sha256, None);
        assert_eq!(
            receipt.state(),
            RuntimeReceiptState::Completed,
            "{kind:?} of C: {receipt:?} {outcome:?}"
        );
    }

    /// One cycle of the host's own evaluation `step` check intervals after the fixture's instant,
    /// on the wall clock and the monotonic clock alike, so the workbench's check at its start is
    /// due.
    fn cycle(&self, step: u64) {
        let at = POLICY_NOW_UNIX_MS + step * SHORT_INTERVAL_MS;
        self.clock.set_unix_ms(at);
        self.clock.set_monotonic_ms(at);
        let sample_capacity = self
            .host
            .capacity_sampler_for_test()
            .expect("capacity owner");
        sample_capacity().expect("capacity sample");
        self.host
            .evaluate_policy_cycle(PolicyTrigger::Recovery)
            .unwrap_or_else(|error| panic!("cycle {step}: {error}"));
    }

    /// The workbench's check of the cycle of `step` ran: its last check is at that cycle's
    /// monotonic time, which the host counts from its own start (the fixture's instant).
    fn assert_checked_at(&self, step: u64) {
        assert_eq!(
            self.host
                .standard_pack_checked_at_for_test()
                .expect("the workbench's last check"),
            Some(step * SHORT_INTERVAL_MS),
            "the check of step {step} ran"
        );
    }

    /// Writes game A's `schedule.json`.
    fn schedule(&self, schedule: &Value) {
        write_json(
            &self.packs.path().join(GAME_A).join("schedule.json"),
            schedule,
        );
    }

    fn active(&self) -> CatalogGeneration {
        self.host
            .active_policy_catalog()
            .expect("the active catalog")
            .expect("a composed generation")
    }

    fn activations(&self) -> usize {
        self.host
            .query_persisted_events_for_test(EventQuery {
                event_type: Some(EventType::CatalogActivated),
                ..EventQuery::default()
            })
            .expect("the activations")
            .len()
    }

    /// How many times the workbench opened game A's `schedule.json`: no check composes without.
    fn reads(&self) -> u64 {
        self.host
            .standard_pack_schedule_reads_for_test(GAME_A)
            .expect("the reads")
    }

    /// The `standard_pack_read` records of a composition refused as a whole, in ledger order.
    fn refusals(&self) -> Vec<(EventSeverity, Outcome)> {
        standard_pack_reads_of(&self.host, SharedCode::PolicyCatalogCompileFailed)
    }

    /// The refusals as a whole handed to the daemon's log, in order.
    fn logged(&self) -> Vec<Outcome> {
        self.log.of(SharedCode::PolicyCatalogCompileFailed)
    }

    /// The workbench's daemon lines that a recorded refusal as a whole is over, in order.
    fn composed_again(&self) -> Vec<String> {
        self.host
            .standard_pack_composed_again_for_test()
            .expect("the workbench's lines")
    }

    fn close(self) {
        assert!(self.host.fatal_error().expect("runtime health").is_none());
        self.host.close().expect("close the workbench host");
    }
}

/// `recorded` is the record of a composition refused as a whole: an error record (a record's
/// severity is its outcome's category, and `policy_catalog_compile_failed` is an error) naming no
/// game, `count` the `instances` bound, caused by `limit_exceeded` at `/pools` with `pools` pools
/// and the bound 1 024; and no `standard_pack_root_invalid` of any game is recorded on `host`.
fn assert_refusal(
    host: &RuntimeHost,
    recorded: &(EventSeverity, Outcome),
    instances: u64,
    pools: usize,
) {
    let (severity, refusal) = recorded;
    assert_eq!(*severity, EventSeverity::Error, "{refusal:?}");
    assert_eq!(refusal.value("game"), None, "{refusal:?}");
    assert_eq!(
        refusal.value("count"),
        Some(&json!(instances)),
        "{refusal:?}"
    );
    assert_eq!(
        causes(refusal),
        [limit_exceeded_at_pools(pools)],
        "{refusal:?}"
    );
    let named = standard_pack_reads_of(host, SharedCode::StandardPackRootInvalid);
    assert!(named.is_empty(), "{named:#?}");
}

/// The daemon's log holds the refusals `expected` (the bound instances and the pools of each), in
/// order, each its `ERROR actingd:` line's outcome.
fn assert_logged(logged: &[Outcome], expected: &[(u64, usize)]) {
    let lines = logged.iter().map(ToString::to_string).collect::<Vec<_>>();
    let wanted = expected
        .iter()
        .map(|(instances, pools)| {
            format!(
                "policy_catalog_compile_failed count={instances} operation=standard_pack_read \
                 [caused_by: limit_exceeded count={pools} limit_count=1024]"
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(lines, wanted);
}

/// The daemon's line that a refusal as a whole is over: the active generation `generation`,
/// whether the check activated it, and the bound instances.
fn composed_again_line(
    generation: &CatalogGeneration,
    activated: bool,
    instances: usize,
) -> String {
    format!(
        "actingd standard_packs composed_again catalog_hash={} activated={activated} count={instances}",
        generation.catalog_hash()
    )
}

/// (1) Game A composes on instance A, one generation active. Its `schedule.json` then holds 1 024
/// more pools, 1 025 with A alone, one past the catalog's 1 024 (`limit_exceeded` at `/pools`,
/// which names no game): the check keeps the active generation and records exactly one
/// `standard_pack_read` record naming no game, an error record (its outcome's category),
/// `policy_catalog_compile_failed` (`count` 1, the bound instances) caused by `limit_exceeded`
/// with `count` 1 025 and `limit_count` 1 024, no `standard_pack_root_invalid`, and hands the
/// daemon's log that refusal once. The checks of the next two cycles run (the workbench's last
/// check is at each cycle's time) and open `schedule.json` no more, so nothing is composed,
/// recorded or logged. C added to game A (the
/// bound instances change): the next check records and logs the refusal once more, `count` 2, its
/// cause 2 050 pools. Game A's file changed back to one that composes: the next check activates a
/// new generation, and the daemon's log says once that the scheduler composes again
/// (`activated=true count=2`); nothing more is recorded or logged as a refusal.
#[test]
fn catalog_loud_1_a_refusal_as_a_whole_is_one_record_per_files_and_instances() {
    let bench = Workbench::start(&schedule_a(&[(RULE_1, PACKAGE_1, 100)]));
    bench.cycle(0);
    let good = bench.active();
    let activations = bench.activations();

    bench.schedule(&schedule_a_crowded(1024));
    bench.cycle(1);
    assert_eq!(bench.active(), good, "the active generation is kept");
    assert_eq!(bench.activations(), activations);
    let refused = bench.refusals();
    assert_eq!(refused.len(), 1, "{refused:#?}");
    assert_refusal(&bench.host, &refused[0], 1, 1025);
    assert_logged(&bench.logged(), &[(1, 1025)]);

    let reads = bench.reads();
    for step in 2..4 {
        bench.cycle(step);
        bench.assert_checked_at(step);
    }
    assert_eq!(
        bench.reads(),
        reads,
        "the same inputs are not read, composed or compiled again"
    );
    assert_eq!(bench.refusals().len(), 1);
    assert_eq!(bench.logged().len(), 1);
    assert_eq!(bench.active(), good);

    bench.apply_change('5', InstanceChangeKind::Add, 1);
    bench.cycle(4);
    assert_eq!(bench.active(), good, "the active generation is kept");
    let refused = bench.refusals();
    assert_eq!(refused.len(), 2, "{refused:#?}");
    assert_refusal(&bench.host, &refused[1], 2, 2050);
    assert_logged(&bench.logged(), &[(1, 1025), (2, 2050)]);
    assert!(bench.composed_again().is_empty());

    // A changed priority of another length: the file's size changes with its content.
    bench.schedule(&schedule_a(&[(RULE_1, PACKAGE_1, 99)]));
    bench.cycle(5);
    let recovered = bench.active();
    assert!(recovered.catalog_version() > good.catalog_version());
    assert_eq!(bench.activations(), activations + 1);
    assert_eq!(
        bench.composed_again(),
        [composed_again_line(&recovered, true, 2)]
    );
    bench.cycle(6);
    assert_eq!(bench.composed_again().len(), 1, "said once");
    assert_eq!(bench.refusals().len(), 2);
    assert_eq!(bench.logged().len(), 2);
    bench.close();
}

/// (2) Game A's `schedule.json` holds 513 pools for each instance: A alone composes, one
/// generation active. C added to game A: the next check keeps the active generation and records
/// and logs the refusal as a whole once (`count` 2, its cause 1 026 pools). C removed: the bound
/// instances and the files are again those the active generation was composed from, so the next
/// check (it runs) reads and activates nothing and the daemon's log says once that the refusal is
/// over (`activated=false count=1`, the active generation's hash); nothing is recorded or logged as
/// a refusal. C added again (its alias, game and server, so the same inputs as the refused ones):
/// the next check reads the roots again and records and logs the refusal once more.
#[test]
fn catalog_loud_2_an_instance_added_removed_and_added_again_ends_the_refusal_and_records_it_again()
{
    let bench = Workbench::start(&schedule_a_crowded(512));
    bench.cycle(0);
    let good = bench.active();
    let activations = bench.activations();

    bench.apply_change('6', InstanceChangeKind::Add, 1);
    bench.cycle(1);
    assert_eq!(bench.active(), good, "the active generation is kept");
    let refused = bench.refusals();
    assert_eq!(refused.len(), 1, "{refused:#?}");
    assert_refusal(&bench.host, &refused[0], 2, 1026);
    assert_logged(&bench.logged(), &[(2, 1026)]);
    assert!(bench.composed_again().is_empty());

    let reads = bench.reads();
    bench.apply_change('7', InstanceChangeKind::Remove, 1);
    bench.cycle(2);
    bench.assert_checked_at(2);
    assert_eq!(bench.active(), good, "nothing is activated");
    assert_eq!(bench.activations(), activations);
    assert_eq!(
        bench.composed_again(),
        [composed_again_line(&good, false, 1)],
        "the refusal is over"
    );
    assert_eq!(bench.reads(), reads, "nothing is read or composed");
    assert_eq!(bench.refusals().len(), 1);
    assert_eq!(bench.logged().len(), 1);

    bench.apply_change('8', InstanceChangeKind::Add, 2);
    bench.cycle(3);
    assert_eq!(bench.active(), good, "the active generation is kept");
    assert_eq!(bench.reads(), reads + 1, "the roots are read again");
    let refused = bench.refusals();
    assert_eq!(refused.len(), 2, "{refused:#?}");
    assert_refusal(&bench.host, &refused[1], 2, 1026);
    assert_logged(&bench.logged(), &[(2, 1026), (2, 1026)]);
    assert_eq!(bench.composed_again().len(), 1);
    bench.close();
}
