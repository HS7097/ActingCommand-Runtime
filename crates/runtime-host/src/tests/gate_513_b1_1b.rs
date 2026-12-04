// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #513 B1-1b (the coordinator's shape for changing instances while the Runtime runs): the
// apply of `ApplyInstanceChange` of one instance added (`instance_add.rs`). The host runs A and B on
// default fake devices, with a manifest of each one's stuck-recovery rows and `bind_port`, the
// policy inputs of A and B, its configuration order A, B and the selection of the file in use. A
// scripted reader of the daemon's configuration answers an apply as the test sets it, by default
// with the file that adds C (a device instance whose entry declares `start_paused`, its own rows,
// its policy row and the order A, B, C); a test's backend table resolves C as the fake provider,
// which holds C from the start and advertises only A and B, would resolve it. A restart of the
// applied file is a start of the same root with that file's configuration and the provider
// advertising A, B and C. Pauses are compared without their revision (the
// coordinator's shape). The composer test is the scheduler workbench's, on `gate_rl1b`'s fixtures.

use super::gate_369_s6c::{GATE_WAIT, instance_scope, of_request, resume};
use super::gate_369s5::direct_run_package;
use super::gate_rl1b::{GAME_A, POOL_A, SERVER_A, bundle, profiles, resources, rule, write_json};
use super::*;
use crate::codes::InstanceChangeProblem;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    ConfigParameter, ConfigParameterSource, ConfigSelection, ConfigSettingChange, ConfigSubsystem,
    FactScalar, INSTANCE_ADDED_PAUSE_REASON, InstanceChangeKind, InstancePauseStage, RequestId,
    RuntimeConfigManifest, RuntimePayload,
};
use actingcommand_device::{
    AdbConfig, CaptureBackendChoice, CaptureBackendConfig, DeviceTarget, MaaTouchConfig,
    MumuDiscoveryReport, TouchBackendChoice, TouchBackendConfig,
};
use actingcommand_runtime_config::{STUCK_RECOVERY, STUCK_RECOVERY_COOLDOWN_SECS, instance_key};
use serde_json::json;
use std::path::Path;
use std::sync::Mutex;

const A: &str = "b1_1b.a";
const B: &str = "b1_1b.b";
const C: &str = "b1_1b.c";
/// The hashes of the file in use and of the file that adds C.
const IN_USE: &str = "sha256:1111111111111111111111111111111111111111111111111111111111111111";
const APPLIED: &str = "sha256:2222222222222222222222222222222222222222222222222222222222222222";
const SALT: &[u8] = b"runtime-host-test-salt";
/// The fact of the held pauses and the fact of the entries whose first-start pause was applied.
const PAUSES: &str = "host.scheduling_pause";
const APPLIED_FACT: &str = "host.start_pause_applied";

/// `id` as the configuration keys spell it.
fn id_text(id: InstanceId) -> String {
    crate::failure_identity::identifier_text(&id)
}

/// The stuck-recovery rows of `id` at their defaults.
fn instance_rows(id: InstanceId) -> Vec<ConfigParameter> {
    let id = id_text(id);
    vec![
        ConfigParameter {
            key: instance_key(&id, STUCK_RECOVERY),
            value: FactScalar::Boolean(true),
            source: ConfigParameterSource::Default,
            settable: false,
        },
        ConfigParameter {
            key: instance_key(&id, STUCK_RECOVERY_COOLDOWN_SECS),
            value: FactScalar::Integer(600),
            source: ConfigParameterSource::Default,
            settable: false,
        },
    ]
}

/// A manifest of `ids`' rows and `bind_port` (`settable` from the key table).
fn manifest(ids: &[InstanceId]) -> RuntimeConfigManifest {
    let mut parameters = ids
        .iter()
        .flat_map(|id| instance_rows(*id))
        .collect::<Vec<_>>();
    parameters.push(ConfigParameter {
        key: "bind_port".to_owned(),
        value: FactScalar::Integer(0),
        source: ConfigParameterSource::Default,
        settable: false,
    });
    actingcommand_runtime_config::annotate_settable(&mut parameters)
        .expect("every key is in the key table");
    RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters,
    }
}

/// The selection of the file whose hash is `sha256`.
fn selection(sha256: &str) -> ConfigSelection {
    ConfigSelection {
        config_generation: None,
        config_sha256: sha256.to_owned(),
        defaults_sha256: actingcommand_runtime_config::shipped_defaults_sha256(),
    }
}

/// The policy inputs of `aliases`, each on the fixture's host, server and game.
fn policy(aliases: &[&str]) -> PolicyInputSnapshot {
    let mut facts = policy_facts();
    facts.outcomes.clear();
    facts.instances = aliases
        .iter()
        .map(|alias| InstanceSnapshot {
            instance_id: (*alias).to_owned(),
            server_id: "fixture-server-a".to_owned(),
            game_id: "fixture-game-a".to_owned(),
            host_id: "fixture-host-a".to_owned(),
            available: true,
            capability_operation_ids: vec!["operation.observe".to_owned()],
            preferred_task_ids: Vec::new(),
        })
        .collect();
    PolicyInputSnapshot::new(facts, policy_resources())
}

