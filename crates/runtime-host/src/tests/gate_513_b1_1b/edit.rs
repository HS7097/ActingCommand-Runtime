// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #513 B1-4 (contracts/runtime-interface.md, "A change of an entry"): the apply of
// `ApplyInstanceChange` whose file changes one instance's entry (`instance_edit.rs`), on the bench of
// `gate_513_b1_1b`: the host runs A and B (the file in use) on default fake devices. A scripted
// reader answers a dry run and an apply alike with the file that changes A's entry as an `Edit` says;
// a restart of the applied file is a start of the same root with that file's settings. The backend
// table of these tests takes a changed application into the fake device and into a real registry
// whose paired Nemu open is a fake that records what it is asked and opens nothing. Which members of
// a file a Runtime takes, by their names in the file, is the daemon's reader's gate too
// (`gate_513_b1_1a` and `gate_513_b1_4` of actingd). Pauses are compared without their revision (the
// coordinator's shape). No test reaches a device or reads a clock. The entry of a handset changed is
// `handset`, on this bench, the two backends of an emulator's (hot slice 4) are `backends`, which
// emulator it is (0.12.200) is `renumber`, and an emulator given up for a phone or back (0.12.201) `swap`.

use super::super::gate_369_s6c::pause;
use super::super::gate_403::status_fence;
use super::super::gate_hs3::accepted_version;
use super::super::instance_workers::{all_events, phases, wait_until};
use super::*;
use actingcommand_contract::{
    APPLICATION_ID_MEMBER, EmulatorInstanceAction, InstanceResourcePackage,
    InstanceResourcePackageKind, InstanceStuckRecovery, RecoveryLadderSuppression,
    RuntimeLifecyclePhase, SchedulingPauseMode, SchedulingPauseReason, SchedulingResumeSelfCheck,
};
use actingcommand_device::{EmulatorControlFailure, MumuApplicationState, mumu_instance_port};
use actingcommand_runtime_config::execution::TEMPLATE_ALLOWANCE_MILLI;
use actingcommand_runtime_config::recovery_ladder::RULE_DIRECT_RUNS;
use actingcommand_runtime_config::{
    CAPTURE_BACKEND, RECOGNITION_PACKAGE, START_EMULATOR, START_PAUSED, TOUCH_BACKEND,
};
use actingcommand_scheduler::ClaimKind;

// Since 0.12.197 (hot slice 4): the two backends of an emulator's entry changed.
mod backends;
// Since 0.12.196: the entry of a handset changed, on a phone of two applications.
mod handset;
// Since 0.12.200: the entry of an emulator renumbered.
mod renumber;
// Since 0.12.201: the entry moved between an emulator and a phone.
mod swap;

/// The hash of the file that changes A's entry, and the candidate a dry run names.
const CHANGED: &str = "sha256:6666666666666666666666666666666666666666666666666666666666666666";
const PART: &str = "actingd.config.json.new-1.part";
/// A's application in the file in use (the fake device's default) and in the changed file.
const OLD_APPLICATION: &str = "neutral.application";
const NEW_APPLICATION: &str = "neutral.application.changed";
/// The MuMu index the real registry binds A to.
const A_INDEX: u16 = 3;
const RESOURCE_PACKAGE: &str = "resource_package";
const STARTUP_PACKAGE: &str = "startup_package";
/// A takeover's hold of A and its deadline, on a manual clock that stands at 1 000.
const TAKEOVER: &str = "lab-takeover-3601000";
const TAKEOVER_ENDS: u64 = 3_601_000;
/// The end of a cool-down window that no test outlives (2100-01-01).
const WINDOW_END: u64 = 4_102_444_800_000;

/// Rows of A's manifest section, by member; the ladder and link section keys as they are.
type Rows = Vec<(&'static str, FactScalar)>;

/// A file that changes A's entry: the members that differ, what a start of it hands the host beyond
/// the file in use, its rows of A, and the application it names when that differs.
#[derive(Clone, Copy)]
struct Edit {
    members: &'static [&'static str],
    settings: fn(RuntimeHostConfig, &Path) -> RuntimeHostConfig,
    rows: fn(&Path) -> Rows,
    application_id: Option<&'static str>,
}

