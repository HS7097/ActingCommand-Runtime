// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #513 B1-1b (the coordinator's shape for changing instances while the Runtime runs): the
// apply of `ApplyInstanceChange` of one instance added (`instance_add.rs`). The host runs A and B on
// default fake devices, with a manifest of each one's stuck-recovery rows and `bind_port`, the
// policy inputs of A and B, its configuration order A, B and the selection of the file in use. A
// scripted reader of the daemon's configuration answers an apply as the test sets it, by default
// with the file that adds C (a device instance whose entry declares `start_paused`, its own rows,
// its policy row, its recognition package and the order A, B, C), written out on its own
// (`applied_host`), not by the settings a restart of that file starts with (`file_settings`); a
// test's backend table resolves C as the fake provider, which holds C from the start and
// advertises only A and B, would resolve it, and answers a discovery as the test sets it. A restart
// of the applied file is a start of the same root with that file's configuration and the provider
// advertising A, B and C. Pauses are compared without their revision (the coordinator's shape). The
// composer test is the scheduler workbench's, on `gate_rl1b`'s fixtures, every cycle the host's own
// evaluation over the policy inputs it holds.

use super::gate_369_s6c::{GATE_WAIT, instance_scope, of_request, resume};
use super::gate_369s5::direct_run_package;
use super::gate_rl1b::{
    GAME_A, POOL_A, SERVER_A, bundle, pool, profiles, resources, rule, schedule_a, write_json,
};
use super::*;
use crate::codes::InstanceChangeProblem;
use crate::fact_store::{
    POLICY_INSTANCE_AVAILABLE_KEY, POLICY_INSTANCE_CAPABILITIES_KEY,
    POLICY_INSTANCE_PREFERRED_TASKS_KEY,
};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    ConfigParameter, ConfigParameterSource, ConfigSelection, ConfigSettingChange, ConfigSubsystem,
    FactScalar, INSTANCE_ADDED_PAUSE_REASON, InstanceBindingSource, InstanceChangeKind,
    InstancePauseStage, RequestId, RuntimeConfigManifest, RuntimePayload,
};
use actingcommand_device::{
    AdbConfig, CaptureBackendChoice, CaptureBackendConfig, DeviceTarget, DiscoveredMumuInstance,
    MaaTouchConfig, MumuDiscoveryReport, MumuManagerSource, MumuManagerVersion, TouchBackendChoice,
    TouchBackendConfig,
};
use actingcommand_runtime_config::{STUCK_RECOVERY, STUCK_RECOVERY_COOLDOWN_SECS, instance_key};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const A: &str = "b1_1b.a";
const B: &str = "b1_1b.b";
const C: &str = "b1_1b.c";
/// The hashes of the file in use and of the file that adds C.
const IN_USE: &str = "sha256:1111111111111111111111111111111111111111111111111111111111111111";
const APPLIED: &str = "sha256:2222222222222222222222222222222222222222222222222222222222222222";
const SALT: &[u8] = b"runtime-host-test-salt";
const NEXT_GROUP_PHONE: &str = "TESTGROUPPHONE52";
/// The fact of the held pauses and the fact of the entries whose first-start pause was applied.
const PAUSES: &str = "host.scheduling_pause";
const APPLIED_FACT: &str = "host.start_pause_applied";
/// The game and server of every instance of the file, and C's game in a test that adds a game.
const GAME: &str = "fixture-game-a";
const SERVER: &str = "fixture-server-a";
const NEW_GAME: &str = "fixture-game-b";
/// The emulator index a test's discovery reports C at.
const C_INDEX: u16 = 5;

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