/// `config` with the settings of the file in use (A and B) or, when `added`, of the file that adds
/// C: its manifest, selection, order, policy inputs and C's `start_paused`.
fn file_settings(
    config: RuntimeHostConfig,
    ids: [InstanceId; 3],
    added: bool,
) -> RuntimeHostConfig {
    let aliases: &[&str] = if added { &[A, B, C] } else { &[A, B] };
    let config = config
        .with_config_manifest(manifest(&ids[..aliases.len()]))
        .with_config_selection(selection(if added { APPLIED } else { IN_USE }))
        .with_instance_order(aliases.iter().map(|alias| (*alias).to_owned()).collect())
        .with_policy_inputs(policy(aliases));
    if added {
        config.with_start_paused(BTreeSet::from([ids[2]]))
    } else {
        config
    }
}

/// C's registration, a device instance on the default target.
fn spec_of(alias: &str, id: InstanceId) -> InstanceSpec {
    let adb = AdbConfig {
        adb_path: "neutral-adb".to_owned(),
        ..AdbConfig::default()
    };
    InstanceSpec::real(
        ExecutionBackendRegistration::new(
            alias,
            id,
            "neutral.application",
            TouchBackendConfig::new(
                adb.clone(),
                DeviceTarget::default(),
                MaaTouchConfig::default(),
            )
            .with_requested(TouchBackendChoice::AdbShellInput),
            CaptureBackendConfig::new(adb, DeviceTarget::default())
                .with_requested(CaptureBackendChoice::Adb),
        )
        .expect("device registration"),
    )
}

/// The reader's answer for the file that adds C, read for `state_root`.
fn adds_c(state_root: &Path, ids: [InstanceId; 3]) -> AppliedConfiguration {
    AppliedConfiguration {
        candidate: ReassembledCandidate {
            config_sha256: APPLIED.to_owned(),
            kind: InstanceChangeKind::Add,
            instance: Some((C.to_owned(), ids[2])),
            changed_members: Vec::new(),
            manifest: manifest(&ids),
            discovery_bound: BTreeSet::new(),
        },
        host: file_settings(RuntimeHostConfig::new(state_root, SALT), ids, true),
        added: Some(AddedInstance::Registered(spec_of(C, ids[2]))),
    }
}

type Answer = Box<dyn Fn() -> Result<AppliedConfiguration, InstanceChangeRefusal> + Send + Sync>;

/// The reader's answer for the file that adds C, at each apply.
fn adds_c_answer(state_root: &Path, ids: [InstanceId; 3]) -> Answer {
    let state_root = state_root.to_path_buf();
    Box::new(move || Ok(adds_c(&state_root, ids)))
}

/// A reader of the configuration that answers an apply as the test sets it and notes the hashes
/// it was asked for and those it adopted.
struct FileReader {
    answer: Mutex<Answer>,
    asked: Mutex<Vec<String>>,
    adopted: Mutex<Vec<String>>,
}

impl FileReader {
    fn new(answer: Answer) -> Arc<Self> {
        Arc::new(Self {
            answer: Mutex::new(answer),
            asked: Mutex::new(Vec::new()),
            adopted: Mutex::new(Vec::new()),
        })
    }

    fn answer(&self, answer: Answer) {
        *self.answer.lock().expect("the answer") = answer;
    }
}

impl InstanceReassembler for FileReader {
    fn reassemble_candidate(
        &self,
        _part: &str,
        _config_sha256: &str,
    ) -> Result<ReassembledCandidate, InstanceChangeRefusal> {
        Err(InstanceChangeRefusal::new(
            InstanceChangeProblem::UnsupportedChange,
        ))
    }

    fn reassemble_configuration(
        &self,
        config_sha256: &str,
        _discovered: &[DiscoveredPlace],
    ) -> Result<AppliedConfiguration, InstanceChangeRefusal> {
        self.asked
            .lock()
            .expect("the questions")
            .push(config_sha256.to_owned());
        let answer = self.answer.lock().expect("the answer");
        answer.as_ref()()
    }

    fn adopt(&self, config_sha256: &str) -> bool {
        self.adopted
            .lock()
            .expect("the adoptions")
            .push(config_sha256.to_owned());
        true
    }
}

/// A test's backend table: it stages an instance as the fake provider resolves it, notes each
/// registration, and has no discovery.
struct Table {
    provider: Arc<FakeProvider>,
    registered: Mutex<Vec<String>>,
}

impl InstanceRegistry for Table {
    fn stage_instance(&self, spec: InstanceSpec) -> RuntimeHostResult<StagedInstance> {
        let resolved = self
            .provider
            .resolve(spec.alias())
            .expect("the fake holds the instance");
        Ok(StagedInstance::for_test(
            spec.alias(),
            spec.instance_id(),
            resolved,
        ))
    }

    fn register_staged(&self, staged: StagedInstance) -> RuntimeHostResult<()> {
        self.registered
            .lock()
            .expect("the registrations")
            .push(staged.alias().to_owned());
        Ok(())
    }

    fn discover_for_change(&self) -> Result<MumuDiscoveryReport, Box<InstanceDiscoveryFailure>> {
        Err(Box::new(InstanceDiscoveryFailure {
            code: "instance_discovery_unavailable",
            error: actingcommand_device::DeviceError::fatal("no discovery in this test"),
        }))
    }
}