/// Where the changed file names A's recognition package (nothing is there: its marks do not read,
/// and the binding is kept as a start keeps such a binding).
fn recognition_of_a(root: &Path) -> PathBuf {
    root.join("b1-4-recognition-a")
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// The changes a running Runtime takes in place, one member (or one pair) each.
fn in_place() -> Vec<Edit> {
    vec![
        Edit {
            members: &[RESOURCE_PACKAGE],
            settings: |config, root| {
                config.with_resource_packages(BTreeMap::from([(
                    A.to_owned(),
                    InstanceResourcePackage {
                        path: text(&root.join("b1-4-resource-a")),
                        kind: InstanceResourcePackageKind::Directory,
                    },
                )]))
            },
            rows: |_| Vec::new(),
            application_id: None,
        },
        Edit {
            members: &[STUCK_RECOVERY, STUCK_RECOVERY_COOLDOWN_SECS],
            settings: |config, _| {
                config.with_stuck_recovery(BTreeMap::from([(
                    A.to_owned(),
                    InstanceStuckRecovery {
                        enabled: false,
                        cooldown_secs: 300,
                    },
                )]))
            },
            rows: |_| {
                vec![
                    (STUCK_RECOVERY, FactScalar::Boolean(false)),
                    (STUCK_RECOVERY_COOLDOWN_SECS, FactScalar::Integer(300)),
                ]
            },
            application_id: None,
        },
        Edit {
            members: &[START_EMULATOR],
            settings: |config, _| config,
            rows: |_| vec![(START_EMULATOR, FactScalar::Boolean(false))],
            application_id: None,
        },
        Edit {
            members: &["execution"],
            settings: |config, _| config,
            rows: |_| vec![(TEMPLATE_ALLOWANCE_MILLI, FactScalar::Integer(10))],
            application_id: None,
        },
        Edit {
            members: &[START_PAUSED],
            settings: |config, _| config,
            rows: |_| vec![(START_PAUSED, FactScalar::Boolean(false))],
            application_id: None,
        },
    ]
}

/// Where the changed file names A's startup package.
fn startup_of_a(root: &Path) -> PathBuf {
    root.join("b1-4-startup-a.zip")
}

/// `config` with A's startup package at `path`.
fn with_startup(config: RuntimeHostConfig, path: &Path) -> RuntimeHostConfig {
    config.with_startup_packages(BTreeMap::from([(
        A.to_owned(),
        ContainedTaskRequest::new(text(path)).expect("a startup package"),
    )]))
}

fn startup_changed() -> Edit {
    Edit {
        members: &[STARTUP_PACKAGE],
        settings: |config, root| with_startup(config, &startup_of_a(root)),
        rows: |_| Vec::new(),
        application_id: None,
    }
}

/// `config` with the startup package A's entry names before a change (nothing is there: a run of it
/// fails at its admission).
fn with_startup_of_before(config: RuntimeHostConfig, root: &Path) -> RuntimeHostConfig {
    with_startup(config, &root.join("b1-4-startup-before.zip"))
}

fn recognition_changed() -> Edit {
    Edit {
        members: &[RECOGNITION_PACKAGE],
        settings: |config, root| {
            config
                .with_recognition_packages(BTreeMap::from([(A.to_owned(), recognition_of_a(root))]))
        },
        rows: |root| {
            vec![(
                RECOGNITION_PACKAGE,
                FactScalar::String(text(&recognition_of_a(root))),
            )]
        },
        application_id: None,
    }
}

fn application_changed() -> Edit {
    Edit {
        members: &[APPLICATION_ID_MEMBER],
        settings: |config, _| config,
        rows: |_| Vec::new(),
        application_id: Some(NEW_APPLICATION),
    }
}

/// The changes a running Runtime takes only while A is quiet.
fn quiet() -> Vec<Edit> {
    vec![
        startup_changed(),
        recognition_changed(),
        application_changed(),
    ]
}

/// The manifest of A and B with `rows` of A over their defaults, and the subsystem row of the
/// recognition packages when A names one.
fn manifest_with(ids: [InstanceId; 3], rows: Rows) -> RuntimeConfigManifest {
    manifest_over(manifest(&ids[..2]), ids, rows)
}

/// `manifest` with `rows` of A as [`manifest_with`] says.
fn manifest_over(
    mut manifest: RuntimeConfigManifest,
    ids: [InstanceId; 3],
    rows: Rows,
) -> RuntimeConfigManifest {
    for (member, value) in rows {
        if member == RECOGNITION_PACKAGE {
            manifest.subsystems.push(ConfigSubsystem {
                name: "recognition_packages".to_owned(),
                enabled: true,
                outcome: Outcome::relayed("config_subsystem_configured"),
            });
        }
        let key = if matches!(
            member,
            RULE_DIRECT_RUNS | actingcommand_runtime_config::device_link::OFFLINE_ACTION
        ) {
            member.to_owned()
        } else {
            instance_key(&id_text(ids[0]), member)
        };
        match manifest.parameters.iter_mut().find(|row| row.key == key) {
            Some(row) => {
                row.value = value;
                row.source = ConfigParameterSource::Explicit;
            }
            None => manifest.parameters.push(ConfigParameter {
                key,
                value,
                source: ConfigParameterSource::Explicit,
                settable: false,
            }),
        }
    }
    actingcommand_runtime_config::annotate_settable(&mut manifest.parameters)
        .expect("every key is in the key table");
    manifest
}

/// `config` with the settings a start of the changed file takes.
fn changed_file(
    config: RuntimeHostConfig,
    root: &Path,
    ids: [InstanceId; 3],
    edit: &Edit,
) -> RuntimeHostConfig {
    let config = file_settings(config, root, ids, false)
        .with_config_manifest(manifest_with(ids, (edit.rows)(root)))
        .with_config_selection(selection(CHANGED));
    (edit.settings)(config, root)
}

/// The file that changes A's entry on `root` as `edit` says, the members that differ named `members`.
#[derive(Clone)]
struct ChangedFile {
    root: PathBuf,
    ids: [InstanceId; 3],
    edit: Edit,
    members: Vec<String>,
}

impl ChangedFile {
    /// The file with its members named as the reader names them.
    fn of(root: &TempDir, ids: [InstanceId; 3], edit: &Edit) -> Self {
        Self::naming(root, ids, edit, edit.members)
    }

    fn naming(root: &TempDir, ids: [InstanceId; 3], edit: &Edit, members: &[&str]) -> Self {
        Self {
            root: root.path().to_path_buf(),
            ids,
            edit: *edit,
            members: members.iter().map(|member| (*member).to_owned()).collect(),
        }
    }

    /// What the daemon's reader hands the host for it.
    fn read(&self) -> AppliedConfiguration {
        let (root, ids) = (self.root.as_path(), self.ids);
        AppliedConfiguration {
            candidate: ReassembledCandidate {
                config_sha256: CHANGED.to_owned(),
                kind: InstanceChangeKind::Change,
                instance: Some((A.to_owned(), ids[0])),
                changed_members: self.members.clone(),
                manifest: manifest_with(ids, (self.edit.rows)(root)),
                discovery_bound: BTreeSet::new(),
                added_binding: None,
            },
            host: changed_file(RuntimeHostConfig::new(root, SALT), root, ids, &self.edit),
            added: None,
            application_id: self.edit.application_id.map(str::to_owned),
        }
    }
}

/// What the daemon's reader hands the host for the file a test set, at each read.
type ReadFile = Box<dyn Fn() -> AppliedConfiguration + Send + Sync>;

/// A reader that answers a dry run and an apply alike with the file the test sets, and notes the
/// hashes it adopted.
struct Editor {
    file: Mutex<Option<ReadFile>>,
    adopted: Mutex<Vec<String>>,
}

impl Editor {
    fn answer(&self, file: ChangedFile) {
        self.answer_with(Box::new(move || file.read()));
    }

    fn answer_with(&self, file: ReadFile) {
        *self.file.lock().expect("the file") = Some(file);
    }

    fn read(&self) -> AppliedConfiguration {
        let file = self.file.lock().expect("the file");
        let read = file.as_ref().expect("a file the test set");
        read()
    }

    fn adopted(&self) -> Vec<String> {
        self.adopted.lock().expect("the adoptions").clone()
    }
}

impl InstanceReassembler for Editor {
    fn reassemble_candidate(
        &self,
        _part: &str,
        _config_sha256: &str,
    ) -> Result<ReassembledCandidate, InstanceChangeRefusal> {
        Ok(self.read().candidate)
    }

    fn reassemble_configuration(
        &self,
        _config_sha256: &str,
        _discovered: &[DiscoveredPlace],
    ) -> Result<AppliedConfiguration, InstanceChangeRefusal> {
        Ok(self.read())
    }

    fn adopt(&self, config_sha256: &str) -> bool {
        self.adopted
            .lock()
            .expect("the adoptions")
            .push(config_sha256.to_owned());
        true
    }
}

/// What a paired Nemu open of the real registry was asked: the packages its `app info` reads named,
/// and the application each open was handed, as its debug text; and each start and stop the vendor's
/// tool was asked for: the tool, the emulator's number and which of the two.
#[derive(Default)]
struct Asked {
    reads: Mutex<Vec<String>>,
    opens: Mutex<Vec<String>>,
    controls: Mutex<Vec<(PathBuf, u16, EmulatorInstanceAction)>>,
}

/// The backend table: a changed application goes to the fake device and to a real registry that
/// holds A alone, on a paired Nemu session; so (`renumber`) does a new registration of A, where the
/// test gave the fake the resolution of A it takes the place of. An instance added or removed is no
/// part of these tests.
struct Applications {
    provider: Arc<FakeProvider>,
    registry: ExecutionBackendRegistry,
    asked: Arc<Asked>,
    /// How the fake resolves A, which a new registration of A replaces; none where no test makes one.
    resolved: Option<Arc<Mutex<ResolvedExecutionInstance>>>,
    /// What a discovery reports; none: it fails.
    report: Mutex<Option<MumuDiscoveryReport>>,
}

impl Applications {
    fn new(provider: Arc<FakeProvider>, a: InstanceId) -> Self {
        let target = DeviceTarget {
            port: mumu_instance_port(A_INDEX).expect("base port"),
            ..DeviceTarget::default()
        };
        let adb = AdbConfig {
            adb_path: "neutral-adb".to_owned(),
            ..AdbConfig::default()
        };
        let registration = ExecutionBackendRegistration::new(
            A,
            a,
            OLD_APPLICATION,
            TouchBackendConfig::new(adb.clone(), target.clone(), MaaTouchConfig::default())
                .with_requested(TouchBackendChoice::NemuIpc),
            CaptureBackendConfig::new(adb, target).with_requested(CaptureBackendChoice::NemuIpc),
        )
        .expect("A's registration")
        .with_discovered_binding(
            actingcommand_execution_kernel::DiscoveredInstanceBinding::new(
                A_INDEX,
                "neutral-instance",
                "neutral-provider-version",
                "neutral-mumu-manager",
            ),
        );
        Self::holding(provider, registration, None)
    }

    /// The table whose real registry holds A as `registration` says, and the fake as `resolved` says.
    fn holding(
        provider: Arc<FakeProvider>,
        registration: ExecutionBackendRegistration,
        resolved: Option<Arc<Mutex<ResolvedExecutionInstance>>>,
    ) -> Self {
        let asked = Arc::new(Asked::default());
        let (reads, opens) = (Arc::clone(&asked), Arc::clone(&asked));
        let controls = Arc::clone(&asked);
        let registry = ExecutionBackendRegistry::new([registration])
            .expect("the registry of A")
            .with_manager_version_reader(accepted_version)
            .with_emulator_controller(move |manager, index, action, _| {
                controls.controls.lock().expect("the controls").push((
                    manager.to_path_buf(),
                    index,
                    action,
                ));
                Err(EmulatorControlFailure::without_output(
                    DeviceError::fatal("fixture vendor tool: nothing runs in a test"),
                    0,
                ))
            })
            .with_application_state_reader(move |_, _, package| {
                reads
                    .reads
                    .lock()
                    .expect("the reads")
                    .push(package.to_owned());
                Ok(MumuApplicationState::Running)
            })
            .with_nemu_session_opener(move |_, application, _, _| {
                opens
                    .opens
                    .lock()
                    .expect("the opens")
                    .push(format!("{application:?}"));
                Err(DeviceError::fatal(
                    "fixture paired open: no device in a test",
                ))
            });
        Self {
            provider,
            registry,
            asked,
            resolved,
            report: Mutex::new(None),
        }
    }

    /// A paired session of A opened by the registry (the fake open ends it): the application it was
    /// handed, as its debug text.
    fn opened(&self) -> String {
        assert!(
            self.registry.open_nemu_session(A, None).is_err(),
            "no device in a test"
        );
        self.asked
            .opens
            .lock()
            .expect("the opens")
            .last()
            .cloned()
            .expect("an open")
    }
}

impl InstanceRegistry for Applications {
    fn stage_instance(&self, _spec: InstanceSpec) -> RuntimeHostResult<StagedInstance> {
        unreachable!("no instance is added")
    }

    fn register_staged(&self, _staged: StagedInstance) -> RuntimeHostResult<()> {
        unreachable!("no instance is added")
    }

    fn discover_for_change(&self) -> Result<MumuDiscoveryReport, Box<InstanceDiscoveryFailure>> {
        self.report
            .lock()
            .expect("the discovery")
            .clone()
            .ok_or_else(|| {
                Box::new(InstanceDiscoveryFailure {
                    code: "instance_discovery_unavailable",
                    error: DeviceError::fatal("the vendor's tool answers nothing in this test"),
                })
            })
    }

    fn retire_registered(&self, _alias: &str, _instance_id: InstanceId) -> RuntimeHostResult<()> {
        unreachable!("no instance is removed")
    }

    fn set_application(
        &self,
        alias: &str,
        instance_id: InstanceId,
        application_id: &str,
    ) -> RuntimeHostResult<()> {
        let entry = self
            .provider
            .entries
            .get(alias)
            .expect("the fake holds the instance");
        *entry
            .state
            .application_id
            .lock()
            .expect("fake application id") = Some(application_id.to_owned());
        self.registry
            .set_application(alias, instance_id, application_id)
    }

    fn stage_replacement(&self, spec: InstanceSpec) -> RuntimeHostResult<StagedInstance> {
        self.registry.stage_replacement(spec)
    }

    // The fake resolves A as the new registration says, its backends among it: those of the file, as in
    // the real registry, whatever an instruction set on the one before.
    fn replace_registered(&self, staged: StagedInstance) -> RuntimeHostResult<()> {
        let resolved = staged.resolved().clone();
        let configuration = resolved.configuration().expect("a device's configuration");
        let backends = (
            configuration.input_backend.clone(),
            configuration.capture_backend.clone(),
        );
        let entry = self
            .provider
            .entries
            .get(staged.alias())
            .expect("the fake holds the instance");
        *entry.state.backends.lock().expect("fake backends") = Some(backends);
        let held = self
            .resolved
            .as_ref()
            .expect("a test that changes A's emulator");
        *held.lock().expect("the fake's resolution of A") = resolved;
        self.registry.replace_registered(staged)
    }
}

/// One host of the tests with its reader and its table.
struct EditBench {
    host: RuntimeHost,
    reader: Arc<Editor>,
    table: Arc<Applications>,
}

/// A start of `root` running the file in use (A and B), its settings changed by `settings`.
fn start_edit(
    root: &TempDir,
    ids: [InstanceId; 3],
    states: &[Arc<FakeState>; 3],
    settings: impl FnOnce(RuntimeHostConfig) -> RuntimeHostConfig,
) -> EditBench {
    start_on(
        provider(ids, states, false),
        ids[0],
        settings(file_settings(config(root), root.path(), ids, false)),
    )
}

/// A start with `settings` on `provider`, which holds A as `a`, with a reader and a table of these
/// tests.
fn start_on(provider: FakeProvider, a: InstanceId, settings: RuntimeHostConfig) -> EditBench {
    start_with_table(Applications::new(Arc::new(provider), a), settings)
}

/// [`start_on`] with the table given, on the fake it holds.
fn start_with_table(table: Applications, settings: RuntimeHostConfig) -> EditBench {
    let provider = Arc::clone(&table.provider);
    let reader = Arc::new(Editor {
        file: Mutex::new(None),
        adopted: Mutex::new(Vec::new()),
    });
    let table = Arc::new(table);
    let offered: Arc<dyn InstanceRegistry> = Arc::clone(&table) as Arc<dyn InstanceRegistry>;
    let provider: Arc<dyn ExecutionBackendProvider> = provider;
    let settings =
        settings.with_instance_reassembler(Arc::clone(&reader) as Arc<dyn InstanceReassembler>);
    let host = RuntimeHost::start_with_provider(settings, move |startup| {
        startup.offer_instance_registry(offered);
        Ok(provider)
    })
    .expect("the host starts");
    EditBench {
        host,
        reader,
        table,
    }
}

/// A start of `root` running the changed file, as a restart after the apply.
fn restart_changed(
    root: &TempDir,
    ids: [InstanceId; 3],
    states: &[Arc<FakeState>; 3],
    edit: &Edit,
) -> RuntimeHost {
    RuntimeHost::start(
        changed_file(config(root), root.path(), ids, edit),
        Arc::new(provider(ids, states, false)),
    )
    .expect("the restart of the changed file")
}

/// `alias` paused by a person, released before the request answers.
fn pause_released(host: &RuntimeHost, alias: &str, connection: u64) {
    let paused = pause(host, instance_scope(alias), connection);
    assert_eq!(paused.state(), RuntimeReceiptState::Completed, "{paused:?}");
}

/// The completed answer of A's change by `edit`: a dry run or not, the file's hash, its members.
fn assert_changed(receipt: &RuntimeReceipt, ids: [InstanceId; 3], edit: &Edit, dry_run: bool) {
    let label = edit.members;
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{label:?}: {receipt:?}"
    );
    assert_eq!(receipt.terminal().is_some(), !dry_run, "command.validated");
    let Some(RuntimeResult::InstanceChangeApplied { change }) = receipt.result() else {
        panic!("{label:?}: a change: {receipt:?}");
    };
    assert_eq!(change.dry_run, dry_run, "{label:?}");
    assert_eq!(change.config_sha256, CHANGED, "{label:?}");
    assert_eq!(change.kind, InstanceChangeKind::Change, "{label:?}");
    assert_eq!(change.instance_alias.as_deref(), Some(A), "{label:?}");
    assert_eq!(change.instance_id, Some(ids[0]), "{label:?}");
    assert_eq!(change.changed_members, edit.members, "{label:?}");
}