/// A manifest of `ids`' rows and `bind_port` (`settable` from the key table). Workflow #515
/// NO-WAKE: the file writes `device_state.screen_asleep` `wake`, under which the handset rows'
/// start gate wakes a dark screen, the behaviour they were written for.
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
    parameters.push(ConfigParameter {
        key: "device_state.screen_asleep".to_owned(),
        value: FactScalar::String("wake".to_owned()),
        source: ConfigParameterSource::Explicit,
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

/// The policy row of `alias` on `game`, the fixture's host and server.
fn policy_row(alias: &str, game: &str) -> InstanceSnapshot {
    InstanceSnapshot {
        instance_id: alias.to_owned(),
        server_id: SERVER.to_owned(),
        game_id: game.to_owned(),
        host_id: "fixture-host-a".to_owned(),
        available: true,
        capability_operation_ids: vec!["operation.observe".to_owned()],
        preferred_task_ids: Vec::new(),
    }
}

/// The policy inputs of `aliases`, each on the fixture's host, server and game.
fn policy(aliases: &[&str]) -> PolicyInputSnapshot {
    let mut facts = policy_facts();
    facts.outcomes.clear();
    facts.instances = aliases
        .iter()
        .map(|alias| policy_row(alias, GAME))
        .collect();
    PolicyInputSnapshot::new(facts, policy_resources())
}

/// Where the file names C's recognition package under `root` (nothing is there: its marks do not
/// read, and the binding is kept as a start keeps such a binding).
fn recognition_package(root: &Path) -> PathBuf {
    root.join("b1-1b-recognition-c")
}

/// `config` with the settings a start of the file in use (A and B) or, when `added`, of the file
/// that adds C takes on `root`: its manifest, selection, order, policy inputs and C's
/// `start_paused` and recognition package.
fn file_settings(
    config: RuntimeHostConfig,
    root: &Path,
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
        config
            .with_start_paused(BTreeSet::from([ids[2]]))
            .with_recognition_packages(BTreeMap::from([(C.to_owned(), recognition_package(root))]))
    } else {
        config
    }
}

/// What the reader hands the host for the file that adds C (C on `game_c`), written out on its own
/// and not by `file_settings`: the file in use's policy inputs with C's row last, the order with C
/// last, C's `start_paused` and recognition package, the manifest of A, B and C, and the applied
/// file's selection. A restart of the file starts with `file_settings`, so an equal summary says
/// the apply took what a start takes from the file.
fn applied_host(state_root: &Path, ids: [InstanceId; 3], game_c: &str) -> RuntimeHostConfig {
    let mut facts = policy(&[A, B]).facts().clone();
    facts.instances.push(policy_row(C, game_c));
    RuntimeHostConfig::new(state_root, SALT)
        .with_config_selection(ConfigSelection {
            config_generation: None,
            config_sha256: APPLIED.to_owned(),
            defaults_sha256: actingcommand_runtime_config::shipped_defaults_sha256(),
        })
        .with_recognition_packages(BTreeMap::from([(
            C.to_owned(),
            recognition_package(state_root),
        )]))
        .with_start_paused(BTreeSet::from([ids[2]]))
        .with_instance_order(vec![A.to_owned(), B.to_owned(), C.to_owned()])
        .with_policy_inputs(PolicyInputSnapshot::new(facts, policy_resources()))
        .with_config_manifest(manifest(&ids))
}

/// C's registration, a device instance on the default target.
pub(super) fn spec_of(alias: &str, id: InstanceId) -> InstanceSpec {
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

/// The reader's answer for the file that adds C on `game_c`, read for `state_root`.
fn adds_c_on(state_root: &Path, ids: [InstanceId; 3], game_c: &str) -> AppliedConfiguration {
    AppliedConfiguration {
        candidate: ReassembledCandidate {
            config_sha256: APPLIED.to_owned(),
            kind: InstanceChangeKind::Add,
            instance: Some((C.to_owned(), ids[2])),
            changed_members: Vec::new(),
            manifest: manifest(&ids),
            discovery_bound: BTreeSet::new(),
            added_binding: None,
        },
        host: applied_host(state_root, ids, game_c),
        added: Some(AddedInstance::Registered(spec_of(C, ids[2]))),
        application_id: None,
    }
}

/// The reader's answer for the file that adds C on the fixture's game, read for `state_root`.
fn adds_c(state_root: &Path, ids: [InstanceId; 3]) -> AppliedConfiguration {
    adds_c_on(state_root, ids, GAME)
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

    fn reassemble_binding(
        &self,
        config_sha256: &str,
        _expected: &actingcommand_contract::HandsetBindingExpectation,
        _dry_run: bool,
        discovered: &[DiscoveredPlace],
    ) -> Result<AppliedConfiguration, InstanceChangeRefusal> {
        self.reassemble_configuration(config_sha256, discovered)
    }

    fn verify_binding(
        &self,
        config_sha256: &str,
        _expected: &actingcommand_contract::HandsetBindingExpectation,
        _dry_run: bool,
    ) -> Result<(), InstanceChangeRefusal> {
        let asked = self.asked.lock().expect("questions");
        if asked.last().map(String::as_str) == Some(config_sha256) {
            Ok(())
        } else {
            Err(InstanceChangeRefusal::new(
                InstanceChangeProblem::ConfigChanged,
            ))
        }
    }

    fn adopt_binding(
        &self,
        config_sha256: &str,
        _expected: &actingcommand_contract::HandsetBindingExpectation,
    ) -> bool {
        self.adopt(config_sha256)
    }

    fn reassemble_group_binding(
        &self,
        config_sha256: &str,
        expected: &actingcommand_contract::HandsetGroupBindingExpectation,
        _dry_run: bool,
        discovered: &[DiscoveredPlace],
    ) -> Result<AppliedGroupBinding, InstanceChangeRefusal> {
        use super::gate_398_rd1b::{bound, handset_registration};
        use actingcommand_contract::{DeviceBoundVia, DeviceSystem, Sha256Fingerprint};

        let file = self.reassemble_configuration(config_sha256, discovered)?;
        let members = expected
            .source
            .members
            .iter()
            .map(|member| {
                let phone = match member.system {
                    DeviceSystem::Android => bound(&member.instance_alias, NEXT_GROUP_PHONE),
                    DeviceSystem::Ios => HandsetEndpoint::Ios(Some(KeyedHandsetBinding::new(
                        Sha256Fingerprint::stored(format!("sha256:{}", "5a".repeat(32)))
                            .expect("the new phone"),
                        POLICY_NOW_UNIX_MS,
                        DeviceBoundVia::Cli,
                    ))),
                };
                InstanceSpec::real(handset_registration(
                    &member.instance_alias,
                    member.instance_id,
                    phone,
                ))
            })
            .collect();
        Ok(AppliedGroupBinding {
            candidate: file.candidate,
            host: file.host,
            members,
        })
    }

    fn verify_group_binding(
        &self,
        config_sha256: &str,
        _expected: &actingcommand_contract::HandsetGroupBindingExpectation,
        _dry_run: bool,
    ) -> Result<(), InstanceChangeRefusal> {
        let asked = self.asked.lock().expect("questions");
        if asked.last().map(String::as_str) == Some(config_sha256) {
            Ok(())
        } else {
            Err(InstanceChangeRefusal::new(
                InstanceChangeProblem::ConfigChanged,
            ))
        }
    }

    fn adopt_group_binding(
        &self,
        config_sha256: &str,
        _expected: &actingcommand_contract::HandsetGroupBindingExpectation,
    ) -> bool {
        self.adopt(config_sha256)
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
/// registration, and answers a discovery with `report` (none: the discovery fails).
struct Table {
    provider: Arc<FakeProvider>,
    registered: Mutex<Vec<String>>,
    report: Option<MumuDiscoveryReport>,
}

impl InstanceRegistry for Table {
    fn stage_replacement(&self, spec: InstanceSpec) -> RuntimeHostResult<StagedInstance> {
        ExecutionBackendRegistry::from_assembly(ProviderAssembly {
            instances: Vec::new(),
            vision: None,
            discovery: None,
        })?
        .stage_instance(spec)
    }

    fn replace_registered_group(
        &self,
        staged: &[StagedInstance],
        dry_run: bool,
    ) -> RuntimeHostResult<()> {
        if !dry_run {
            let mut entries = self.provider.replaced.lock().expect("the replacements");
            for member in staged {
                entries.insert(member.alias().to_owned(), member.resolved().clone());
            }
        }
        Ok(())
    }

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
        self.report.clone().ok_or_else(|| {
            Box::new(InstanceDiscoveryFailure {
                code: "instance_discovery_unavailable",
                error: actingcommand_device::DeviceError::fatal("no discovery in this test"),
            })
        })
    }

    /// Workflow #513 B1-3a: the fake provider keeps every instance it holds; a retirement is
    /// noted as the alias prefixed with `-` among the registrations.
    fn retire_registered(&self, alias: &str, _instance_id: InstanceId) -> RuntimeHostResult<()> {
        self.registered
            .lock()
            .expect("the registrations")
            .push(format!("-{alias}"));
        Ok(())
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

/// What a start of the file in use differs in from the module's: its Runtime clock, C's
/// resolution by the fake provider (and so by the table), and the table's discovery.
#[derive(Default)]
struct Setup {
    clock: Option<Arc<ManualRuntimeClock>>,
    resolved_c: Option<ResolvedExecutionInstance>,
    report: Option<MumuDiscoveryReport>,
}

/// A start of `root` running the file in use (A and B), with the reader and the table.
fn start(root: &TempDir, ids: [InstanceId; 3], states: &[Arc<FakeState>; 3]) -> Bench {
    start_with(root, ids, states, Setup::default())
}

/// [`start`] as `setup` says.
fn start_with(
    root: &TempDir,
    ids: [InstanceId; 3],
    states: &[Arc<FakeState>; 3],
    setup: Setup,
) -> Bench {
    let Setup {
        clock,
        resolved_c,
        report,
    } = setup;
    let provider = match resolved_c {
        Some(resolved) => provider(ids, states, false).with_resolved_for(C, resolved),
        None => provider(ids, states, false),
    };
    let provider = Arc::new(provider);
    let reader = FileReader::new(adds_c_answer(root.path(), ids));
    let table = Arc::new(Table {
        provider: Arc::clone(&provider),
        registered: Mutex::new(Vec::new()),
        report,
    });
    let offered: Arc<dyn InstanceRegistry> = Arc::clone(&table) as Arc<dyn InstanceRegistry>;
    let provider: Arc<dyn ExecutionBackendProvider> = provider;
    let settings = file_settings(config(root), root.path(), ids, false)
        .with_instance_reassembler(Arc::clone(&reader) as Arc<dyn InstanceReassembler>);
    let settings = match clock {
        Some(clock) => settings.with_runtime_clock(clock),
        None => settings,
    };
    let host = RuntimeHost::start_with_provider(settings, move |startup| {
        startup.offer_instance_registry(offered);
        Ok(provider)
    })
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
        file_settings(config(root), root.path(), ids, true),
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
            with_paused_tasks: false,
            with_device: false,
            expected_binding: None,
            expected_group_binding: None,
        },
    )
}

/// A client that wants to tap on `alias` (`id`) once: it asks the instance's lease, waits for its turn in
/// the device's queue, and with the lease it taps and lets it go.
struct Tapper<'a> {
    host: &'a RuntimeHost,
    alias: &'a str,
    id: InstanceId,
    connection: u64,
}

impl Tapper<'_> {
    /// The lease asked for: granted, waiting in the queue or refused.
    fn asks(&self) -> RuntimeReceipt {
        let holder = IdentifierIssuer::new()
            .expect("identifier issuer")
            .mint_holder_id()
            .expect("holder");
        let policy = LeaseQueuePolicy::new(LeasePriority::Normal, 30_000).expect("queue policy");
        super::gate_369_s6c::send(
            self.host,
            RuntimeOperation::queue_lease(self.alias, holder, policy),
            self.connection,
        )
    }

    /// The lease asked for while `change` is made: its sessions are closed, and it did not look at the
    /// device's queue again yet. The client's answer and the change's.
    fn asks_during_the_close<T: Send>(
        &self,
        change: impl FnOnce() -> T + Send,
    ) -> (RuntimeReceipt, T) {
        let (closed, go_on) = handset::members::stop_at(self.host, MembershipPoint::SessionClosed);
        thread::scope(|scope| {
            let changing = scope.spawn(change);
            closed
                .recv_timeout(GATE_WAIT)
                .expect("the sessions are closed");
            let asked = self.asks();
            go_on.send(()).expect("let the change go on");
            (asked, changing.join().expect("the change's thread"))
        })
    }

    /// The lease asked for before `change` is made and met by the device's queue after it: the request
    /// named its instance as it was registered before. The client's answer and the change's.
    fn asks_before<T>(&self, change: impl FnOnce() -> T) -> (RuntimeReceipt, T) {
        let (named, go_on) = handset::members::stop_at(self.host, MembershipPoint::LeaseAsked);
        thread::scope(|scope| {
            let asking = scope.spawn(|| self.asks());
            named
                .recv_timeout(GATE_WAIT)
                .expect("the request named its instance");
            let changed = change();
            go_on.send(()).expect("let the request go on");
            (asking.join().expect("the client's thread"), changed)
        })
    }

    /// Whether the client whose request was answered `asked` tapped: at once with the lease granted, at its
    /// turn when it waits, never when it was refused.
    fn taps_in_turn(&self, asked: &RuntimeReceipt) -> bool {
        let send = |operation| super::gate_369_s6c::send(self.host, operation, self.connection);
        let granted = |receipt: &RuntimeReceipt| match receipt.result() {
            Some(RuntimeResult::LeaseGranted { token }) => Some(token.clone()),
            _ => None,
        };
        let mut held = granted(asked);
        if asked.state() == RuntimeReceiptState::Queued {
            // The host's own sweep may be at the queue as this pump is, which then grants nothing.
            wait_until(GATE_WAIT, || {
                self.host
                    .pump_for_test(self.id)
                    .expect("a pump of the queue");
                held = granted(&send(RuntimeOperation::PollQueuedLease {
                    queued_request_id: asked.request_id(),
                }));
                held.is_some()
            });
        }
        let Some(token) = held else {
            return false;
        };
        let tapped = send(RuntimeOperation::Input {
            token: token.clone(),
            action: InputAction::Tap { x: 10, y: 20 },
            frame: None,
        });
        assert_eq!(tapped.state(), RuntimeReceiptState::Completed, "{tapped:?}");
        let released = send(RuntimeOperation::ReleaseLease { token });
        assert_eq!(
            released.state(),
            RuntimeReceiptState::Completed,
            "{released:?}"
        );
        true
    }
}

/// The client whose lease request was answered `asked` was told that its instance changed meanwhile.
#[track_caller]
fn assert_asked_too_late(host: &RuntimeHost, asked: &RuntimeReceipt, label: &str) {
    assert_eq!(
        asked.state(),
        RuntimeReceiptState::Denied,
        "{label}: {asked:?}"
    );
    assert_eq!(
        asked.error_projection().map(|error| error.code),
        Some(RuntimeErrorCode::RuntimeBusy),
        "{label}: {asked:?}"
    );
    let refused = host
        .failure_outcome_for_test(asked.request_id())
        .expect("the refusals")
        .expect("the refusal's outcome");
    assert!(
        refused.is(HostCode::RuntimeInstanceIdentityMismatch),
        "{label}: {refused:?}"
    );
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

/// What each `runtime.instance_bound` of `alias` in the root's ledger records of its binding: its
/// source, and the index and name a discovery gave.
type BoundRecord = (InstanceBindingSource, Option<u16>, Option<String>);

fn bound_records(host: &RuntimeHost, alias: &str) -> Vec<BoundRecord> {
    host.query_persisted_events_for_test(EventQuery {
        event_type: Some(EventType::RuntimeInstanceBound),
        ..EventQuery::default()
    })
    .expect("the binding records")
    .iter()
    .filter_map(|event| match event.payload() {
        EventPayload::Runtime(RuntimePayload::InstanceBound(binding))
            if binding.instance_alias() == alias =>
        {
            Some((
                binding.binding_source(),
                binding.discovered_instance_index(),
                binding.discovered_instance_name().map(str::to_owned),
            ))
        }
        _ => None,
    })
    .collect()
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
                paused_tasks: Vec::new(),
                device: None,
            },
        })
    );
}