/// One host of the test with its reader and its table.
struct Bench {
    host: RuntimeHost,
    reader: Arc<FileReader>,
    table: Arc<Table>,
}

/// The fake provider of A, B and C (`states`), advertising A and B, or all three when `added`.
fn provider(ids: [InstanceId; 3], states: &[Arc<FakeState>; 3], added: bool) -> FakeProvider {
    let advertised = if added { vec![A, B, C] } else { vec![A, B] };
    FakeProvider::from_entries(
        [A, B, C]
            .into_iter()
            .zip(ids)
            .zip(states.iter())
            .map(|((alias, id), state)| (alias.to_owned(), id, Arc::clone(state)))
            .collect::<Vec<_>>(),
    )
    .with_inventory(advertised.into_iter().map(str::to_owned))
}

/// A start of `root` running the file in use (A and B), with the reader and the table.
fn start(root: &TempDir, ids: [InstanceId; 3], states: &[Arc<FakeState>; 3]) -> Bench {
    let provider = Arc::new(provider(ids, states, false));
    let reader = FileReader::new(adds_c_answer(root.path(), ids));
    let table = Arc::new(Table {
        provider: Arc::clone(&provider),
        registered: Mutex::new(Vec::new()),
    });
    let offered: Arc<dyn InstanceRegistry> = Arc::clone(&table) as Arc<dyn InstanceRegistry>;
    let provider: Arc<dyn ExecutionBackendProvider> = provider;
    let host = RuntimeHost::start_with_provider(
        file_settings(config(root), ids, false)
            .with_instance_reassembler(Arc::clone(&reader) as Arc<dyn InstanceReassembler>),
        move |startup| {
            startup.offer_instance_registry(offered);
            Ok(provider)
        },
    )
    .expect("the host starts");
    Bench {
        host,
        reader,
        table,
    }
}

/// A start of `root` running the file that adds C, as a restart after the apply.
fn restart(root: &TempDir, ids: [InstanceId; 3], states: &[Arc<FakeState>; 3]) -> RuntimeHost {
    RuntimeHost::start(
        file_settings(config(root), ids, true),
        Arc::new(provider(ids, states, true)),
    )
    .expect("the restart of the applied file")
}

/// `operation` sent once: its receipt, the outcome of its refusal and its request id.
fn ask(
    host: &RuntimeHost,
    operation: RuntimeOperation,
) -> (RuntimeReceipt, Option<Outcome>, RequestId) {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let request = runtime_request(&ids, operation);
    let receipt = host
        .process_request_for_test(&request, ConnectionId::new(5132).expect("connection"))
        .expect("receipt");
    let outcome = host
        .failure_outcome_for_test(request.request_id())
        .expect("the refusals");
    (receipt, outcome, request.request_id())
}

/// An apply of the file whose hash is `config_sha256`, naming `part`.
fn apply(
    host: &RuntimeHost,
    config_sha256: &str,
    part: Option<&str>,
) -> (RuntimeReceipt, Option<Outcome>, RequestId) {
    ask(
        host,
        RuntimeOperation::ApplyInstanceChange {
            config_sha256: config_sha256.to_owned(),
            part: part.map(str::to_owned),
            dry_run: false,
        },
    )
}

/// The records of the runtime fact `key` in the root's ledger.
fn fact_records(host: &RuntimeHost, key: &str) -> usize {
    host.query_persisted_events_for_test(EventQuery {
        event_type: Some(EventType::RuntimeFactRecorded),
        ..EventQuery::default()
    })
    .expect("the fact records")
    .iter()
    .filter(|event| {
        matches!(
            event.payload(),
            EventPayload::Runtime(RuntimePayload::FactRecorded(recorded))
                if recorded.record().key == key
        )
    })
    .count()
}

fn summary(host: &RuntimeHost) -> InstanceStateSummary {
    host.instance_state_summary_for_test()
        .expect("the instance state summary")
}

/// The completed apply's change: not a dry run, the file's hash, C added.
fn assert_c_added(receipt: &RuntimeReceipt, ids: [InstanceId; 3]) {
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    assert!(receipt.terminal().is_some(), "command.validated");
    assert_eq!(
        receipt.result(),
        Some(&RuntimeResult::InstanceChangeApplied {
            change: actingcommand_contract::InstanceChange {
                dry_run: false,
                config_sha256: APPLIED.to_owned(),
                kind: InstanceChangeKind::Add,
                instance_alias: Some(C.to_owned()),
                instance_id: Some(ids[2]),
                changed_members: Vec::new(),
            },
        })
    );
}

/// C as the apply leaves it: registered, held by its first-start pause at `released`, named by
/// `host.start_pause_applied`, in the instance table with its place and `start_paused`, its worker
/// and the monitor's alias; the configuration's selection the applied file's; no global pause.
fn assert_c_in(summary: &InstanceStateSummary, ids: [InstanceId; 3]) {
    assert_eq!(summary.registered[C].0, ids[2], "{summary:?}");
    assert_eq!(summary.global_pause, None);
    let (reason, stage, _) = &summary.instance_pauses[C];
    assert_eq!(reason, INSTANCE_ADDED_PAUSE_REASON);
    assert_eq!(*stage, InstancePauseStage::Released);
    assert!(summary.start_pause_applied.contains(&id_text(ids[2])));
    let record = &summary.instance_table[&ids[2]];
    assert_eq!(record.file_position, 2);
    assert!(record.start_paused);
    assert_eq!(record.device_key, ids[2]);
    assert!(
        summary
            .worker_names
            .contains(&format!("actingd-instance-{C}"))
    );
    assert!(summary.monitor_aliases.contains(&C.to_owned()));
    assert_eq!(
        summary
            .config_facts
            .get(actingcommand_contract::CONFIG_SELECTION_FACT_KEY),
        Some(
            &selection(APPLIED)
                .to_fact_record(0, OriginModule::Runtime)
                .value
        )
    );
}