fn dry_run(host: &RuntimeHost) -> (RuntimeReceipt, Option<Outcome>, RequestId) {
    ask(
        host,
        RuntimeOperation::ApplyInstanceChange {
            config_sha256: CHANGED.to_owned(),
            part: Some(PART.to_owned()),
            dry_run: true,
            with_paused_tasks: false,
            with_device: false,
            expected_binding: None,
            expected_group_binding: None,
        },
    )
}

/// The strings of the refusal's list `key`.
fn named(outcome: &Outcome, key: &str) -> Vec<String> {
    outcome
        .value(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

/// An apply refused with `expected`, naming A: its request recorded as its client command,
/// `command.received` and `command.rejected` alone, the summary and the Runtime's facts as they were
/// and the file not adopted. Answers the refusal.
fn assert_refused(
    bench: &EditBench,
    file: ChangedFile,
    expected: InstanceChangeProblem,
    label: &str,
) -> Outcome {
    bench.reader.answer(file);
    assert_answer_refused(bench, expected, label)
}

/// [`assert_refused`] of the file `bench`'s reader answers with.
fn assert_answer_refused(
    bench: &EditBench,
    expected: InstanceChangeProblem,
    label: &str,
) -> Outcome {
    let host = &bench.host;
    let before = summary(host);
    let facts = host.runtime_fact_snapshot().expect("the facts").records;
    let (receipt, outcome, request_id) = apply(host, CHANGED, None);
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Denied,
        "{label}: {receipt:?}"
    );
    let outcome = outcome.expect("the refusal's outcome");
    assert_eq!(
        problem(Some(outcome.clone())),
        expected.as_str(),
        "{label}: {outcome:?}"
    );
    assert_eq!(
        outcome.value("alias").and_then(Value::as_str),
        Some(A),
        "{label}: {outcome:?}"
    );
    assert_refusal_records_alone(host, request_id, label);
    assert_eq!(summary(host), before, "{label}: nothing changes");
    assert_eq!(
        host.runtime_fact_snapshot().expect("the facts").records,
        facts,
        "{label}: no fact changes"
    );
    assert!(bench.reader.adopted().is_empty(), "{label}: not adopted");
    outcome
}

/// The summary A's change by `edit` leaves on a root of its own (A paused by a person first when
/// `paused`) and the summary a restart of the changed file leaves after it.
fn changed_and_restarted(
    edit: &Edit,
    paused: bool,
    root: &TempDir,
    ids: [InstanceId; 3],
) -> (InstanceStateSummary, InstanceStateSummary) {
    let states = [(); 3].map(|()| Arc::new(FakeState::default()));
    let bench = start_edit(root, ids, &states, |settings| settings);
    if paused {
        pause_released(&bench.host, A, 5310);
    }
    let before = summary(&bench.host);
    bench.reader.answer(ChangedFile::of(root, ids, edit));
    let (receipt, outcome, _) = apply(&bench.host, CHANGED, None);
    assert!(outcome.is_none(), "{:?}: {outcome:?}", edit.members);
    assert_changed(&receipt, ids, edit, false);
    assert_eq!(bench.reader.adopted(), [CHANGED], "{:?}", edit.members);
    let applied = summary(&bench.host);
    assert_ne!(applied, before, "{:?}: the change is taken", edit.members);
    assert_eq!(
        applied.instance_pauses, before.instance_pauses,
        "{:?}: no pause is set or lifted",
        edit.members
    );
    assert_eq!(applied.global_pause, None, "{:?}", edit.members);
    assert!(
        bench.host.fatal_error().expect("runtime health").is_none(),
        "{:?}",
        edit.members
    );
    bench.host.close().expect("close the host");
    let restarted = restart_changed(root, ids, &states, edit);
    let again = summary(&restarted);
    assert!(restarted.fatal_error().expect("runtime health").is_none());
    restarted.close().expect("close the restarted host");
    (applied, again)
}

// (1) Each member a running Runtime takes in place (`resource_package`, the stuck-recovery pair,
// `start_emulator`, a setting of `execution`, `start_paused` named `false`), A running unpaused: the
// apply answers A's change with its members, `command.validated` its terminal, the file adopted, no
// pause set or lifted; the host closed and the same root started with the changed file leaves the
// summary the apply left (the configuration facts and their selection, the version, the instance
// table's record, the bindings, the pauses by scope, alias, reason and stage). Goes red when a member
// is refused, when the table's record or the configuration in effect is not replaced, or when a fact a
// start records is not.
#[test]
fn b1_4_1_a_restart_of_a_file_changed_in_place_leaves_the_summary_the_apply_left() {
    for edit in in_place() {
        let root = TempDir::new().expect("tempdir");
        let ids = [instance_id(), instance_id(), instance_id()];
        let (applied, restarted) = changed_and_restarted(&edit, false, &root, ids);
        assert_eq!(
            applied
                .config_facts
                .get(actingcommand_contract::CONFIG_SELECTION_FACT_KEY),
            Some(
                &selection(CHANGED)
                    .to_fact_record(0, OriginModule::Runtime)
                    .value
            ),
            "{:?}",
            edit.members
        );
        assert_eq!(
            restarted.without_pause_revisions(),
            applied.without_pause_revisions(),
            "{:?}",
            edit.members
        );
    }
}

// (2) Each member taken only while the instance is quiet (`startup_package`, the first
// `recognition_package` of the file, with its subsystem row, `application_id`), A paused by a person
// first: as (1), A's pause kept through the apply and the restart. What the apply took is in the
// summary too: the startup package of A's record, A's recognition binding.
#[test]
fn b1_4_2_a_restart_of_a_file_changed_on_a_quiet_instance_leaves_the_summary_the_apply_left() {
    for edit in quiet() {
        let root = TempDir::new().expect("tempdir");
        let ids = [instance_id(), instance_id(), instance_id()];
        let (applied, restarted) = changed_and_restarted(&edit, true, &root, ids);
        assert_eq!(
            applied.instance_pauses[A].1,
            InstancePauseStage::Released,
            "{:?}",
            edit.members
        );
        assert_eq!(
            applied.instance_table[&ids[0]].startup_package.is_some(),
            edit.members == [STARTUP_PACKAGE],
            "{:?}",
            edit.members
        );
        assert_eq!(
            applied
                .fact_refresh_bindings
                .get(A)
                .map(|binding| binding.path.clone()),
            (edit.members == [RECOGNITION_PACKAGE]).then(|| recognition_of_a(root.path())),
            "{:?}",
            edit.members
        );
        assert_eq!(
            restarted.without_pause_revisions(),
            applied.without_pause_revisions(),
            "{:?}",
            edit.members
        );
    }
}

// (3) An apply stopped after each of its steps from its first record on (for the application its
// `runtime.instance_bound`, the configuration facts, memory, the reader's adoption): the Runtime
// halts, and a start of the same root with the changed file leaves the summary a restart after the
// completed apply leaves.
#[test]
fn b1_4_3_a_change_stopped_after_any_step_restarts_to_the_completed_changes_state() {
    let ids = [instance_id(), instance_id(), instance_id()];
    for edit in [application_changed(), startup_changed()] {
        let reference_root = TempDir::new().expect("tempdir");
        let reference = without_root(
            changed_and_restarted(&edit, true, &reference_root, ids).1,
            ids,
        );
        for step in [
            ApplyStep::Bound,
            ApplyStep::Configured,
            ApplyStep::InEffect,
            ApplyStep::Adopted,
        ] {
            if step == ApplyStep::Bound && edit.application_id.is_none() {
                continue;
            }
            let label = format!("{:?} {step:?}", edit.members);
            let root = TempDir::new().expect("tempdir");
            let states = [(); 3].map(|()| Arc::new(FakeState::default()));
            let bench = start_edit(&root, ids, &states, |settings| settings);
            pause_released(&bench.host, A, 5320);
            bench
                .host
                .stop_apply_after_for_test(Some(step))
                .expect("arm the stop");
            bench.reader.answer(ChangedFile::of(&root, ids, &edit));
            let (receipt, _, _) = apply(&bench.host, CHANGED, None);
            assert_eq!(
                receipt.state(),
                RuntimeReceiptState::Failed,
                "{label}: {receipt:?}"
            );
            assert!(
                bench.host.fatal_error().expect("runtime health").is_some(),
                "{label}"
            );
            assert!(bench.host.close().is_err(), "{label}: the Runtime halted");
            let restarted = restart_changed(&root, ids, &states, &edit);
            let again = summary(&restarted);
            assert!(restarted.fatal_error().expect("runtime health").is_none());
            restarted.close().expect("close the restarted host");
            assert_eq!(without_root(again, ids), reference, "{label}");
        }
    }
}

/// `summary` without its pauses' revisions and with the path of A's startup package, which two roots
/// hold each under its own directory, left out of A's record (whether it has one is compared in (2)).
fn without_root(summary: InstanceStateSummary, ids: [InstanceId; 3]) -> InstanceStateSummary {
    let mut summary = summary.without_pause_revisions();
    if let Some(record) = summary.instance_table.get_mut(&ids[0]) {
        record.startup_package = None;
    }
    summary
}

// (4) A file that needs A quiet, with A not quiet, is refused `instance_not_quiet` naming A, its
// request recorded as its command, `command.received` and `command.rejected` alone, the summary and
// the Runtime's facts as they were: for each such member A unpaused (while its dry run answers the
// change: only an apply judges quiet); and with A paused, each of a contained run, a policy run, a
// client's reset owed and a person's request waiting alone. With none of them the change completes,
// a ladder and a startup package held back by A's pause waiting there and staying in their places
// (fix round 1: a removal's quiet).
#[test]
fn b1_4_4_an_instance_not_quiet_refuses_and_nothing_changes() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = [(); 3].map(|()| Arc::new(FakeState::default()));
    let bench = start_edit(&root, ids, &states, |settings| settings);
    let host = &bench.host;
    let not_quiet = InstanceChangeProblem::InstanceNotQuiet;
    for edit in quiet() {
        bench.reader.answer(ChangedFile::of(&root, ids, &edit));
        let (checked, outcome, _) = dry_run(host);
        assert!(outcome.is_none(), "{:?}: {outcome:?}", edit.members);
        assert_changed(&checked, ids, &edit, true);
        let Some(RuntimeResult::InstanceChangeApplied { change }) = checked.result() else {
            panic!("a change: {checked:?}");
        };
        assert!(change.needs_quiet(), "{:?}", edit.members);
        assert_refused(
            &bench,
            ChangedFile::of(&root, ids, &edit),
            not_quiet,
            &format!("{:?} unpaused", edit.members),
        );
    }

    pause_released(host, A, 5330);
    let edit = startup_changed();
    let refused = |label: &str| {
        assert_refused(&bench, ChangedFile::of(&root, ids, &edit), not_quiet, label);
    };
    host.hold_contained_run_for_test(ids[0], true)
        .expect("a contained run");
    refused("a contained run");
    host.hold_contained_run_for_test(ids[0], false)
        .expect("no contained run");
    host.hold_policy_run_for_test(ids[0], true)
        .expect("a policy run");
    refused("a policy run");
    host.hold_policy_run_for_test(ids[0], false)
        .expect("no policy run");
    let connection = ConnectionId::new(5331).expect("connection");
    host.owe_client_reset_for_test(A, connection, true)
        .expect("a client's reset owed");
    refused("a client's reset owed");
    host.owe_client_reset_for_test(A, connection, false)
        .expect("no reset owed");
    host.queue_bare_claim_for_test(ids[0], Some(ClaimKind::SelfCheck))
        .expect("a person's request waits");
    refused("a person's request waiting");
    host.queue_bare_claim_for_test(ids[0], None)
        .expect("the queue emptied");
    let held_back = [ClaimKind::Ladder, ClaimKind::StartupPackage];
    for kind in held_back {
        host.queue_bare_claim_for_test(ids[0], Some(kind))
            .expect("a routine claim waits");
    }
    bench.reader.answer(ChangedFile::of(&root, ids, &edit));
    let (receipt, _, _) = apply(host, CHANGED, None);
    assert_changed(&receipt, ids, &edit, false);
    let (holder, waiting) = host.instance_claims_for_test(A).expect("A's claims");
    assert_eq!(holder, None);
    assert_eq!(waiting.len(), held_back.len(), "{waiting:?}");
    assert!(
        held_back.iter().all(|kind| waiting.contains(kind)),
        "{waiting:?}"
    );
    host.queue_bare_claim_for_test(ids[0], None)
        .expect("the queue emptied");
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// (5) B's direct run is held at its device's open while A's entry is changed, first in place with A
// unpaused, then its application with A paused: both applies complete, B is never paused and nothing
// is paused globally, and B's run then ends a success.
#[test]
fn b1_4_5_another_instances_run_goes_on_while_an_entry_changes() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = [(); 3].map(|()| Arc::new(FakeState::default()));
    let package = direct_run_package(&root, &states[1]);
    let bench = start_edit(&root, ids, &states, |settings| settings);
    let host = &bench.host;
    let (entered, opening) = mpsc::channel();
    let (release, released) = mpsc::channel();
    *states[1].open_hold.lock().expect("fake open hold") = Some((entered, released));
    let run_ids = IdentifierIssuer::new().expect("identifier issuer");
    let run = runtime_request(
        &run_ids,
        RuntimeOperation::run_contained_task(
            B,
            run_ids.mint_holder_id().expect("holder"),
            ContainedTaskRequest::new(package).expect("task request"),
        ),
    );
    let ran = thread::scope(|scope| {
        let running = scope.spawn(|| {
            host.process_request_for_test(&run, ConnectionId::new(5341).expect("connection"))
                .expect("B's run")
        });
        opening
            .recv_timeout(GATE_WAIT)
            .expect("B's run is opening its device");
        for (edit, paused) in [(in_place().remove(1), false), (application_changed(), true)] {
            if paused {
                pause_released(host, A, 5342);
            }
            bench.reader.answer(ChangedFile::of(&root, ids, &edit));
            let (receipt, _, _) = apply(host, CHANGED, None);
            assert_changed(&receipt, ids, &edit, false);
            let after = summary(host);
            assert!(!after.instance_pauses.contains_key(B), "{after:?}");
            assert_eq!(after.global_pause, None);
        }
        release.send(()).expect("let B's open go on");
        running.join().expect("B's run thread")
    });
    assert_eq!(ran.state(), RuntimeReceiptState::Completed, "{ran:?}");
    assert!(matches!(
        ran.result(),
        Some(RuntimeResult::ContainedTaskCompleted {
            task_result: TaskOutcome::Success,
            ..
        })
    ));
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

/// A paused, then observed by a person (a keyless observation), so that its session is open; answers
/// how many closes its capture backend has seen then.
fn observed_while_paused(host: &RuntimeHost, state: &FakeState, connection: u64) -> usize {
    pause_released(host, A, connection);
    let (observed, outcome, _) = ask(
        host,
        RuntimeOperation::ObserveReadonly {
            instance_alias: A.to_owned(),
        },
    );
    assert_eq!(
        observed.state(),
        RuntimeReceiptState::Completed,
        "{observed:?} {outcome:?}"
    );
    state.capture_close_count.load(Ordering::SeqCst)
}

// (6) A's application changed with its session open (A paused, then observed by a person): the
// session is closed once, and the application of the backend table is the new one: A's paired session,
// which the registry opened with the old application before (its index read for the old package), is
// opened after with the new one, the index read again for the new package. One more
// `runtime.instance_bound` of A is recorded. A, resumed, ends a direct run a success. Goes red when
// the session is not closed, or when a session opens with the application, or the index, of before.
#[test]
fn b1_4_6_a_changed_application_closes_the_session_and_the_next_opens_with_it() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = [(); 3].map(|()| Arc::new(FakeState::default()));
    let package = direct_run_package(&root, &states[0]);
    let bench = start_edit(&root, ids, &states, |settings| settings);
    let host = &bench.host;
    let first = bench.table.opened();
    assert!(first.contains(OLD_APPLICATION), "{first}");
    assert!(!first.contains(NEW_APPLICATION), "{first}");
    let closes = observed_while_paused(host, &states[0], 5350);
    let bound = bound_records(host, A).len();
    let edit = application_changed();
    bench.reader.answer(ChangedFile::of(&root, ids, &edit));
    let (receipt, outcome, _) = apply(host, CHANGED, None);
    assert!(outcome.is_none(), "{outcome:?}");
    assert_changed(&receipt, ids, &edit, false);
    assert_eq!(
        states[0].capture_close_count.load(Ordering::SeqCst),
        closes + 1,
        "A's session closed once"
    );
    assert_eq!(bound_records(host, A).len(), bound + 1);
    let second = bench.table.opened();
    assert!(second.contains(NEW_APPLICATION), "{second}");
    assert_eq!(
        *bench.table.asked.reads.lock().expect("the reads"),
        [OLD_APPLICATION, NEW_APPLICATION],
        "the index is read once for each application"
    );
    let resumed = resume(host, instance_scope(A), 5351);
    assert_eq!(
        resumed.state(),
        RuntimeReceiptState::Completed,
        "{resumed:?}"
    );
    let run_ids = IdentifierIssuer::new().expect("identifier issuer");
    let (ran, _, _) = ask(
        host,
        RuntimeOperation::run_contained_task(
            A,
            run_ids.mint_holder_id().expect("holder"),
            ContainedTaskRequest::new(package).expect("task request"),
        ),
    );
    assert_eq!(ran.state(), RuntimeReceiptState::Completed, "{ran:?}");
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// (7) As (6), but A's close leaves its resources unconfirmed: the change is refused
// `instance_not_quiet` naming A, that failure its cause, no configuration fact of the file recorded,
// the file not adopted and the application the old one; only A is fenced and the Runtime runs on.
#[test]
fn b1_4_7_a_close_that_stays_unconfirmed_refuses_the_change_and_fences_the_instance_alone() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = [(); 3].map(|()| Arc::new(FakeState::default()));
    let bench = start_edit(&root, ids, &states, |settings| settings);
    let host = &bench.host;
    observed_while_paused(host, &states[0], 5360);
    let unconfirmed = || {
        DeviceError::fatal("synthetic close left its child unconfirmed").with_resource_summary(
            actingcommand_device::DeviceResourceQuiescence::Unconfirmed,
            1,
        )
    };
    *states[0]
        .capture_close_error
        .lock()
        .expect("capture close error") = Some(unconfirmed());
    *states[0].close_error.lock().expect("close error") = Some(unconfirmed());
    let selected = |host: &RuntimeHost| {
        summary(host)
            .config_facts
            .get(actingcommand_contract::CONFIG_SELECTION_FACT_KEY)
            .cloned()
    };
    let before = selected(host);
    bench
        .reader
        .answer(ChangedFile::of(&root, ids, &application_changed()));
    let (receipt, outcome, _) = apply(host, CHANGED, None);
    assert_eq!(receipt.state(), RuntimeReceiptState::Denied, "{receipt:?}");
    let outcome = outcome.expect("the refusal's outcome");
    assert_eq!(
        outcome.value("alias").and_then(Value::as_str),
        Some(A),
        "{outcome:?}"
    );
    assert!(
        !outcome.causes().is_empty(),
        "the close's failure: {outcome:?}"
    );
    assert_eq!(
        problem(Some(outcome)),
        InstanceChangeProblem::InstanceNotQuiet.as_str()
    );
    assert_eq!(selected(host), before, "no fact of the file");
    assert!(bench.reader.adopted().is_empty());
    assert!(bench.table.opened().contains(OLD_APPLICATION));
    assert!(!bench.table.opened().contains(NEW_APPLICATION));
    let kept = |id: InstanceId, alias: &str| {
        host.instance_leftovers_for_test(id, alias)
            .expect("what the stores keep")
            .contains(&"resource_fences")
    };
    assert!(kept(ids[0], A), "A is fenced");
    assert!(!kept(ids[1], B), "B is not");
    assert!(host.fatal_error().expect("runtime health").is_none());
}