/// C as the apply leaves it: registered, held by its first-start pause at `released`, named by
/// `host.start_pause_applied`, in the instance table with its place and `start_paused`, its worker
/// and the monitor's alias, its recognition binding (its marks unread), its policy identity and its
/// seeded facts; the configuration's selection the applied file's; no global pause.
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
    let binding = &summary.fact_refresh_bindings[C];
    assert!(binding.path.ends_with("b1-1b-recognition-c"), "{binding:?}");
    assert_eq!(binding.marks, None);
    assert!(
        summary
            .policy_identities
            .iter()
            .any(|identity| identity[0] == C),
        "{summary:?}"
    );
    for key in [
        POLICY_INSTANCE_AVAILABLE_KEY,
        POLICY_INSTANCE_CAPABILITIES_KEY,
        POLICY_INSTANCE_PREFERRED_TASKS_KEY,
    ] {
        assert!(
            summary
                .seeded_facts
                .contains_key(&(C.to_owned(), key.to_owned())),
            "C's {key} is seeded: {summary:?}"
        );
    }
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

// (2) C added, then the host closed and the same root started with the applied file's settings,
// which are not those the reader handed the apply (`file_settings`, `applied_host`): the restart
// restores C's pause (one pause record more) and applies nothing again (no second
// `host.start_pause_applied`); its summary equals the apply's, pauses by scope, alias, reason and
// stage, the recognition bindings, the persons' waits, `config.subsystems` and every policy
// instance's seeded facts included.
#[test]
fn b1_1b_2_a_restart_of_the_applied_file_leaves_the_summary_the_apply_left() {
    let ids = [instance_id(), instance_id(), instance_id()];
    let (applied, restarted) = applied_and_restarted(ids);
    assert_c_in(&applied, ids);
    assert!(
        applied
            .config_facts
            .contains_key(actingcommand_contract::CONFIG_SUBSYSTEMS_FACT_KEY),
        "{applied:?}"
    );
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
    let reference = rootless(applied_and_restarted(ids).1.without_pause_revisions());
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
        assert_eq!(
            rootless(again.without_pause_revisions()),
            reference,
            "{step:?}"
        );
    }
}