// (1) A's direct run is held at its device's open while C is added: the apply completes (its change,
// `command.validated` its terminal), A's run then ends a success, A is never paused and nothing is
// paused globally; C is in as `assert_c_in` says, its backend registered once, the reader asked
// once and the file adopted. Then C's pause is resumed and a direct run on C ends a success.
#[test]
fn b1_1b_1_an_instance_added_while_another_runs_comes_in_paused_and_the_run_ends() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = [(); 3].map(|()| Arc::new(FakeState::default()));
    let package = direct_run_package(&root, &states[0]);
    let bench = start(&root, ids, &states);
    let host = &bench.host;
    let (entered, opening) = mpsc::channel();
    let (release, released) = mpsc::channel();
    *states[0].open_hold.lock().expect("fake open hold") = Some((entered, released));
    let run_ids = IdentifierIssuer::new().expect("identifier issuer");
    let run = runtime_request(
        &run_ids,
        RuntimeOperation::run_contained_task(
            A,
            run_ids.mint_holder_id().expect("holder"),
            ContainedTaskRequest::new(package.clone()).expect("task request"),
        ),
    );
    let (ran, (applied, _, _)) = thread::scope(|scope| {
        let running = scope.spawn(|| {
            host.process_request_for_test(&run, ConnectionId::new(5133).expect("connection"))
                .expect("A's run")
        });
        opening
            .recv_timeout(GATE_WAIT)
            .expect("A's run is opening its device");
        let applied = apply(host, APPLIED, None);
        release.send(()).expect("let A's open go on");
        (running.join().expect("A's run thread"), applied)
    });
    assert_c_added(&applied, ids);
    assert_eq!(ran.state(), RuntimeReceiptState::Completed, "{ran:?}");
    assert!(matches!(
        ran.result(),
        Some(RuntimeResult::ContainedTaskCompleted {
            task_result: TaskOutcome::Success,
            ..
        })
    ));
    let after = summary(host);
    assert!(!after.instance_pauses.contains_key(A), "{after:?}");
    assert_c_in(&after, ids);
    assert_eq!(*bench.table.registered.lock().expect("the table"), [C]);
    assert_eq!(*bench.reader.asked.lock().expect("the reader"), [APPLIED]);
    assert_eq!(*bench.reader.adopted.lock().expect("the reader"), [APPLIED]);

    let resumed = resume(host, instance_scope(C), 5134);
    assert_eq!(
        resumed.state(),
        RuntimeReceiptState::Completed,
        "{resumed:?}"
    );
    let package = direct_run_package(&root, &states[2]);
    let (on_c, _, _) = ask(
        host,
        RuntimeOperation::run_contained_task(
            C,
            run_ids.mint_holder_id().expect("holder"),
            ContainedTaskRequest::new(package).expect("task request"),
        ),
    );
    assert_eq!(on_c.state(), RuntimeReceiptState::Completed, "{on_c:?}");
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

/// The summary a restart of the applied file leaves after the apply completed on a root of its
/// own, and the apply's summary before that restart.
fn applied_and_restarted(ids: [InstanceId; 3]) -> (InstanceStateSummary, InstanceStateSummary) {
    let root = TempDir::new().expect("tempdir");
    let states = [(); 3].map(|()| Arc::new(FakeState::default()));
    let bench = start(&root, ids, &states);
    let (receipt, _, _) = apply(&bench.host, APPLIED, None);
    assert_c_added(&receipt, ids);
    let applied = summary(&bench.host);
    let pauses = fact_records(&bench.host, PAUSES);
    let applied_rows = fact_records(&bench.host, APPLIED_FACT);
    assert_eq!(applied_rows, 1, "the apply recorded C's row once");
    bench.host.close().expect("close the host");
    let restarted = restart(&root, ids, &states);
    assert_eq!(
        fact_records(&restarted, PAUSES),
        pauses + 1,
        "the restore's pause record alone"
    );
    assert_eq!(
        fact_records(&restarted, APPLIED_FACT),
        applied_rows,
        "no second applied record"
    );
    let again = summary(&restarted);
    assert!(restarted.fatal_error().expect("runtime health").is_none());
    restarted.close().expect("close the restarted host");
    (applied, again)
}

// (2) C added, then the host closed and the same root started with the applied file: the restart
// restores C's pause (one pause record more) and applies nothing again (no second
// `host.start_pause_applied`); its summary equals the apply's, pauses by scope, alias, reason and
// stage.
#[test]
fn b1_1b_2_a_restart_of_the_applied_file_leaves_the_summary_the_apply_left() {
    let ids = [instance_id(), instance_id(), instance_id()];
    let (applied, restarted) = applied_and_restarted(ids);
    assert_c_in(&applied, ids);
    assert_eq!(
        restarted.without_pause_revisions(),
        applied.without_pause_revisions()
    );
}