/// The file refused `unsupported_change` naming A and `keys`, in a dry run and in an apply alike,
/// nothing changed.
fn assert_takes_the_restart(bench: &EditBench, file: &ChangedFile, keys: &[String]) {
    bench.reader.answer(file.clone());
    assert_answer_takes_the_restart(bench, keys);
}

/// [`assert_takes_the_restart`] of the file `bench`'s reader answers with.
fn assert_answer_takes_the_restart(bench: &EditBench, keys: &[String]) {
    let (checked, outcome, _) = dry_run(&bench.host);
    assert_eq!(checked.state(), RuntimeReceiptState::Denied, "{checked:?}");
    let outcome = outcome.expect("the dry run's refusal");
    assert_eq!(named(&outcome, "keys"), keys, "{outcome:?}");
    assert_eq!(
        problem(Some(outcome)),
        InstanceChangeProblem::UnsupportedChange.as_str()
    );
    let outcome = assert_answer_refused(
        bench,
        InstanceChangeProblem::UnsupportedChange,
        &format!("{keys:?}"),
    );
    assert_eq!(named(&outcome, "keys"), keys, "{outcome:?}");
}

// (8) What only a restart takes is `unsupported_change` naming A and the keys, in a dry run and in an
// apply alike, nothing changed: members no running Runtime takes beside ones it does (a backend among
// them since hot slice 4), the policy's row, `start_paused` named `true` while no start applied it (a
// start of the file would pause A), and the application of a member of a device group.
#[test]
fn b1_4_8_what_only_a_restart_takes_is_unsupported_and_names_its_keys() {
    let member = |name: &str| format!("instances[{A}].{name}");
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = [(); 3].map(|()| Arc::new(FakeState::default()));
    let bench = start_edit(&root, ids, &states, |settings| settings);
    let cooldown = in_place().remove(1);
    assert_takes_the_restart(
        &bench,
        &ChangedFile::naming(
            &root,
            ids,
            &cooldown,
            &["adb_path", STUCK_RECOVERY, TOUCH_BACKEND],
        ),
        &[member("adb_path")],
    );
    assert_takes_the_restart(
        &bench,
        &ChangedFile::naming(&root, ids, &cooldown, &["policy.facts.instances"]),
        &["policy.facts.instances".to_owned()],
    );
    let held_at_start = Edit {
        members: &[START_PAUSED],
        settings: |config, _| config,
        rows: |_| vec![(START_PAUSED, FactScalar::Boolean(true))],
        application_id: None,
    };
    assert_takes_the_restart(
        &bench,
        &ChangedFile::of(&root, ids, &held_at_start),
        &[member(START_PAUSED)],
    );
    assert!(bench.host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");

    let root = TempDir::new().expect("tempdir");
    let bench = start_edit(&root, ids, &states, |settings| {
        settings.with_device_group_names(BTreeMap::from([(A.to_owned(), "b1-4-group".to_owned())]))
    });
    pause_released(&bench.host, A, 5370);
    assert_takes_the_restart(
        &bench,
        &ChangedFile::of(&root, ids, &application_changed()),
        &[member(APPLICATION_ID_MEMBER)],
    );
    assert!(bench.host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

/// How often the devices were opened and closed.
fn sessions(states: &[Arc<FakeState>; 3]) -> Vec<[usize; 3]> {
    states
        .iter()
        .map(|state| {
            [
                state.open_count.load(Ordering::Acquire),
                state.capture_open_count.load(Ordering::Acquire),
                state.capture_close_count.load(Ordering::Acquire),
            ]
        })
        .collect()
}

/// `summary` as a change and a restart after it are compared: without its pauses' revisions, and
/// without each instance's availability, which the link, the device state and the self-check decide by
/// what they see (a handset paused after its start was checked, one paused before it is not).
fn compared(summary: InstanceStateSummary) -> InstanceStateSummary {
    let mut summary = summary.without_pause_revisions();
    summary
        .seeded_facts
        .retain(|(_, key), _| key != POLICY_INSTANCE_AVAILABLE_KEY);
    summary
}

/// Hot slice 4: the two backends of A's entry, the touch backend first, as rows of its section, and its
/// stuck recovery off: a preparation that fails starts no ladder, which would hold A's device.
fn backend_rows([touch, capture]: [&str; 2]) -> Rows {
    vec![
        (STUCK_RECOVERY, FactScalar::Boolean(false)),
        (TOUCH_BACKEND, FactScalar::String(touch.to_owned())),
        (CAPTURE_BACKEND, FactScalar::String(capture.to_owned())),
    ]
}

/// A change of both backends of A's entry, named as the reader names them; its rows are the caller's.
fn backends_changed() -> Edit {
    Edit {
        members: &[CAPTURE_BACKEND, TOUCH_BACKEND],
        settings: |config, _| config,
        rows: |_| Vec::new(),
        application_id: None,
    }
}

/// The fake device `state` registered with these backends.
fn register_backends(state: &FakeState, [touch, capture]: [&str; 2]) {
    *state.backends.lock().expect("fake backends") = Some((touch.to_owned(), capture.to_owned()));
}

/// The backends the fake device `state` is registered with.
fn registered_backends(state: &FakeState) -> [String; 2] {
    let (touch, capture) = state
        .backends
        .lock()
        .expect("fake backends")
        .clone()
        .expect("a device with backends");
    [touch, capture]
}

/// A resumed by a person: the self-check of its reconnect.
fn resumed_check(host: &RuntimeHost, connection: u64) -> SchedulingResumeSelfCheck {
    let resumed = resume(host, instance_scope(A), connection);
    assert_eq!(
        resumed.state(),
        RuntimeReceiptState::Completed,
        "{resumed:?}"
    );
    match resumed.result() {
        Some(RuntimeResult::SchedulingResumed {
            selfcheck: Some(selfcheck),
            ..
        }) => selfcheck.clone(),
        _ => panic!("a resume's self-check: {resumed:?}"),
    }
}

/// The change `edit` of A applied on `bench` (`root`): completed, answered as `edit` says.
fn assert_applied(bench: &EditBench, root: &TempDir, ids: [InstanceId; 3], edit: &Edit) {
    bench.reader.answer(ChangedFile::of(root, ids, edit));
    let (receipt, outcome, _) = apply(&bench.host, CHANGED, None);
    assert!(outcome.is_none(), "{:?}: {outcome:?}", edit.members);
    assert_changed(&receipt, ids, edit, false);
}

/// Who holds A's device and what of A waits for it.
fn claims_of_a(host: &RuntimeHost) -> (Option<ClaimKind>, Vec<ClaimKind>) {
    host.instance_claims_for_test(A).expect("A's claims")
}

/// The default trigger item that starts a ladder at an instance's third failure within ten minutes.
const STABILITY_BURST: &str = "stability_burst";

/// A observed by a person while its device `state` gives no picture: one failure of A, in no preparation.
fn observation_fails(host: &RuntimeHost, state: &FakeState) {
    state.fail_capture.store(true, Ordering::Release);
    let (observed, outcome, _) = ask(
        host,
        RuntimeOperation::ObserveReadonly {
            instance_alias: A.to_owned(),
        },
    );
    assert_eq!(
        observed.state(),
        RuntimeReceiptState::Failed,
        "{observed:?} {outcome:?}"
    );
    state.fail_capture.store(false, Ordering::Release);
}

/// How many failures of A count toward [`STABILITY_BURST`] now, and how many times they were enough for
/// a ladder the lease sweep has not taken up yet.
fn counted(host: &RuntimeHost) -> (usize, usize) {
    let (window, bursts) = host
        .stability_window_for_test(A, STABILITY_BURST)
        .expect("A's window");
    (window.len(), bursts)
}

/// A's startup package queued behind A's pause, and kept in `host.idle_state` as an emulator start's
/// hand-off keeps it.
fn queue_startup_behind_the_pause(host: &RuntimeHost, ids: [InstanceId; 3]) {
    host.schedule_startup_package_for_test(A)
        .expect("A's startup package is scheduled");
    host.keep_startup_package_for_test(ids[0], A)
        .expect("A's waiting startup package is kept");
    assert_eq!(claims_of_a(host), (None, vec![ClaimKind::StartupPackage]));
    assert_eq!(summary(host).idle_startup_queued, [A]);
}

// (9) Fix round 1: A under a takeover (a hold with a deadline) declared realtime: a change of
// `execution`, `display_layout` or `display_safe_area`, which the takeover's loaded package would not
// take, is refused `instance_not_quiet` naming A, the member and the takeover's hold, nothing changed,
// while its dry run answers it; the stuck-recovery pair is taken all the same, and so is `execution`
// once the takeover is normal. Goes red when such a change is applied under the realtime takeover,
// when the refusal does not say whose hold it is, or when the members are refused without one.
#[test]
fn b1_4_9_a_realtime_takeover_keeps_the_settings_its_package_was_loaded_with() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = [(); 3].map(|()| Arc::new(FakeState::default()));
    let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
    let bench = start_edit(&root, ids, &states, |settings| {
        settings.with_runtime_clock(clock)
    });
    let host = &bench.host;
    let hold = SchedulingPauseReason::new(TAKEOVER).expect("a takeover's hold");
    let (held, outcome, _) = ask(
        host,
        RuntimeOperation::PauseScheduling {
            scope: instance_scope(A),
            pause_reason: hold.clone(),
            drain_timeout_ms: 1_000,
            pause_mode: SchedulingPauseMode::QuietOrLift,
            expires_at_unix_ms: Some(TAKEOVER_ENDS),
        },
    );
    assert_eq!(
        held.state(),
        RuntimeReceiptState::Completed,
        "{held:?} {outcome:?}"
    );
    host.write_realtime_takeover_for_test(A, &hold, true)
        .expect("the takeover is realtime");
    let kept: [&'static [&'static str]; 3] =
        [&["execution"], &["display_layout"], &["display_safe_area"]];
    for members in kept {
        let edit = Edit {
            members,
            settings: |config, _| config,
            rows: |_| Vec::new(),
            application_id: None,
        };
        bench.reader.answer(ChangedFile::of(&root, ids, &edit));
        let (checked, outcome, _) = dry_run(host);
        assert!(outcome.is_none(), "{members:?}: {outcome:?}");
        assert_changed(&checked, ids, &edit, true);
        let refused = assert_refused(
            &bench,
            ChangedFile::of(&root, ids, &edit),
            InstanceChangeProblem::InstanceNotQuiet,
            members[0],
        );
        assert_eq!(
            refused.value("hold_reason").and_then(Value::as_str),
            Some(TAKEOVER),
            "{refused:?}"
        );
        assert_eq!(
            named(&refused, "keys"),
            [format!("instances[{A}].{}", members[0])],
            "{refused:?}"
        );
    }
    assert_applied(&bench, &root, ids, &in_place().remove(1));
    host.write_realtime_takeover_for_test(A, &hold, false)
        .expect("the takeover is normal");
    assert_applied(&bench, &root, ids, &in_place().remove(3));
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// (10) Fix round 1: A paused with its session open and its startup package, of which nothing is at
// its path, waiting behind the pause: A's application is changed (the session closed once, on a close
// lease the waiting claim is not ahead of), then its startup package, which is there now; the claim
// stays in its place through both. After the resume that claim runs the new package to its success,
// once, and nothing of it is kept for the next start. Goes red when a claim the pause holds back
// keeps A not quiet or refuses the close lease, and when the claim runs the package it was queued
// with, whose admission fails.
#[test]
fn b1_4_10_a_startup_package_waiting_behind_the_pause_runs_as_the_changed_entry_names_it() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = [(); 3].map(|()| Arc::new(FakeState::default()));
    let package = direct_run_package(&root, &states[0]);
    fs::copy(&package, startup_of_a(root.path())).expect("the new startup package");
    let bench = start_edit(&root, ids, &states, |settings| {
        with_startup_of_before(settings, root.path())
    });
    let host = &bench.host;
    let closes = observed_while_paused(host, &states[0], 5380);
    queue_startup_behind_the_pause(host, ids);
    let application = Edit {
        settings: with_startup_of_before,
        ..application_changed()
    };
    for edit in [application, startup_changed()] {
        assert_applied(&bench, &root, ids, &edit);
        assert_eq!(
            claims_of_a(host),
            (None, vec![ClaimKind::StartupPackage]),
            "{:?}",
            edit.members
        );
    }
    assert_eq!(
        states[0].capture_close_count.load(Ordering::SeqCst),
        closes + 1,
        "A's session closed once"
    );

    let resumed = resume(host, instance_scope(A), 5381);
    assert_eq!(
        resumed.state(),
        RuntimeReceiptState::Completed,
        "{resumed:?}"
    );
    wait_until("the end of A's startup run", || {
        claims_of_a(host) == (None, Vec::new())
    });
    let completed = host
        .query_persisted_events_for_test(EventQuery {
            event_type: Some(EventType::TaskCompleted),
            ..EventQuery::default()
        })
        .expect("the completed runs");
    assert_eq!(completed.len(), 1, "the new startup package ran once");
    assert!(summary(host).idle_startup_queued.is_empty());
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// (11) Fix round 1: A paused with its startup package waiting behind the pause, its entry then
// changed to name none: the waiting claim is cancelled and `host.idle_state` keeps it no more, and a
// restart of the changed file leaves the summary the apply left. Goes red when the claim stays, or
// when what a restart would queue again stays kept.
#[test]
fn b1_4_11_a_startup_package_taken_away_takes_its_waiting_claim_with_it() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = [(); 3].map(|()| Arc::new(FakeState::default()));
    let bench = start_edit(&root, ids, &states, |settings| {
        with_startup_of_before(settings, root.path())
    });
    pause_released(&bench.host, A, 5390);
    queue_startup_behind_the_pause(&bench.host, ids);
    let none = Edit {
        settings: |config, _| config,
        ..startup_changed()
    };
    assert_applied(&bench, &root, ids, &none);
    assert_eq!(claims_of_a(&bench.host), (None, Vec::new()));
    let applied = summary(&bench.host);
    assert!(applied.idle_startup_queued.is_empty(), "{applied:?}");
    assert!(bench.host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
    let restarted = restart_changed(&root, ids, &states, &none);
    assert_eq!(
        summary(&restarted).without_pause_revisions(),
        applied.without_pause_revisions()
    );
    assert_eq!(claims_of_a(&restarted), (None, Vec::new()));
    restarted.close().expect("close the restarted host");
}

// (12) Fix round 1: the scheduler workbench's reread of every binding's marks has read A's recognition
// package where the entry named it before when an apply changes A's `recognition_package`, before the
// reread takes the map again: the binding in use after both is the new package's. Goes red when the
// reread writes what it read of the package of before.
#[test]
fn b1_4_12_a_reread_begun_before_a_change_never_puts_the_package_of_before_back() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = [(); 3].map(|()| Arc::new(FakeState::default()));
    let bench = start_edit(&root, ids, &states, |settings| settings);
    let host = &bench.host;
    pause_released(host, A, 5400);
    host.set_fact_refresh_bindings_for_test(BTreeMap::from([(
        A.to_owned(),
        refresh_binding(
            &text(&root.path().join("b1-4-recognition-before")),
            Some("fixture.recognition"),
        ),
    )]))
    .expect("the bindings a start kept");
    let (read, reading) = mpsc::channel();
    let (applied, goes_on) = mpsc::channel();
    thread::scope(|scope| {
        let reread = scope.spawn(move || {
            host.reread_fact_refresh_bindings_meeting_for_test(Box::new(move || {
                let _ = read.send(());
                let _ = goes_on.recv_timeout(GATE_WAIT);
            }))
        });
        reading
            .recv_timeout(GATE_WAIT)
            .expect("the reread read the files");
        assert_applied(&bench, &root, ids, &recognition_changed());
        applied.send(()).expect("let the reread go on");
        reread
            .join()
            .expect("the reread's thread")
            .expect("the reread");
    });
    let bindings = host.fact_refresh_bindings_for_test().expect("the bindings");
    assert_eq!(
        bindings.get(A).map(|binding| binding.path.clone()),
        Some(recognition_of_a(root.path())),
        "{bindings:?}"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// (13) Fix round 1: a start whose file declares A's `start_paused` finds A paused by a person, so the
// first-start rule waits for that pause's end; A's entry then changed to declare `start_paused` false:
// nothing waits any more, as after a start of that file. Goes red when the wait stays, whose pause A's
// resume would then set.
#[test]
fn b1_4_13_an_entry_that_no_longer_starts_paused_ends_the_first_start_rules_wait() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = [(); 3].map(|()| Arc::new(FakeState::default()));
    let before = start_edit(&root, ids, &states, |settings| settings);
    pause_released(&before.host, A, 5410);
    before
        .host
        .close()
        .expect("close the host without the member");
    let bench = start_edit(&root, ids, &states, |settings| {
        settings.with_start_paused(BTreeSet::from([ids[0]]))
    });
    let waits = || {
        bench
            .host
            .instance_leftovers_for_test(ids[0], A)
            .expect("what the stores keep")
            .contains(&"start_pause_unapplied")
    };
    assert!(waits(), "the rule waits for the person's pause to end");
    assert_applied(&bench, &root, ids, &in_place().remove(4));
    assert!(!waits());
    assert!(bench.host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// (14) Fix round 1: A's own direct run is held at its device's open while a member of A's entry taken
// in place changes: the apply completes, A is not paused, and A's run then ends a success.
#[test]
fn b1_4_14_an_instances_own_run_goes_on_while_a_member_of_its_entry_changes_in_place() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = [(); 3].map(|()| Arc::new(FakeState::default()));
    let package = direct_run_package(&root, &states[0]);
    let bench = start_edit(&root, ids, &states, |settings| settings);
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
            ContainedTaskRequest::new(package).expect("task request"),
        ),
    );
    let ran = thread::scope(|scope| {
        let running = scope.spawn(|| {
            host.process_request_for_test(&run, ConnectionId::new(5420).expect("connection"))
                .expect("A's run")
        });
        opening
            .recv_timeout(GATE_WAIT)
            .expect("A's run is opening its device");
        assert_applied(&bench, &root, ids, &in_place().remove(1));
        assert!(!summary(host).instance_pauses.contains_key(A));
        release.send(()).expect("let A's open go on");
        running.join().expect("A's run thread")
    });
    assert_eq!(ran.state(), RuntimeReceiptState::Completed, "{ran:?}");
    assert!(matches!(
        ran.result(),
        Some(RuntimeResult::ContainedTaskCompleted {
            task_result: TaskOutcome::Success,
            ..
        })
    ));
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

/// The rule under which a direct run's failure starts a ladder, a row of the file in use and of the
/// changed one alike.
fn ladder_rule() -> Rows {
    vec![(RULE_DIRECT_RUNS, FactScalar::String("trigger".to_owned()))]
}

/// A start of the file in use with [`ladder_rule`].
fn start_with_ladders(
    root: &TempDir,
    ids: [InstanceId; 3],
    states: &[Arc<FakeState>; 3],
) -> EditBench {
    start_edit(root, ids, states, |settings| {
        settings.with_config_manifest(manifest_with(ids, ladder_rule()))
    })
}

/// [`application_changed`] of a file with [`ladder_rule`].
fn application_changed_with_ladders() -> Edit {
    Edit {
        rows: |_| ladder_rule(),
        ..application_changed()
    }
}

/// A direct run of A that fails on a screen no package knows, bound to a return-home package of its
/// own which presses once on the screen A's captures show from then on, and goes no further.
fn fail_a_run_with_a_return_home(root: &TempDir, host: &RuntimeHost, state: &FakeState) {
    let package = direct_run_package(root, state);
    let return_home = root.path().join("b1-4-return-home-a.zip");
    fs::write(
        &return_home,
        neutral_non_home_start_contained_task_package(true),
    )
    .expect("the run's return-home package");
    let task = ContainedTaskRequest::new(package)
        .and_then(|task| task.with_recovery(ContainedTaskRecoveryBinding::new(text(&return_home))?))
        .expect("a run bound to its return-home package");
    let run_ids = IdentifierIssuer::new().expect("identifier issuer");
    state.unknown_capture.store(true, Ordering::Release);
    let (ran, _, _) = ask(
        host,
        RuntimeOperation::run_contained_task(A, run_ids.mint_holder_id().expect("holder"), task),
    );
    assert_eq!(ran.state(), RuntimeReceiptState::Failed, "{ran:?}");
    state.unknown_capture.store(false, Ordering::Release);
}

/// Every `recovery_ladder_suppressed` as its reason and its `until_unix_ms`.
fn suppressions(host: &RuntimeHost) -> Vec<(RecoveryLadderSuppression, u64)> {
    phases(&all_events(host))
        .into_iter()
        .filter_map(|(_, phase)| match phase {
            RuntimeLifecyclePhase::RecoveryLadderSuppressed {
                reason,
                until_unix_ms,
                ..
            } => Some((reason, until_unix_ms)),
            _ => None,
        })
        .collect()
}

/// A resumed by a person, whatever waited for it let go: no ladder starts, nothing of A waits and
/// A's device has had no input but `inputs`.
fn assert_no_ladder_after_the_pause(
    host: &RuntimeHost,
    state: &FakeState,
    inputs: usize,
    connection: u64,
) {
    let resumed = resume(host, instance_scope(A), connection);
    assert_eq!(
        resumed.state(),
        RuntimeReceiptState::Completed,
        "{resumed:?}"
    );
    host.entry_block_tick_for_test()
        .expect("the sweep's step of the held recoveries");
    host.expire_due_leases_for_test()
        .expect("the sweep's pump of the queue");
    assert_eq!(claims_of_a(host), (None, Vec::new()));
    let events = all_events(host);
    assert!(
        !phases(&events)
            .iter()
            .any(|(_, phase)| matches!(phase, RuntimeLifecyclePhase::RecoveryLadderStarted { .. })),
        "no ladder climbs"
    );
    assert_eq!(
        state.input_count.load(Ordering::Acquire),
        inputs,
        "the package of the application before presses nothing"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
}

// (15) Fix round 2: a run of A fails and the ladder its failure raises, bound to that run's own
// return-home package, waits in A's queue (for performance release, then behind A's pause) while A's
// application is changed: the change completes and cancels the ladder, recorded once as
// `recovery_ladder_suppressed` `admission_denied`; released and resumed, A climbs no ladder and its
// device has no more input. Goes red when the ladder keeps its place: resumed, it would run the
// return-home package of the application before, which presses on the screen A shows.
#[test]
fn b1_4_15_a_changed_application_cancels_the_ladder_waiting_behind_the_pause() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = [(); 3].map(|()| Arc::new(FakeState::default()));
    let bench = start_with_ladders(&root, ids, &states);
    let host = &bench.host;
    host.suspend_member_performance_for_test(A, true, true)
        .expect("A's ladders wait for performance release");
    fail_a_run_with_a_return_home(&root, host, &states[0]);
    assert_eq!(claims_of_a(host), (None, vec![ClaimKind::Ladder]));
    pause_released(host, A, 5430);
    assert_eq!(claims_of_a(host), (None, vec![ClaimKind::Ladder]));
    assert!(suppressions(host).is_empty());
    let inputs = states[0].input_count.load(Ordering::Acquire);

    assert_applied(&bench, &root, ids, &application_changed_with_ladders());
    assert_eq!(claims_of_a(host), (None, Vec::new()));
    assert_eq!(
        suppressions(host),
        [(RecoveryLadderSuppression::AdmissionDenied, 0)]
    );
    host.suspend_member_performance_for_test(A, false, false)
        .expect("A is released");
    assert_no_ladder_after_the_pause(host, &states[0], inputs, 5431);
    bench.host.close().expect("close the host");
}

// (16) Fix round 2: as (15), but the ladder of A's failed run is held for later, not queued: A is
// blocked at its entry and A's cool-down window suppressed the ladder, which the block holds until the
// window's end, through A's pause. A's changed application ends the block and drops the ladder, with
// its record (the trigger's `cooldown` once more), before any resume. Goes red when the recovery stays
// held: a pause that ends at its deadline ends no block, so the sweep would take the ladder up then.
#[test]
fn b1_4_16_a_changed_application_drops_the_ladder_held_for_a_cool_downs_end() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = [(); 3].map(|()| Arc::new(FakeState::default()));
    let bench = start_with_ladders(&root, ids, &states);
    let host = &bench.host;
    host.block_entry_for_test(A, "fixture.task", 1)
        .expect("A is blocked at its entry");
    host.open_recovery_cooldown_for_test(A, WINDOW_END)
        .expect("A's cool-down window");
    fail_a_run_with_a_return_home(&root, host, &states[0]);
    pause_released(host, A, 5440);
    let held_until = || {
        host.entry_block_for_test(A)
            .expect("A's entry block")
            .map(|(_, _, until_unix_ms)| until_unix_ms)
    };
    assert_eq!(held_until(), Some(Some(WINDOW_END)));
    let suppressed = (RecoveryLadderSuppression::Cooldown, WINDOW_END);
    assert_eq!(suppressions(host), [suppressed]);
    let inputs = states[0].input_count.load(Ordering::Acquire);

    assert_applied(&bench, &root, ids, &application_changed_with_ladders());
    assert_eq!(held_until(), None);
    assert_eq!(suppressions(host), [suppressed, suppressed]);
    host.open_recovery_cooldown_for_test(A, 0)
        .expect("the window is over");
    assert_no_ladder_after_the_pause(host, &states[0], inputs, 5441);
    bench.host.close().expect("close the host");
}

// (17) Fix round 2: A is fenced and the fence's ladder waits in A's queue behind A's pause while A's
// application is changed: the ladder is cancelled as any other, and the fence, which no ladder will
// prove any more, waits for a person with its rechecks. Goes red when the ladder keeps its place, and
// when the fence is left counting on a ladder that is gone.
#[test]
fn b1_4_17_a_fence_whose_ladder_a_changed_application_cancels_waits_for_a_person() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = [(); 3].map(|()| Arc::new(FakeState::default()));
    let bench = start_edit(&root, ids, &states, |settings| settings);
    let host = &bench.host;
    host.suspend_member_performance_for_test(A, true, true)
        .expect("A's ladders wait for performance release");
    host.fence_instance_unconfirmed_for_test(A)
        .expect("A is fenced");
    wait_until("the fence's ladder in A's queue", || {
        claims_of_a(host) == (None, vec![ClaimKind::Ladder])
    });
    pause_released(host, A, 5450);
    let awaits_person = || status_fence(host, A).map(|fence| fence.awaiting_person);
    assert_eq!(awaits_person(), Some(false));

    assert_applied(&bench, &root, ids, &application_changed());
    assert_eq!(claims_of_a(host), (None, Vec::new()));
    assert_eq!(
        suppressions(host),
        [(RecoveryLadderSuppression::AdmissionDenied, 0)]
    );
    assert_eq!(awaits_person(), Some(true));
    assert!(host.fatal_error().expect("runtime health").is_none());
}