/// `summary` with each recognition binding's path cut to its last component: two state roots
/// hold the package each under its own directory, and the summaries of two roots are compared.
fn rootless(mut summary: InstanceStateSummary) -> InstanceStateSummary {
    for binding in summary.fact_refresh_bindings.values_mut() {
        if let Some(name) = binding.path.file_name().map(PathBuf::from) {
            binding.path = name;
        }
    }
    summary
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
        .and_then(Value::as_str)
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

/// The request `request_id`'s records are its client command, `command.received` and
/// `command.rejected` alone.
fn assert_refusal_records_alone(host: &RuntimeHost, request_id: RequestId, label: &str) {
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
        "{label}"
    );
}

// (4) The refusals of an apply, each Denied `instance_change_refused` with its problem, its request
// recorded as its client command, `command.received` and `command.rejected` alone, and the summary,
// the Runtime's facts and the backend table as they were: a part named (`candidate_name_invalid`);
// a hash out of form, and one the read file does not have (`config_changed`); a change that is no
// add (C changed, no change; Workflow #513 B1-3a: a removal is applied, `remove.rs`), and an add
// whose entry the first-start rule does not hold (`unsupported_change`); the reader's refusals as
// they are (`not_single_instance`, and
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
        assert_refusal_records_alone(host, request_id, expected.as_str());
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