// (3) The apply stopped after each of its steps from its first record on (C's pause, its applied
// row, its `runtime.instance_bound`, the configuration facts, memory): the Runtime halts, and a
// start of the same root with the applied file leaves the summary a restart after the completed
// apply leaves, with C's applied row recorded once.
#[test]
fn b1_1b_3_an_apply_stopped_after_any_step_restarts_to_the_completed_applys_state() {
    let ids = [instance_id(), instance_id(), instance_id()];
    let reference = applied_and_restarted(ids).1.without_pause_revisions();
    for step in [
        ApplyStep::Paused,
        ApplyStep::Applied,
        ApplyStep::Bound,
        ApplyStep::Configured,
        ApplyStep::Admitted,
    ] {
        let root = TempDir::new().expect("tempdir");
        let states = [(); 3].map(|()| Arc::new(FakeState::default()));
        let bench = start(&root, ids, &states);
        bench
            .host
            .stop_apply_after_for_test(Some(step))
            .expect("arm the stop");
        let (receipt, _, _) = apply(&bench.host, APPLIED, None);
        assert_eq!(
            receipt.state(),
            RuntimeReceiptState::Failed,
            "{step:?}: {receipt:?}"
        );
        assert!(
            bench.host.fatal_error().expect("runtime health").is_some(),
            "{step:?}"
        );
        assert!(bench.host.close().is_err(), "{step:?}: the Runtime halted");
        let restarted = restart(&root, ids, &states);
        assert_eq!(fact_records(&restarted, APPLIED_FACT), 1, "{step:?}");
        let again = summary(&restarted);
        assert!(restarted.fatal_error().expect("runtime health").is_none());
        restarted.close().expect("close the restarted host");
        assert_eq!(again.without_pause_revisions(), reference, "{step:?}");
    }
}

/// The problem of the refusal `outcome` carries.
fn problem(outcome: Option<Outcome>) -> String {
    let outcome = outcome.expect("the refusal's outcome");
    assert_eq!(
        outcome.code().as_str(),
        HostCode::InstanceChangeRefused.as_str(),
        "{outcome:?}"
    );
    outcome
        .value("instance_change_problem")
        .and_then(serde_json::Value::as_str)
        .expect("the problem")
        .to_owned()
}

/// The reader's answer for the file that adds C, changed by `change`.
fn adds_c_but(
    state_root: &Path,
    ids: [InstanceId; 3],
    change: impl Fn(&mut AppliedConfiguration) + Send + Sync + 'static,
) -> Answer {
    let state_root = state_root.to_path_buf();
    Box::new(move || {
        let mut applied = adds_c(&state_root, ids);
        change(&mut applied);
        Ok(applied)
    })
}

/// A registration bound by discovery that the test's table never discovers.
struct NeverDiscovered;

impl DeferredInstanceRegistration for NeverDiscovered {
    fn resolve(
        self: Box<Self>,
        _report: &MumuDiscoveryReport,
    ) -> Result<InstanceSpec, InstanceChangeRefusal> {
        Err(InstanceChangeRefusal::new(
            InstanceChangeProblem::DiscoveryFailed,
        ))
    }
}

// (4) The refusals of an apply, each Denied `instance_change_refused` with its problem, its request
// recorded as its client command, `command.received` and `command.rejected` alone, and the summary,
// the Runtime's facts and the backend table as they were: a part named (`candidate_name_invalid`);
// a hash out of form, and one the read file does not have (`config_changed`); a change that is no
// add (C changed, B removed, no change), and an add whose entry the first-start rule does not hold
// (`unsupported_change`); the reader's refusals as they are (`not_single_instance`, and
// `candidate_invalid` for a resource package a start refuses); an add bound by discovery whose
// discovery fails (`discovery_failed`); an add over which B's instruction value would be
// superseded (`other_instances_affected`); an add whose subsystems are not those in use
// (`subsystems_changed`).
#[test]
fn b1_1b_4_a_refused_apply_records_its_refusal_alone_and_changes_nothing() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = [(); 3].map(|()| Arc::new(FakeState::default()));
    let bench = start(&root, ids, &states);
    let host = &bench.host;
    let b_cooldown = instance_key(&id_text(ids[1]), STUCK_RECOVERY_COOLDOWN_SECS);
    let (set, _, _) = ask(
        host,
        RuntimeOperation::ConfigureSettings {
            changes: vec![ConfigSettingChange {
                key: b_cooldown.clone(),
                value: Some(json!(120)),
            }],
            expected_version: None,
        },
    );
    assert_eq!(set.state(), RuntimeReceiptState::Completed, "{set:?}");
    let state_root = root.path();
    let reader_refusal =
        |refusal: InstanceChangeRefusal| -> Answer { Box::new(move || Err(refusal.clone())) };
    let kind_of = |kind: InstanceChangeKind, instance: Option<(&'static str, usize)>| {
        adds_c_but(state_root, ids, move |applied| {
            applied.candidate.kind = kind;
            applied.candidate.instance = instance.map(|(alias, at)| (alias.to_owned(), ids[at]));
            applied.added = None;
        })
    };
    let cases: Vec<(&str, Option<&str>, Answer, InstanceChangeProblem)> = vec![
        (
            APPLIED,
            Some("actingd.config.json.new-1.part"),
            adds_c_answer(state_root, ids),
            InstanceChangeProblem::CandidateNameInvalid,
        ),
        (
            "sha256:00",
            None,
            adds_c_answer(state_root, ids),
            InstanceChangeProblem::ConfigChanged,
        ),
        (
            APPLIED,
            None,
            adds_c_but(state_root, ids, |applied| {
                applied.candidate.config_sha256 = IN_USE.to_owned();
            }),
            InstanceChangeProblem::ConfigChanged,
        ),
        (
            APPLIED,
            None,
            kind_of(InstanceChangeKind::Change, Some((A, 0))),
            InstanceChangeProblem::UnsupportedChange,
        ),
        (
            APPLIED,
            None,
            kind_of(InstanceChangeKind::Remove, Some((B, 1))),
            InstanceChangeProblem::UnsupportedChange,
        ),
        (
            APPLIED,
            None,
            kind_of(InstanceChangeKind::Unchanged, None),
            InstanceChangeProblem::UnsupportedChange,
        ),
        (
            APPLIED,
            None,
            adds_c_but(state_root, ids, |applied| {
                let host = std::mem::replace(
                    &mut applied.host,
                    RuntimeHostConfig::new(Path::new("unused"), SALT),
                );
                applied.host = host.with_start_paused(BTreeSet::new());
            }),
            InstanceChangeProblem::UnsupportedChange,
        ),
        (
            APPLIED,
            None,
            reader_refusal(
                InstanceChangeRefusal::new(InstanceChangeProblem::NotSingleInstance)
                    .with_keys(["bind_host".to_owned()]),
            ),
            InstanceChangeProblem::NotSingleInstance,
        ),
        (
            APPLIED,
            None,
            reader_refusal(
                InstanceChangeRefusal::new(InstanceChangeProblem::CandidateInvalid)
                    .with_alias(C)
                    .caused_by(Outcome::relayed("resource_package_missing")),
            ),
            InstanceChangeProblem::CandidateInvalid,
        ),
        (
            APPLIED,
            None,
            adds_c_but(state_root, ids, |applied| {
                applied.added = Some(AddedInstance::Deferred(Box::new(NeverDiscovered)));
            }),
            InstanceChangeProblem::DiscoveryFailed,
        ),
        (
            APPLIED,
            None,
            adds_c_but(state_root, ids, move |applied| {
                for row in &mut applied.candidate.manifest.parameters {
                    if row.key == instance_key(&id_text(ids[1]), STUCK_RECOVERY_COOLDOWN_SECS) {
                        row.value = FactScalar::Integer(300);
                        row.source = ConfigParameterSource::Explicit;
                    }
                }
            }),
            InstanceChangeProblem::OtherInstancesAffected,
        ),
        (
            APPLIED,
            None,
            adds_c_but(state_root, ids, |applied| {
                applied.candidate.manifest.subsystems.push(ConfigSubsystem {
                    name: "recognition_packages".to_owned(),
                    enabled: true,
                    outcome: Outcome::relayed("config_subsystem_configured"),
                });
            }),
            InstanceChangeProblem::SubsystemsChanged,
        ),
    ];
    for (sha256, part, answer, expected) in cases {
        bench.reader.answer(answer);
        let before = summary(host);
        let facts = host.runtime_fact_snapshot().expect("the facts").records;
        let (receipt, outcome, request_id) = apply(host, sha256, part);
        assert_eq!(
            receipt.state(),
            RuntimeReceiptState::Denied,
            "{expected:?}: {receipt:?}"
        );
        assert_eq!(problem(outcome), expected.as_str());
        assert_eq!(
            of_request(host, request_id)
                .iter()
                .map(PersistedEvent::event_type)
                .collect::<Vec<_>>(),
            [
                EventType::CliCommand,
                EventType::CommandReceived,
                EventType::CommandRejected
            ],
            "{expected:?}"
        );
        assert_eq!(summary(host), before, "{expected:?}: nothing changes");
        assert_eq!(
            host.runtime_fact_snapshot().expect("the facts").records,
            facts,
            "{expected:?}: no fact changes"
        );
        assert!(bench.table.registered.lock().expect("the table").is_empty());
    }
    assert!(bench.reader.adopted.lock().expect("the reader").is_empty());
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// ---- The scheduler workbench after an apply: composer mode, `gate_rl1b`'s fixtures.

const GAME_B: &str = "fixture-game-b";
const SERVER_B: &str = "fixture-server-b";
const RULE_1: &str = "fixture.observe";
const PACKAGE_1: &str = "fixture.observe";
const RULE_B: &str = "fixture.other";
const PACKAGE_B: &str = "fixture.other";
/// The least `standard_packs.check_interval_ms`, within the fixture scheduler's lease TTL.
const SHORT_INTERVAL_MS: u64 = 1_000;