// ---- An entry bound by discovery, its discovery the backend table's own.

/// A discovery that reports one running emulator, of index `C_INDEX`.
fn one_emulator() -> MumuDiscoveryReport {
    let version = MumuManagerVersion::parse("6.5.7.0").expect("a four-part version");
    MumuDiscoveryReport {
        source: MumuManagerSource::ExplicitRoot,
        mumu_manager_path: PathBuf::from("C:/fixture/nx_main/MuMuManager.exe"),
        version,
        registry_display_version: None,
        instances: vec![DiscoveredMumuInstance {
            install_root: PathBuf::from("C:/fixture"),
            mumu_manager_path: PathBuf::from("C:/fixture/nx_main/MuMuManager.exe"),
            adb_path: PathBuf::from("C:/fixture/nx_main/adb.exe"),
            instance_index: C_INDEX,
            instance_name: "fixture-c".to_owned(),
            adb_host: Some("127.0.0.1".to_owned()),
            adb_port: Some(16_512),
            running: true,
            player_state: Some("start_finished".to_owned()),
            android_version: Some("12".to_owned()),
            mumu_version: version,
        }],
    }
}

/// C's resolution bound by discovery to the emulator of `C_INDEX`, its name as discovered `name`,
/// as a start resolves an entry bound by discovery.
fn found_at(id: InstanceId, name: &str) -> ResolvedExecutionInstance {
    ResolvedExecutionInstance::new(id, "127.0.0.1:16512").with_adb_endpoint(
        actingcommand_execution_kernel::ResolvedAdbEndpoint::new("127.0.0.1", 16_512, false)
            .with_discovered_binding(
                actingcommand_execution_kernel::DiscoveredInstanceBinding::new(
                    C_INDEX,
                    name,
                    "6.5.7.0",
                    "C:/fixture/nx_main/MuMuManager.exe",
                ),
            ),
    )
}

/// C's entry bound by discovery to the emulator of `C_INDEX`: its registration once the
/// discovery reports that emulator, as the start's resolution completes it.
struct BoundByDiscovery {
    spec: InstanceSpec,
}

impl DeferredInstanceRegistration for BoundByDiscovery {
    fn resolve(
        self: Box<Self>,
        report: &MumuDiscoveryReport,
    ) -> Result<InstanceSpec, InstanceChangeRefusal> {
        if report
            .instances
            .iter()
            .any(|instance| instance.instance_index == C_INDEX)
        {
            Ok(self.spec)
        } else {
            Err(InstanceChangeRefusal::new(
                InstanceChangeProblem::DiscoveryFailed,
            ))
        }
    }
}

/// A start whose table discovers one emulator and resolves C bound to it, named `name`, with the
/// reader answering the file that adds C bound by discovery.
fn start_bound_by_discovery(
    root: &TempDir,
    ids: [InstanceId; 3],
    states: &[Arc<FakeState>; 3],
    name: &str,
) -> Bench {
    let bench = start_with(
        root,
        ids,
        states,
        Setup {
            resolved_c: Some(found_at(ids[2], name)),
            report: Some(one_emulator()),
            ..Setup::default()
        },
    );
    bench
        .reader
        .answer(adds_c_but(root.path(), ids, move |applied| {
            applied.added = Some(AddedInstance::Deferred(Box::new(BoundByDiscovery {
                spec: spec_of(C, ids[2]),
            })));
        }));
    bench
}