/// The composer's policy facts of `bound` (alias, game, server).
fn composer_facts(bound: &[(&str, &str, &str)]) -> EvaluationFacts {
    let mut facts = policy_facts();
    facts.outcomes.clear();
    facts.instances = bound
        .iter()
        .map(|(alias, game, server)| InstanceSnapshot {
            instance_id: (*alias).to_owned(),
            server_id: (*server).to_owned(),
            game_id: (*game).to_owned(),
            host_id: "fixture-host-a".to_owned(),
            available: true,
            capability_operation_ids: vec![
                actingcommand_policy::STANDARD_PACK_OPERATION_ID.to_owned(),
            ],
            preferred_task_ids: Vec::new(),
        })
        .collect();
    facts
}

/// `standard_packs.cached_generations = 0` and the least check interval.
fn composer_manifest() -> RuntimeConfigManifest {
    let mut parameters = vec![
        ConfigParameter {
            key: actingcommand_runtime_config::STANDARD_PACKS_CACHED_GENERATIONS.to_owned(),
            value: FactScalar::Integer(0),
            source: ConfigParameterSource::Explicit,
            settable: false,
        },
        ConfigParameter {
            key: actingcommand_runtime_config::STANDARD_PACKS_CHECK_INTERVAL_MS.to_owned(),
            value: FactScalar::DurationMs(SHORT_INTERVAL_MS),
            source: ConfigParameterSource::Explicit,
            settable: false,
        },
    ];
    actingcommand_runtime_config::annotate_settable(&mut parameters)
        .expect("every key is in the key table");
    RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters,
    }
}

/// A game root of `game` registering `package` with the one rule `rule_id` on it, due at every
/// evaluation of the fixture's instant (catalog-a's rule and profiles, `suffix` naming them; no
/// pool, no event), as `gate_rl1b`'s second game.
fn place(packs: &Path, game: &str, server: &str, rule_id: &str, package: &str, suffix: &str) {
    write_json(
        &packs.join(game).join("bundle.json"),
        &bundle(game, server, &[package]),
    );
    super::gate_442_rem1::write_package(&packs.join(game).join(package), package, None, None);
    write_json(
        &packs.join(game).join("schedule.json"),
        &json!({
            "schema_version": "actingcommand.schedule.v1",
            "requires": [],
            "rules": [rule(rule_id, package, 100, None)],
            "pools": [],
            "activity": profiles(suffix, None),
            "timeline": [],
            "held": []
        }),
    );
}

/// One cycle at the fixture's instant with the monotonic clock at `monotonic_ms`, over `facts`.
fn cycle(
    host: &RuntimeHost,
    clock: &ManualRuntimeClock,
    facts: &EvaluationFacts,
    monotonic_ms: u64,
) -> PolicyCycle {
    clock.set_unix_ms(POLICY_NOW_UNIX_MS);
    clock.set_monotonic_ms(monotonic_ms);
    let sample_capacity = host.capacity_sampler_for_test().expect("capacity owner");
    sample_capacity().expect("capacity sample");
    host.evaluate_policy_cycle_with_test_inputs(
        facts,
        &resources(&[POOL_A]),
        EvaluationTime {
            unix_ms: POLICY_NOW_UNIX_MS,
            monotonic_ms: POLICY_NOW_UNIX_MS,
        },
        7,
        PolicyTrigger::Recovery,
    )
    .unwrap_or_else(|error| panic!("cycle at {monotonic_ms}: {error}"))
}

/// The intent `cycle` selected for `task_id` on `alias`.
fn intent_of(cycle: &PolicyCycle, task_id: &str, alias: &str) -> Option<DispatchIntent> {
    cycle.evaluation.as_ref().and_then(|evaluation| {
        evaluation
            .dispatch_intents
            .iter()
            .find(|intent| intent.task_id == task_id && intent.instance_id == alias)
            .cloned()
    })
}

/// Admits `intent` of `cycle` with no approval fact: granted.
fn admit(host: &RuntimeHost, cycle: &PolicyCycle, intent: &DispatchIntent) -> PolicyRunContext {
    let evaluation = cycle.evaluation.as_ref().expect("an evaluation");
    let reasons = evaluation
        .reason_chains
        .iter()
        .find(|chain| chain.id == intent.reason_chain_id)
        .expect("the intent's reason chain")
        .clone();
    let context = PolicyAdmissionContext {
        fact_ledger_position: intent.input_ledger_position,
        fact_snapshot_id: intent.fact_snapshot_id.clone(),
        approval_fact_ids: BTreeSet::new(),
        fencing_owner_epoch: host.runtime_info().owner_epoch(),
        now_unix_ms: intent.prerequisites.evaluated_at_unix_ms,
    };
    let PolicyDispatchAdmission::Granted { context } = host
        .admit_policy_dispatch(intent, &reasons, &context)
        .unwrap_or_else(|error| panic!("admit {}: {error}", intent.task_id))
    else {
        panic!("{} is granted", intent.task_id);
    };
    *context
}

/// `config` in composer mode over `packs` on `clock`, with the policy inputs of `facts`.
fn composer_settings(
    config: RuntimeHostConfig,
    clock: &Arc<ManualRuntimeClock>,
    packs: &Path,
    facts: &EvaluationFacts,
) -> RuntimeHostConfig {
    config
        .with_policy_inputs(PolicyInputSnapshot::new(facts.clone(), policy_resources()))
        .with_runtime_clock(clock.clone())
        .with_standard_packs_root(Some(packs.to_owned()))
        .with_standard_pack_schedule(true)
        .with_config_manifest(composer_manifest())
}

// (5) Composer mode, A playing game A and C (to add) game B, both roots placed. A's rule is
// dispatched and its run holds its lease; C is added (its game no instance ran), and the next check
// composes game B and activates a new generation; A's dispatch then settles and its lease ends,
// and A is never paused. C, paused, is dispatched nothing; once resumed, its rule is dispatched and
// granted.
#[test]
fn b1_1b_5_an_added_games_new_generation_leaves_a_dispatched_run_and_dispatches_the_new_one() {
    let state = TempDir::new().expect("state root");
    let packs = TempDir::new().expect("standard-pack root");
    let (a, c) = (POLICY_INSTANCE_ALIAS, POLICY_INSTANCE_ALIAS_B);
    let ids = [instance_id(), instance_id()];
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    place(packs.path(), GAME_A, SERVER_A, RULE_1, PACKAGE_1, "");
    place(packs.path(), GAME_B, SERVER_B, RULE_B, PACKAGE_B, "-b");
    let before = composer_facts(&[(a, GAME_A, SERVER_A)]);
    let after = composer_facts(&[(a, GAME_A, SERVER_A), (c, GAME_B, SERVER_B)]);
    let provider = Arc::new(
        FakeProvider::from_entries([
            (a.to_owned(), ids[0], Arc::new(FakeState::default())),
            (c.to_owned(), ids[1], Arc::new(FakeState::default())),
        ])
        .with_inventory([a.to_owned()]),
    );
    let table = Arc::new(Table {
        provider: Arc::clone(&provider),
        registered: Mutex::new(Vec::new()),
    });
    let answer: Answer = {
        let (state_root, packs_root) = (state.path().to_owned(), packs.path().to_owned());
        let (clock, after) = (Arc::clone(&clock), after.clone());
        Box::new(move || {
            Ok(AppliedConfiguration {
                candidate: ReassembledCandidate {
                    config_sha256: APPLIED.to_owned(),
                    kind: InstanceChangeKind::Add,
                    instance: Some((c.to_owned(), ids[1])),
                    changed_members: Vec::new(),
                    manifest: composer_manifest(),
                    discovery_bound: BTreeSet::new(),
                },
                host: composer_settings(
                    RuntimeHostConfig::new(&state_root, SALT),
                    &clock,
                    &packs_root,
                    &after,
                )
                .with_config_selection(selection(APPLIED))
                .with_instance_order(vec![a.to_owned(), c.to_owned()])
                .with_start_paused(BTreeSet::from([ids[1]])),
                added: Some(AddedInstance::Registered(spec_of(c, ids[1]))),
            })
        })
    };
    let reader = FileReader::new(answer);
    let offered: Arc<dyn InstanceRegistry> = Arc::clone(&table) as Arc<dyn InstanceRegistry>;
    let provider: Arc<dyn ExecutionBackendProvider> = provider;
    let host = RuntimeHost::start_with_provider(
        composer_settings(config(&state), &clock, packs.path(), &before)
            .with_config_selection(selection(IN_USE))
            .with_instance_order(vec![a.to_owned()])
            .with_instance_reassembler(Arc::clone(&reader) as Arc<dyn InstanceReassembler>),
        move |startup| {
            startup.offer_instance_registry(offered);
            Ok(provider)
        },
    )
    .expect("the workbench host");

    let first = cycle(&host, &clock, &before, 0);
    let generation = host
        .active_policy_catalog()
        .expect("the active catalog")
        .expect("a composed generation");
    let dispatched = intent_of(&first, RULE_1, a).expect("A's rule is due");
    let context = admit(&host, &first, &dispatched);

    let (receipt, outcome, _) = apply(&host, APPLIED, None);
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?} {outcome:?}"
    );
    assert_eq!(*table.registered.lock().expect("the table"), [c]);

    let second = cycle(&host, &clock, &after, SHORT_INTERVAL_MS);
    let newer = host
        .active_policy_catalog()
        .expect("the active catalog")
        .expect("a composed generation");
    assert!(
        newer.catalog_version() > generation.catalog_version(),
        "game B is composed into a new generation"
    );
    assert!(intent_of(&second, RULE_B, c).is_none(), "C is paused");
    host.complete_policy_dispatch(&dispatched.decision_id)
        .expect("A's dispatch settles after the new generation");
    host.release_policy_dispatch_lease_for_test(&context)
        .expect("end A's lease");
    let held = summary(&host);
    assert!(!held.instance_pauses.contains_key(a), "{held:?}");
    assert_eq!(held.global_pause, None);

    let resumed = resume(&host, instance_scope(c), 5135);
    assert_eq!(
        resumed.state(),
        RuntimeReceiptState::Completed,
        "{resumed:?}"
    );
    let third = cycle(&host, &clock, &after, 2 * SHORT_INTERVAL_MS);
    let for_c = intent_of(&third, RULE_B, c).expect("C's rule is dispatched once C is resumed");
    let c_context = admit(&host, &third, &for_c);
    host.complete_policy_dispatch(&for_c.decision_id)
        .expect("C's dispatch settles");
    host.release_policy_dispatch_lease_for_test(&c_context)
        .expect("end C's lease");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the workbench host");
}