// (6) C's entry is bound by discovery: the backend table's own discovery reports its emulator and
// the start's resolution completes it. The apply completes; C is registered, held by its
// first-start pause and in the table, and its `runtime.instance_bound` says it was bound by
// discovery, with the emulator's index and name.
#[test]
fn b1_1b_6_an_entry_bound_by_discovery_comes_in_with_its_discovered_binding() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = [(); 3].map(|()| Arc::new(FakeState::default()));
    let bench = start_bound_by_discovery(&root, ids, &states, "fixture-c");
    let host = &bench.host;
    let (receipt, outcome, _) = apply(host, APPLIED, None);
    assert_c_added(&receipt, ids);
    assert!(outcome.is_none(), "{outcome:?}");
    let after = summary(host);
    assert_eq!(after.registered[C].0, ids[2], "{after:?}");
    assert_eq!(
        after.instance_pauses[C].0, INSTANCE_ADDED_PAUSE_REASON,
        "{after:?}"
    );
    assert_eq!(*bench.table.registered.lock().expect("the table"), [C]);
    assert_eq!(
        bound_records(host, C),
        [(
            InstanceBindingSource::Discovered,
            Some(C_INDEX),
            Some("fixture-c".to_owned())
        )]
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// (7) The discovery's own content does not fit the record the apply writes: the emulator's name as
// discovered is longer than a `runtime.instance_bound` takes, or holds a control character. The
// apply is refused `discovery_failed` before anything is written: its request's records are its
// command, `command.received` and `command.rejected` alone, the summary, the Runtime's facts and
// the backend table as they were, no `runtime.instance_bound` of C, and the Runtime runs on.
#[test]
fn b1_1b_7_a_discovered_name_a_record_does_not_take_is_refused_before_any_record() {
    for name in ["n".repeat(257), "fixture\u{7}c".to_owned()] {
        let root = TempDir::new().expect("tempdir");
        let ids = [instance_id(), instance_id(), instance_id()];
        let states = [(); 3].map(|()| Arc::new(FakeState::default()));
        let bench = start_bound_by_discovery(&root, ids, &states, &name);
        let host = &bench.host;
        let before = summary(host);
        let facts = host.runtime_fact_snapshot().expect("the facts").records;
        let (receipt, outcome, request_id) = apply(host, APPLIED, None);
        assert_eq!(receipt.state(), RuntimeReceiptState::Denied, "{receipt:?}");
        assert_eq!(
            problem(outcome),
            InstanceChangeProblem::DiscoveryFailed.as_str()
        );
        assert_refusal_records_alone(host, request_id, &name);
        assert_eq!(summary(host), before, "nothing changes");
        assert_eq!(
            host.runtime_fact_snapshot().expect("the facts").records,
            facts
        );
        assert!(bench.table.registered.lock().expect("the table").is_empty());
        assert!(bound_records(host, C).is_empty());
        assert!(host.fatal_error().expect("runtime health").is_none());
        bench.host.close().expect("close the host");
    }
}

// ---- The remedy table after an apply: configured mode, catalog-a.

// (8) Configured mode, catalog-a active, A and B on game A: an evaluation builds the remedy table
// over A and B. C is added on a game no instance ran (game B), and the apply marks the table to be
// built again; the next evaluation, the host's own over the inputs it holds, builds it over A, B
// and C, game B included (without the mark nothing else would build it again before an interval).
#[test]
fn b1_1b_8_an_added_instance_of_a_new_game_has_the_next_evaluation_build_the_remedy_table() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = [(); 3].map(|()| Arc::new(FakeState::default()));
    let clock = Arc::new(ManualRuntimeClock::new(
        POLICY_NOW_UNIX_MS,
        POLICY_NOW_UNIX_MS,
    ));
    let bench = start_with(
        &root,
        ids,
        &states,
        Setup {
            clock: Some(Arc::clone(&clock)),
            ..Setup::default()
        },
    );
    let host = &bench.host;
    host.activate_policy_catalog(&policy_sources(1))
        .expect("activate the catalog");
    let identity = |alias: &str, game: &str| [alias.to_owned(), SERVER.to_owned(), game.to_owned()];
    host.evaluate_policy_cycle(PolicyTrigger::Recovery)
        .expect("the first evaluation");
    let table = host
        .remedy_table_for_test()
        .expect("the remedy table")
        .expect("built by the evaluation");
    assert_eq!(
        *table.instances_for_test(),
        BTreeSet::from([identity(A, GAME), identity(B, GAME)])
    );
    assert!(!table.changed_since_built());

    let state_root = root.path().to_path_buf();
    bench
        .reader
        .answer(Box::new(move || Ok(adds_c_on(&state_root, ids, NEW_GAME))));
    let (receipt, outcome, _) = apply(host, APPLIED, None);
    assert_c_added(&receipt, ids);
    assert!(outcome.is_none(), "{outcome:?}");
    let marked = host
        .remedy_table_for_test()
        .expect("the remedy table")
        .expect("the table in effect");
    assert!(marked.changed_since_built(), "the apply marked the table");
    assert_eq!(marked.instances_for_test(), table.instances_for_test());

    host.evaluate_policy_cycle(PolicyTrigger::Recovery)
        .expect("the evaluation after the apply");
    let rebuilt = host
        .remedy_table_for_test()
        .expect("the remedy table")
        .expect("built again");
    assert!(!rebuilt.changed_since_built());
    assert_eq!(
        *rebuilt.instances_for_test(),
        BTreeSet::from([identity(A, GAME), identity(B, GAME), identity(C, NEW_GAME)])
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// ---- The recognition bindings' two writers.

/// A binding of `path` whose marks were read as `marks`.
fn refresh_binding(path: &str, marks: Option<&str>) -> crate::fact_refresh::FactRefreshBinding {
    crate::fact_refresh::FactRefreshBinding {
        path: PathBuf::from(path),
        marks: marks.map(|package_id| (package_id.to_owned(), BTreeSet::new())),
    }
}

/// B's binding with marks a reread no longer reads (nothing is at its path).
fn kept_bindings(root: &TempDir) -> crate::fact_refresh::FactRefreshBindings {
    BTreeMap::from([(
        B.to_owned(),
        refresh_binding(
            &root.path().join("b1-1b-recognition-b").to_string_lossy(),
            Some("fixture.recognition"),
        ),
    )])
}

// (9) The scheduler workbench's reread of every binding's marks has read the files (B's no longer
// read) when an apply inserts C's binding, before the reread takes the map again: after both, the
// map holds C's binding as inserted and B's as the reread read it.
#[test]
fn b1_1b_9_an_insert_while_a_reread_reads_keeps_both_writes() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = [(); 3].map(|()| Arc::new(FakeState::default()));
    let bench = start(&root, ids, &states);
    let host = &bench.host;
    let kept = kept_bindings(&root);
    host.set_fact_refresh_bindings_for_test(kept.clone())
        .expect("the bindings a start kept");
    let c_binding = refresh_binding("b1-1b-recognition-c", None);
    host.reread_fact_refresh_bindings_meeting_an_insert_for_test(C, c_binding.clone())
        .expect("the reread and the insert");
    let bindings = host.fact_refresh_bindings_for_test().expect("the bindings");
    assert_eq!(bindings.get(C), Some(&c_binding), "{bindings:?}");
    assert_eq!(bindings[B].path, kept[B].path);
    assert_eq!(bindings[B].marks, None, "the reread's own write");
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// (10) An apply inserts C's binding while the reread that read the files before it took the map
// waits to take the map again: the reread writes after the apply took the map, and after both the
// map holds C's binding as inserted and B's as the reread read it.
#[test]
fn b1_1b_10_a_reread_writing_after_an_insert_took_the_map_keeps_both_writes() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = [(); 3].map(|()| Arc::new(FakeState::default()));
    let bench = start(&root, ids, &states);
    let host = &bench.host;
    let kept = kept_bindings(&root);
    host.set_fact_refresh_bindings_for_test(kept.clone())
        .expect("the bindings a start kept");
    let c_binding = refresh_binding("b1-1b-recognition-c", None);
    host.insert_fact_refresh_binding_meeting_a_reread_for_test(C, c_binding.clone(), GATE_WAIT)
        .expect("the insert and the reread");
    let bindings = host.fact_refresh_bindings_for_test().expect("the bindings");
    assert_eq!(bindings.get(C), Some(&c_binding), "{bindings:?}");
    assert_eq!(bindings[B].path, kept[B].path);
    assert_eq!(
        bindings[B].marks, None,
        "the reread's write after the insert"
    );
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
const POOL_B: &str = "fixture-pool-b";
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

/// Game B's `schedule.json`: its rule producing into pool B, which it declares with a valuation
/// (so the rule has a known positive net benefit and is dispatched, as `gate_rl1b`'s game A's
/// first rule is), and its own profiles.
fn schedule_b() -> Value {
    json!({
        "schema_version": "actingcommand.schedule.v1",
        "requires": [],
        "rules": [rule(RULE_B, PACKAGE_B, 100, Some(POOL_B))],
        "pools": [pool(POOL_B)],
        "activity": profiles("-b", Some(POOL_B)),
        "timeline": [],
        "held": []
    })
}

/// A game root of `game` registering `package` on `server`, with a readable package that provides
/// nothing in its directory and `schedule`, as `gate_rl1b`'s bench places one.
fn place(packs: &Path, game: &str, server: &str, package: &str, schedule: &Value) {
    write_json(
        &packs.join(game).join("bundle.json"),
        &bundle(game, server, &[package]),
    );
    super::gate_442_rem1::write_package(&packs.join(game).join(package), package, None, None);
    write_json(&packs.join(game).join("schedule.json"), schedule);
}

/// One cycle of the host's own evaluation, over the policy inputs it holds, `step` check intervals
/// after the fixture's instant, on the wall clock and the monotonic clock alike: a settled
/// dispatch is observed at its admission's time and the monotonic time that passed since, which
/// an evaluation whose wall clock stood still would refuse as later than its own time. The cycle
/// evaluates: one whose evaluation was skipped fails the test with the skips as recorded.
fn cycle(host: &RuntimeHost, clock: &ManualRuntimeClock, step: u64) -> PolicyCycle {
    clock.set_unix_ms(POLICY_NOW_UNIX_MS + step * SHORT_INTERVAL_MS);
    clock.set_monotonic_ms(POLICY_NOW_UNIX_MS + step * SHORT_INTERVAL_MS);
    // The host's capacity at the new time, as its capacity monitor samples it while time passes.
    let sample_capacity = host.capacity_sampler_for_test().expect("capacity owner");
    sample_capacity().expect("capacity sample");
    let cycle = host
        .evaluate_policy_cycle(PolicyTrigger::Recovery)
        .unwrap_or_else(|error| panic!("cycle {step}: {error}"));
    assert!(
        cycle.evaluation.is_some(),
        "cycle {step} evaluates: {:#?}",
        skipped_evaluations(host)
    );
    cycle
}

/// The `policy_evaluation_skipped` records of the ledger, each with its values and its causes as
/// an outcome displays them, in ledger order.
fn skipped_evaluations(host: &RuntimeHost) -> Vec<String> {
    host.query_persisted_events_for_test(EventQuery {
        event_type: Some(EventType::RuntimeFailed),
        ..EventQuery::default()
    })
    .expect("the runtime.failed records")
    .iter()
    .filter_map(|event| match event.payload() {
        EventPayload::Runtime(RuntimePayload::Failed(record))
            if record.outcome().code().as_str() == "policy_evaluation_skipped" =>
        {
            Some(record.outcome().to_string())
        }
        _ => None,
    })
    .collect()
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

/// `config` in composer mode over `packs` on `clock`, with the policy inputs of `facts` and the
/// readings of pools A and B.
fn composer_settings(
    config: RuntimeHostConfig,
    clock: &Arc<ManualRuntimeClock>,
    packs: &Path,
    facts: &EvaluationFacts,
) -> RuntimeHostConfig {
    config
        .with_policy_inputs(PolicyInputSnapshot::new(
            facts.clone(),
            resources(&[POOL_A, POOL_B]),
        ))
        .with_runtime_clock(clock.clone())
        .with_standard_packs_root(Some(packs.to_owned()))
        .with_standard_pack_schedule(true)
        .with_config_manifest(composer_manifest())
}

// (5) Composer mode, A on game A and C (to add) on game B, both roots placed, each with a rule that
// produces into its game's valued pool. Every cycle is the host's own evaluation over the policy
// inputs it holds (nothing rewrites them). The first cycle dispatches A's rule, which is admitted and
// holds its lease. C is added (its game no instance ran): the host's inputs now name C and C's
// policy instance facts are seeded; the background admission of game B's packages waits (it has
// not ended) until a check composes with C. The next cycle's check composes game B, which only C
// plays, into a newer generation, and C, paused, is dispatched nothing; the admission then ends
// without a failure. A's dispatch settles after the new generation and its lease ends, and A is never
// paused. Once C is resumed, the next cycle dispatches C's rule, and it is granted.
#[test]
fn b1_1b_5_an_added_games_new_generation_leaves_a_dispatched_run_and_dispatches_the_new_one() {
    let state = TempDir::new().expect("state root");
    let packs = TempDir::new().expect("standard-pack root");
    let (a, c) = (POLICY_INSTANCE_ALIAS, POLICY_INSTANCE_ALIAS_B);
    let ids = [instance_id(), instance_id()];
    let clock = Arc::new(ManualRuntimeClock::new(
        POLICY_NOW_UNIX_MS,
        POLICY_NOW_UNIX_MS,
    ));
    place(
        packs.path(),
        GAME_A,
        SERVER_A,
        PACKAGE_1,
        &schedule_a(&[(RULE_1, PACKAGE_1, 100)]),
    );
    place(packs.path(), GAME_B, SERVER_B, PACKAGE_B, &schedule_b());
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
        report: None,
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
                    added_binding: None,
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
                application_id: None,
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

    let first = cycle(&host, &clock, 0);
    let generation = host
        .active_policy_catalog()
        .expect("the active catalog")
        .expect("a composed generation");
    let dispatched = intent_of(&first, RULE_1, a).unwrap_or_else(|| {
        panic!("A's rule is dispatched by the first cycle: {first:#?}");
    });
    let context = admit(&host, &first, &dispatched);

    let (receipt, outcome, _) = apply(&host, APPLIED, None);
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?} {outcome:?}"
    );
    assert_eq!(*table.registered.lock().expect("the table"), [c]);
    let added = summary(&host);
    assert!(
        added
            .policy_identities
            .iter()
            .any(|identity| identity[0] == c && identity[3] == GAME_B),
        "the host's inputs name C: {added:?}"
    );
    for key in [
        POLICY_INSTANCE_AVAILABLE_KEY,
        POLICY_INSTANCE_CAPABILITIES_KEY,
        POLICY_INSTANCE_PREFERRED_TASKS_KEY,
    ] {
        assert!(
            added
                .seeded_facts
                .contains_key(&(c.to_owned(), key.to_owned())),
            "C's {key} is seeded: {added:?}"
        );
    }
    assert_eq!(
        host.instance_change_admissions_for_test()
            .expect("the admissions"),
        (1, 0),
        "game B's admission waits for a check that composes with C"
    );

    let second = cycle(&host, &clock, 1);
    let newer = host
        .active_policy_catalog()
        .expect("the active catalog")
        .expect("a composed generation");
    assert!(
        newer.catalog_version() > generation.catalog_version(),
        "game B, which only C plays, is composed into a new generation"
    );
    assert!(intent_of(&second, RULE_B, c).is_none(), "C is paused");
    host.join_instance_change_admissions_for_test(GATE_WAIT)
        .expect("game B's admission ends after the check that composed with C");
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
    let third = cycle(&host, &clock, 2);
    let for_c = intent_of(&third, RULE_B, c).unwrap_or_else(|| {
        panic!("C's rule is dispatched once C is resumed: {third:#?}");
    });
    let c_context = admit(&host, &third, &for_c);
    host.complete_policy_dispatch(&for_c.decision_id)
        .expect("C's dispatch settles");
    host.release_policy_dispatch_lease_for_test(&c_context)
        .expect("end C's lease");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the workbench host");
}

// Workflow #513 B1-H1 (0.12.134): a bound Android handset added on this module's bench.
mod handset;
// Workflow #513 B1-3a (0.12.137): one instance removed, on this module's bench.
mod remove;
// Workflow #513 B1-4: one instance's entry changed, on this module's bench.
mod edit;
// Workflow #515 CATALOG-LOUD fix round 1: the scheduler workbench's refusal of a composition as a
// whole while instances are added and removed, on this module's composer bench.
mod catalog_loud;
// Workflow #515 CATALOG-PREFLIGHT: the dry run of an instance added refuses a composition the
// workbench would refuse as a whole, on this module's composer fixtures.
mod catalog_preflight;
// Workflow #501 E1: the external runners changed alone, on this module's bench.
pub(super) mod external_runners;
