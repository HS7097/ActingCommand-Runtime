// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #501 E1 (`contracts/runtime-interface.md`, "The external runners"): the apply of
// `ApplyInstanceChange` whose file differs in the section `external_runners` alone
// (`runner_change.rs`), on the bench of `gate_513_b1_1b`: the host runs A and B on default fake
// devices with the test's backend table. A scripted reader answers a dry run and an apply alike with
// the file of the section the test sets. A restart of the applied file is a start of the same root
// with that file's settings. A run that uses a runner is a run of a `linear_steps` package whose
// second step is external; the fake device never shows the page after the first, so the run ends
// there and no program is started. It is a direct run, but for (7), where the policy dispatched it on
// a host of the policy fixture's one instance. The programs are files of a few bytes in a temporary
// folder that nothing opens but the runners' check; their names and the runners' are made up. Where
// a test holds a run at its device's open, the scope that asserts meanwhile owns the sender that lets
// the open go on, so an assertion that fails ends the run too and the test does not wait for ever.
// External runners E4 (`contracts/policy-suspension.md`, "A pair whose runs keep failing", *Released
// by its external runner*): (8) and (9) are of that same policy fixture's instance under a manual
// Runtime clock, its tasks due at every evaluation in the activity window of `gate_372k2`; each run is
// evaluated, admitted and settled at once as the test says, with the outcome the kernel gives a run
// that ended for want of its runner. No program, no device is reached and nothing sleeps.
// External runners R2: an application uses a runner that is attached to it, so each runner a run here
// uses is a copy attached to the run's application, in a folder of its own (`copy`); a runner of a
// test in which no run uses it stays attached to none, as an entry written before is (`runner`).
// What that attachment decides is `attached`'s.
// The adb guard (since 0.12.194; `contracts/linear-steps.md`, "The adb guard"): (10) runs the external
// step itself, on that same instance, over an adb server whose reads the test gives; (11) runs it on
// that instance as a bound handset whose link is down.

use super::super::gate_372k2::{SlotTask, at, slot_sources};
use super::super::gate_398_rd1b::{bound, resolved_handset};
use super::super::gate_external_adb::{
    DaemonLines, ServerRead, Servers, installed_adb_guard, server,
};
use super::super::instance_workers::{admit_ladder_run, wait_until};
use super::*;
use crate::codes::HostCode;
use crate::failure_identity::{FailureIdentity, IdentityFrame, IdentityPackage};
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::external_adb::adb_guard_path;
use actingcommand_contract::outcome::{CauseRelation, Code, FileState};
use actingcommand_contract::{DeviceLinkState, InstanceChange, RunnerPausedTask};
use actingcommand_execution_kernel::{
    DeviceLinkWatchEvent, ExecutionKernelCode, ExternalRunnerDevice,
};
use actingcommand_policy::PolicyEvaluation;
use actingcommand_runtime_config::EXTERNAL_RUNNERS;
use actingcommand_scheduler::ClaimKind;

// External runners R3: what a runner's attachment decides before a dispatch.
mod dispatch;

/// The hash of the applied file.
const CHANGED: &str = "sha256:5555555555555555555555555555555555555555555555555555555555555555";
/// The candidate a dry run names.
const PART: &str = "actingd.config.json.new-1.part";
/// The runners of these tests; the package below names `ONE`, both shared with
/// `gate_486_asleep::external_runner`.
pub(in crate::tests) const ONE: &str = "neutral_one";
const TWO: &str = "neutral_two";
const THREE: &str = "neutral_three";
/// The made-up serial of (11)'s handset, distinct from the other test modules'.
const HANDSET_SERIAL: &str = "TESTSERIAL0517";
/// The code a run ends with whose package names a runner the configuration does not.
const RUNNER_UNKNOWN: &str = SharedCode::ExternalRunnerUnknown.as_str();
/// How long (4) sees that a run that waits for the change goes no further: a real wait, many times
/// what the run takes from there to its device's open when nothing holds it.
const HELD_BACK: Duration = Duration::from_secs(1);

/// A runner whose program is a new file `program` of the folder `programs`, reaching the device by
/// `access`.
fn runner(programs: &TempDir, program: &str, access: &str) -> Value {
    let path = programs.path().join(program);
    fs::write(&path, b"no program").expect("the program's file");
    json!({"program": path, "max_ms": 1000, "device_access": access})
}

/// The name of the program of a [`copy`], in its folder.
const COPY_PROGRAM: &str = "runner.bin";

/// A copy of a runner's program in the folder `folder` of `programs`, made here, attached to the
/// application `alias` and reaching the device by `access`.
fn copy(programs: &TempDir, folder: &str, alias: &str, access: &str) -> Value {
    let home = programs.path().join(folder);
    fs::create_dir_all(&home).expect("the copy's folder");
    let program = home.join(COPY_PROGRAM);
    fs::write(&program, b"no program").expect("the program's file");
    json!({
        "home": home,
        "instance": alias,
        "program": program,
        "max_ms": 1000,
        "device_access": access
    })
}

/// `manifest` with the section `section` and its subsystem row, on when it names a runner.
fn with_runners(mut manifest: RuntimeConfigManifest, section: &Value) -> RuntimeConfigManifest {
    manifest.parameters.push(ConfigParameter {
        key: EXTERNAL_RUNNERS.to_owned(),
        value: FactScalar::String(section.to_string()),
        source: ConfigParameterSource::Explicit,
        settable: false,
    });
    let runners = section.as_object().map_or(0, serde_json::Map::len);
    manifest.subsystems.push(ConfigSubsystem {
        name: EXTERNAL_RUNNERS.to_owned(),
        enabled: runners > 0,
        outcome: Outcome::relayed("config_subsystem_configured"),
    });
    manifest
}

/// The manifest of A and B with the section `section`, or without it.
fn manifest_of(ids: [InstanceId; 3], section: Option<&Value>) -> RuntimeConfigManifest {
    let in_use = manifest(&ids[..2]);
    match section {
        Some(section) => with_runners(in_use, section),
        None => in_use,
    }
}

/// `external_runners.<runner>` for each of `runners`.
fn members(runners: &[&str]) -> Vec<String> {
    runners
        .iter()
        .map(|runner| format!("{EXTERNAL_RUNNERS}.{runner}"))
        .collect()
}

/// A reader of the configuration that answers a dry run and an apply alike with the file it was
/// last given, a change of the external runners alone, and notes the hashes it adopted.
struct RunnersReader {
    state_root: PathBuf,
    file: Mutex<(RuntimeConfigManifest, Vec<String>)>,
    adopted: Mutex<Vec<String>>,
}

impl RunnersReader {
    /// From now on the file whose manifest is `manifest` and whose runners `changed` differ.
    fn answer(&self, manifest: RuntimeConfigManifest, changed: &[&str]) {
        *self.file.lock().expect("the file") = (manifest, members(changed));
    }

    fn configuration(&self) -> AppliedConfiguration {
        let (manifest, changed_members) = self.file.lock().expect("the file").clone();
        AppliedConfiguration {
            candidate: ReassembledCandidate {
                config_sha256: CHANGED.to_owned(),
                kind: InstanceChangeKind::ExternalRunners,
                instance: None,
                changed_members,
                manifest: manifest.clone(),
                discovery_bound: BTreeSet::new(),
                added_binding: None,
            },
            host: RuntimeHostConfig::new(self.state_root.as_path(), SALT)
                .with_config_selection(selection(CHANGED))
                .with_config_manifest(manifest),
            added: None,
            application_id: None,
        }
    }
}

impl InstanceReassembler for RunnersReader {
    fn reassemble_candidate(
        &self,
        _part: &str,
        _config_sha256: &str,
    ) -> Result<ReassembledCandidate, InstanceChangeRefusal> {
        Ok(self.configuration().candidate)
    }

    fn reassemble_configuration(
        &self,
        _config_sha256: &str,
        _discovered: &[DiscoveredPlace],
    ) -> Result<AppliedConfiguration, InstanceChangeRefusal> {
        Ok(self.configuration())
    }

    fn adopt(&self, config_sha256: &str) -> bool {
        self.adopted
            .lock()
            .expect("the adoptions")
            .push(config_sha256.to_owned());
        true
    }
}

/// One host of these tests with its reader.
struct RunnersBench {
    host: RuntimeHost,
    reader: Arc<RunnersReader>,
}

/// A start of `root` running the file of A and B with the section `section`.
fn start_runners(
    root: &TempDir,
    ids: [InstanceId; 3],
    states: &[Arc<FakeState>; 3],
    section: Option<&Value>,
) -> RunnersBench {
    start_file(
        root,
        provider(ids, states, false),
        file_settings(config(root), root.path(), ids, false),
        manifest_of(ids, section),
    )
}

/// A start of `root` over `provider` with `settings`, running the file whose manifest is `in_use`,
/// with its reader and a backend table.
fn start_file(
    root: &TempDir,
    provider: FakeProvider,
    settings: RuntimeHostConfig,
    in_use: RuntimeConfigManifest,
) -> RunnersBench {
    let provider = Arc::new(provider);
    let reader = Arc::new(RunnersReader {
        state_root: root.path().to_path_buf(),
        file: Mutex::new((in_use.clone(), Vec::new())),
        adopted: Mutex::new(Vec::new()),
    });
    let offered: Arc<dyn InstanceRegistry> = Arc::new(Table {
        provider: Arc::clone(&provider),
        registered: Mutex::new(Vec::new()),
        report: None,
    });
    let provider: Arc<dyn ExecutionBackendProvider> = provider;
    // Since 0.12.194 a run of a package with an external step starts only with the adb guard there.
    let settings = settings
        .with_adb_guard_root(installed_adb_guard(root.path()))
        .with_config_manifest(in_use)
        .with_instance_reassembler(Arc::clone(&reader) as Arc<dyn InstanceReassembler>);
    let host = RuntimeHost::start_with_provider(settings, move |startup| {
        startup.offer_instance_registry(offered);
        Ok(provider)
    })
    .expect("the host starts");
    RunnersBench { host, reader }
}

/// A start of `root` running the applied file with the section `section`, as a restart after the
/// apply.
fn restart_runners(
    root: &TempDir,
    ids: [InstanceId; 3],
    states: &[Arc<FakeState>; 3],
    section: Option<&Value>,
) -> RuntimeHost {
    RuntimeHost::start(
        file_settings(config(root), root.path(), ids, false)
            .with_config_manifest(manifest_of(ids, section))
            .with_config_selection(selection(CHANGED)),
        Arc::new(provider(ids, states, false)),
    )
    .expect("the restart of the applied file")
}

/// The completed answer of a change of the runners `changed`: a dry run or not, the file's hash.
#[track_caller]
fn assert_changed(receipt: &RuntimeReceipt, changed: &[&str], dry_run: bool) {
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    assert_eq!(receipt.terminal().is_some(), !dry_run, "command.validated");
    assert_eq!(
        receipt.result(),
        Some(&RuntimeResult::InstanceChangeApplied {
            change: actingcommand_contract::InstanceChange {
                dry_run,
                config_sha256: CHANGED.to_owned(),
                kind: InstanceChangeKind::ExternalRunners,
                instance_alias: None,
                instance_id: None,
                changed_members: members(changed),
                paused_tasks: Vec::new(),
                device: None,
            },
        })
    );
}

/// [`assert_refused_in_use_of`] ONE.
#[track_caller]
fn assert_refused_in_use(bench: &RunnersBench, alias: &str, label: &str) {
    assert_refused_in_use_of(bench, alias, ONE, label);
}

/// The apply of the file the reader was last given, which removes or replaces the runner of the entry
/// `runner`, while `alias` uses it: Denied `external_runner_in_use` naming `alias` (`aliases`) and that
/// runner (`keys`), the request recorded as its command, `command.received` and `command.rejected`
/// alone, and the summary, the Runtime's facts, the runners in effect and what the reader adopted as
/// they were. Answers the refusal.
#[track_caller]
fn assert_refused_in_use_of(
    bench: &RunnersBench,
    alias: &str,
    runner: &str,
    label: &str,
) -> Outcome {
    let host = &bench.host;
    let adopted = || bench.reader.adopted.lock().expect("the reader").clone();
    let before = summary(host);
    let facts = host.runtime_fact_snapshot().expect("the facts").records;
    let runners = host.external_runners_for_test().expect("the runners");
    let taken = adopted();
    let (receipt, outcome, request_id) = apply(host, CHANGED, None);
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Denied,
        "{label}: {receipt:?}"
    );
    let refused = outcome.expect("the refusal's outcome");
    assert_eq!(list(&refused, "aliases"), [alias], "{label}");
    assert_eq!(list(&refused, "keys"), members(&[runner]), "{label}");
    assert_eq!(
        problem(Some(refused.clone())),
        InstanceChangeProblem::ExternalRunnerInUse.as_str(),
        "{label}"
    );
    assert_refusal_records_alone(host, request_id, label);
    assert_eq!(summary(host), before, "{label}: nothing changes");
    assert_eq!(
        host.runtime_fact_snapshot().expect("the facts").records,
        facts,
        "{label}: no fact changes"
    );
    assert_eq!(
        host.external_runners_for_test().expect("the runners"),
        runners,
        "{label}: the runners in effect stay"
    );
    assert_eq!(adopted(), taken, "{label}: nothing adopted");
    refused
}

/// The strings of the list `key` of `outcome`.
fn list(outcome: &Outcome, key: &str) -> Vec<String> {
    outcome
        .value(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

/// The identifiers of the runners in effect.
fn runners_in_effect(host: &RuntimeHost) -> Vec<String> {
    host.external_runners_for_test()
        .expect("the runners in effect")
        .runners()
        .iter()
        .map(|runner| runner.id.clone())
        .collect()
}

/// `state` shows frames of 2 by 1 pixels, the first red, whatever is sent to it: the package's page
/// `home`, for ever.
fn stays_at_home(state: &FakeState) {
    state.physical_task_geometry.store(true, Ordering::Release);
    *state
        .physical_task_extent
        .lock()
        .expect("fake physical task extent") = Some((2, 1));
}

/// The path of a `linear_steps` package of two steps: `open` taps from `home` (a red first pixel)
/// into `list` (a white one), and `run` runs the external runner `ONE` from `list` to `done`.
pub(in crate::tests) fn external_package(root: &TempDir) -> String {
    let after = |page: &str| json!({"page_id": page, "timeout_ms": 200});
    let colour = |id: &str, expected: [u8; 3]| {
        json!({"type": "color", "id": id,
               "region": {"x": 0, "y": 0, "width": 1, "height": 1}, "expected": expected})
    };
    let size = json!({"width": 2, "height": 1});
    let pages = ["home", "list", "done"].map(|page| {
        json!({"id": format!("neutral/{page}"), "required": [format!("page/{page}")],
               "optional": [], "forbidden": []})
    });
    let entries = [
        (
            "control.json",
            json!({
                "schema_version": "Lab-1y.control.v2",
                "package_id": "neutral.e1.external",
                "execution_mode": "linear_steps",
                "game": "neutral",
                "server": "test",
                "resolution": size,
                "entry_task_id": "task",
                "capture_interval_ms": 50,
                "step_timeout_ms": 600,
                "timeout_ms": 8000,
                "max_steps": 2
            }),
        ),
        (
            "resources/manifest.json",
            json!({"schema_version": "0.3", "entry_task_id": "task"}),
        ),
        (
            "resources/operations/task/task.json",
            json!({
                "schema_version": "0.9",
                "task_id": "task",
                "game": "neutral",
                "server_scope": ["test"],
                "coordinate_space": size,
                "entry_page": "home",
                "target_page": "done",
                "max_steps": 2,
                "operations": [
                    {"id": "open", "from": "home", "to": "list",
                     "click": {"kind": "point", "x": 1, "y": 0},
                     "unguarded_trusted_coordinate": true,
                     "expect_after": after("list")},
                    {"id": "run", "from": "list", "to": "done",
                     "external": {"runner": ONE, "args": ["once"], "max_ms": 1000},
                     "expect_after": after("done")}
                ]
            }),
        ),
        (
            "resources/recognition/neutral.test.pack.json",
            json!({
                "schema_version": "0.7",
                "game": "neutral",
                "server": "test",
                "coordinate_space": size,
                "defaults": {"color_max_distance": 0.0},
                "targets": [
                    colour("page/home", [255, 0, 0]),
                    colour("page/list", [255, 255, 255]),
                    colour("page/done", [0, 0, 255])
                ]
            }),
        ),
        (
            "resources/recognition/neutral.test.pages.json",
            json!({
                "schema_version": "0.3",
                "pages": pages
            }),
        ),
    ];
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, content) in entries {
        zip.start_file(path, options).expect("zip entry");
        zip.write_all(&serde_json::to_vec(&content).expect("package JSON"))
            .expect("zip content");
    }
    let package = root.path().join("neutral-external.zip");
    fs::write(&package, zip.finish().expect("finish zip").into_inner()).expect("the package");
    package.display().to_string()
}

/// A direct run of `package` on `alias`.
fn run_request(alias: &str, package: String) -> RuntimeRequest {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    runtime_request(
        &ids,
        RuntimeOperation::run_contained_task(
            alias,
            ids.mint_holder_id().expect("holder"),
            ContainedTaskRequest::new(package).expect("task request"),
        ),
    )
}

/// `state`'s next open told on the first channel and held until the second is sent to.
fn hold_next_open(state: &FakeState) -> (mpsc::Receiver<()>, mpsc::Sender<()>) {
    let (entered, opening) = mpsc::channel();
    let (release, released) = mpsc::channel();
    *state.open_hold.lock().expect("fake open hold") = Some((entered, released));
    (opening, release)
}

/// The file of the policy fixture's one instance, its ladder off, with the section `section`.
fn policy_file(id: InstanceId, section: &Value) -> RuntimeConfigManifest {
    let mut without = manifest(&[id]);
    for row in &mut without.parameters {
        if row.key == instance_key(&id_text(id), STUCK_RECOVERY) {
            row.value = FactScalar::Boolean(false);
            row.source = ConfigParameterSource::Explicit;
        }
    }
    with_runners(without, section)
}

/// One change of the runners: the file's section, the runners that differ and those in effect after.
type Step<'a> = (Option<Value>, &'a [&'a str], &'a [&'a str]);

// (1) While A's direct run, whose package names no runner, is held at its device's open, the first
// runner is added, it is replaced, a second is added, the first is removed, and the last is removed:
// each apply completes, naming the runners that differ, with `command.validated` as its terminal,
// and the runners in effect are the file's. After each, everything of the host but its configuration
// facts and its settings' version is as it was: no pause, global or of an instance, is held, and no
// pause was recorded. A's run then ends a success.
#[test]
fn e1_1_runners_change_while_an_instance_runs_and_nothing_is_paused() {
    let root = TempDir::new().expect("tempdir");
    let programs = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = [(); 3].map(|()| Arc::new(FakeState::default()));
    let package = direct_run_package(&root, &states[0]);
    let bench = start_runners(&root, ids, &states, None);
    let host = &bench.host;
    let one = runner(&programs, "one.bin", "lent");
    let replaced = runner(&programs, "one-again.bin", "proxy");
    let two = runner(&programs, "two.bin", "lent");
    let (opening, release) = hold_next_open(&states[0]);
    let run = run_request(A, package);
    let ran = thread::scope(|scope| {
        let let_go = release;
        let running = scope.spawn(|| {
            host.process_request_for_test(&run, ConnectionId::new(5181).expect("connection"))
                .expect("A's run")
        });
        opening
            .recv_timeout(GATE_WAIT)
            .expect("A's run is opening its device");
        let before = summary(host);
        let pauses = fact_records(host, PAUSES);
        assert_eq!(before.global_pause, None);
        assert!(before.instance_pauses.is_empty(), "{before:?}");
        let steps: [Step<'_>; 5] = [
            (Some(json!({ONE: one})), &[ONE], &[ONE]),
            (Some(json!({ONE: replaced})), &[ONE], &[ONE]),
            (Some(json!({ONE: replaced, TWO: two})), &[TWO], &[ONE, TWO]),
            (Some(json!({TWO: two})), &[ONE], &[TWO]),
            (None, &[TWO], &[]),
        ];
        for (section, changed, in_effect) in steps {
            bench
                .reader
                .answer(manifest_of(ids, section.as_ref()), changed);
            let (applied, _, _) = apply(host, CHANGED, None);
            assert_changed(&applied, changed, false);
            assert_eq!(runners_in_effect(host), in_effect, "{section:?}");
            let mut after = summary(host);
            after.config_facts = before.config_facts.clone();
            after.config_version = before.config_version;
            assert_eq!(after, before, "{section:?}: nothing else changes");
        }
        assert_eq!(fact_records(host, PAUSES), pauses, "no pause is recorded");
        assert_eq!(
            *bench.reader.adopted.lock().expect("the reader"),
            [CHANGED; 5]
        );
        let_go.send(()).expect("let A's open go on");
        running.join().expect("A's run thread")
    });
    assert_eq!(ran.state(), RuntimeReceiptState::Completed, "{ran:?}");
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// (2) While B's direct run, whose package names the runner ONE, is held at its device's open: ONE
// removed and ONE replaced are each Denied `external_runner_in_use` naming B (`aliases`) and ONE
// (`keys`), the request recorded as its command, `command.received` and `command.rejected` alone,
// the summary, the Runtime's facts and the runners in effect as they were and nothing adopted; a dry
// run of either is answered as a change (only an apply judges a use). TWO replaced and THREE added,
// ONE left as it is, is made meanwhile, and so is ONE with a member written out at its default (the
// file differs in ONE, the entry a run reads does not: nothing is replaced). External runners E3: and
// so is ONE with a label and a description, which no run reads, while its program replaced under the
// same label is refused as before. Once B's run ended (at its first step: nothing was started), ONE is
// removed.
#[test]
fn e1_2_a_runner_a_registered_run_names_is_refused_and_any_other_is_changed() {
    let root = TempDir::new().expect("tempdir");
    let programs = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = [(); 3].map(|()| Arc::new(FakeState::default()));
    stays_at_home(&states[1]);
    let package = external_package(&root);
    let one = copy(&programs, "one", B, "lent");
    let one_again = copy(&programs, "one-again", B, "lent");
    let two = runner(&programs, "two.bin", "lent");
    let two_again = runner(&programs, "two-again.bin", "lent");
    let three = runner(&programs, "three.bin", "lent");
    let in_use = json!({ONE: one, TWO: two});
    let bench = start_runners(&root, ids, &states, Some(&in_use));
    let host = &bench.host;
    let (opening, release) = hold_next_open(&states[1]);
    let run = run_request(B, package);
    let ran = thread::scope(|scope| {
        let let_go = release;
        let running = scope.spawn(|| {
            host.process_request_for_test(&run, ConnectionId::new(5182).expect("connection"))
                .expect("B's run")
        });
        opening
            .recv_timeout(GATE_WAIT)
            .expect("B's run is opening its device");
        for (label, section) in [
            ("ONE removed", json!({TWO: two})),
            ("ONE replaced", json!({ONE: one_again, TWO: two})),
        ] {
            bench
                .reader
                .answer(manifest_of(ids, Some(&section)), &[ONE]);
            let (checked, _, _) = ask(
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
            );
            assert_changed(&checked, &[ONE], true);
            assert_refused_in_use(&bench, B, label);
        }

        let others = json!({ONE: one, THREE: three, TWO: two_again});
        bench
            .reader
            .answer(manifest_of(ids, Some(&others)), &[THREE, TWO]);
        let (applied, _, _) = apply(host, CHANGED, None);
        assert_changed(&applied, &[THREE, TWO], false);
        assert_eq!(runners_in_effect(host), [ONE, THREE, TWO]);

        let runners = host.external_runners_for_test().expect("the runners");
        let mut written_out = one.clone();
        written_out["handshake_ms"] = json!(30_000);
        let same = json!({ONE: written_out, THREE: three, TWO: two_again});
        bench.reader.answer(manifest_of(ids, Some(&same)), &[ONE]);
        let (applied, _, _) = apply(host, CHANGED, None);
        assert_changed(&applied, &[ONE], false);
        assert_eq!(
            host.external_runners_for_test().expect("the runners"),
            runners,
            "a default written out is the same runner"
        );

        // What a person is shown alone: no run reads it, so B's run keeps nobody from changing it.
        let mut shown = one.clone();
        shown["label"] = json!("Neutral one");
        shown["describe"] = json!({"file": one["program"], "name": "/name", "version": "/version"});
        let labelled = json!({ONE: shown, THREE: three, TWO: two_again});
        bench
            .reader
            .answer(manifest_of(ids, Some(&labelled)), &[ONE]);
        let (applied, _, _) = apply(host, CHANGED, None);
        assert_changed(&applied, &[ONE], false);
        let in_effect = host.external_runners_for_test().expect("the runners");
        let one_now = in_effect.get(ONE).expect("ONE stays registered");
        assert_eq!(one_now.label.as_deref(), Some("Neutral one"));
        assert!(one_now.describe.is_some(), "{one_now:?}");
        // The program replaced beside it is a replacement still.
        let mut replaced = one_again.clone();
        replaced["label"] = json!("Neutral one");
        let section = json!({ONE: replaced, THREE: three, TWO: two_again});
        bench
            .reader
            .answer(manifest_of(ids, Some(&section)), &[ONE]);
        assert_refused_in_use(&bench, B, "ONE replaced, its label kept");
        let_go.send(()).expect("let B's open go on");
        running.join().expect("B's run thread")
    });
    assert_eq!(ran.state(), RuntimeReceiptState::Failed, "{ran:?}");
    assert_ne!(
        ran.outcome().code().as_str(),
        RUNNER_UNKNOWN,
        "its runner stayed: {ran:?}"
    );

    let without_one = json!({THREE: three, TWO: two_again});
    bench
        .reader
        .answer(manifest_of(ids, Some(&without_one)), &[ONE]);
    let (applied, _, _) = apply(host, CHANGED, None);
    assert_changed(&applied, &[ONE], false);
    assert_eq!(runners_in_effect(host), [THREE, TWO]);
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// (3) The apply stopped after each of its steps from its first record on (each of the three
// configuration facts, all of them, the configuration in effect, the reader's adoption): the
// Runtime halts, and a start of the same root with the applied file leaves the summary a restart
// after the completed apply leaves, which is the one that apply left.
#[test]
fn e1_3_an_apply_stopped_after_any_step_restarts_to_the_completed_applys_state() {
    let programs = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let in_use = json!({ONE: runner(&programs, "one.bin", "lent")});
    let applied = json!({
        ONE: runner(&programs, "one-again.bin", "lent"),
        TWO: runner(&programs, "two.bin", "lent"),
    });
    let changes = |bench: &RunnersBench| {
        bench
            .reader
            .answer(manifest_of(ids, Some(&applied)), &[ONE, TWO]);
        apply(&bench.host, CHANGED, None).0
    };
    let reference = {
        let root = TempDir::new().expect("tempdir");
        let states = [(); 3].map(|()| Arc::new(FakeState::default()));
        let bench = start_runners(&root, ids, &states, Some(&in_use));
        assert_changed(&changes(&bench), &[ONE, TWO], false);
        let left = summary(&bench.host).without_pause_revisions();
        bench.host.close().expect("close the host");
        let restarted = restart_runners(&root, ids, &states, Some(&applied));
        let again = summary(&restarted).without_pause_revisions();
        restarted.close().expect("close the restarted host");
        assert_eq!(again, left, "a restart leaves what the apply left");
        again
    };
    for step in [
        ApplyStep::Recorded(1),
        ApplyStep::Recorded(2),
        ApplyStep::Recorded(3),
        ApplyStep::Configured,
        ApplyStep::InEffect,
        ApplyStep::Adopted,
    ] {
        let root = TempDir::new().expect("tempdir");
        let states = [(); 3].map(|()| Arc::new(FakeState::default()));
        let bench = start_runners(&root, ids, &states, Some(&in_use));
        bench
            .host
            .stop_apply_after_for_test(Some(step))
            .expect("arm the stop");
        let receipt = changes(&bench);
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
        let restarted = restart_runners(&root, ids, &states, Some(&applied));
        let again = summary(&restarted).without_pause_revisions();
        assert!(restarted.fatal_error().expect("runtime health").is_none());
        restarted.close().expect("close the restarted host");
        assert_eq!(again, reference, "{step:?}");
    }
}

// (4) B's direct run, whose package names the runner ONE, is registered after the change that
// removes ONE looked at the runs and before it is made. The change holds the gate a run notes its
// runners under from that look on, and the run waits for it: its package prepared, it notes no
// runner and does not come to open its device while the change stands there. A run that did not wait
// would note ONE at once, find it in the section still in effect at both of its questions and be
// held at its open. Let go on, the apply completes, and the run, which reads its first runner only
// then, ends `external_runner_unknown`, its device neither opened nor captured nor sent anything.
#[test]
fn e1_4_a_run_registered_between_the_look_and_the_change_reads_the_new_section_alone() {
    let root = TempDir::new().expect("tempdir");
    let programs = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = [(); 3].map(|()| Arc::new(FakeState::default()));
    stays_at_home(&states[1]);
    let package = external_package(&root);
    let in_use = json!({ONE: copy(&programs, "one", B, "lent")});
    let bench = start_runners(&root, ids, &states, Some(&in_use));
    let host = &bench.host;
    bench
        .reader
        .answer(manifest_of(ids, Some(&json!({}))), &[ONE]);
    let reached = |state: &FakeState| {
        [
            state.open_count.load(Ordering::Acquire),
            state.capture_count.load(Ordering::Acquire),
            state.input_count.load(Ordering::Acquire),
        ]
    };
    let before = reached(&states[1]);
    let (opening, release) = hold_next_open(&states[1]);
    let (looked, look) = mpsc::channel();
    let (go_on, going_on) = mpsc::channel();
    host.run_after_runner_look_for_test(Box::new(move || {
        looked.send(()).expect("the test waits for the look");
        going_on
            .recv_timeout(GATE_WAIT)
            .expect("the test lets the change go on");
    }))
    .expect("arm the hook");
    let run = run_request(B, package);
    let (ran, applied) = thread::scope(|scope| {
        let (let_open, let_change) = (release, go_on);
        let applying = scope.spawn(|| apply(host, CHANGED, None).0);
        look.recv_timeout(GATE_WAIT)
            .expect("the change looked at the runs");
        let running = scope.spawn(|| {
            host.process_request_for_test(&run, ConnectionId::new(5184).expect("connection"))
                .expect("B's run")
        });
        // B's run is right before its note: nothing but the gate is between the two.
        wait_until("B's run prepared its package", || {
            host.runner_note_of_run_for_test(B, ONE)
                .expect("the run table")
                .0
        });
        assert!(
            opening.recv_timeout(HELD_BACK).is_err(),
            "B's run opens its device while the change stands between its look and itself"
        );
        assert_eq!(
            host.runner_note_of_run_for_test(B, ONE)
                .expect("the run table"),
            (true, false),
            "B's run is there, its package prepared, and has noted no runner"
        );
        assert!(
            !host.runner_change_gate_free_for_test().expect("the gate"),
            "a run cannot note its runners between the look and the change"
        );
        let_open.send(()).expect("no open of B is held from now on");
        let_change.send(()).expect("let the change go on");
        (
            running.join().expect("B's run thread"),
            applying.join().expect("the apply's thread"),
        )
    });
    assert_changed(&applied, &[ONE], false);
    assert_eq!(ran.state(), RuntimeReceiptState::Failed, "{ran:?}");
    assert_eq!(ran.outcome().code().as_str(), RUNNER_UNKNOWN, "{ran:?}");
    assert_eq!(reached(&states[1]), before, "B's device is not reached");
    assert!(
        host.runner_change_gate_free_for_test().expect("the gate"),
        "the gate is let go"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// (5) A change of the external runners frees their own two rows and nothing else: a candidate the
// reader names as such whose `bind_port` differs too is `checks_disagree` naming `bind_port` alone,
// and one with a further subsystem is `subsystems_changed` naming that one alone, in a dry run and
// an apply alike; nothing changes.
#[test]
fn e1_5_a_change_of_the_runners_frees_their_own_rows_alone() {
    let root = TempDir::new().expect("tempdir");
    let programs = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = [(); 3].map(|()| Arc::new(FakeState::default()));
    let bench = start_runners(&root, ids, &states, None);
    let host = &bench.host;
    let section = json!({ONE: runner(&programs, "one.bin", "lent")});
    let mut other_row = manifest_of(ids, Some(&section));
    for row in &mut other_row.parameters {
        if row.key == "bind_port" {
            row.value = FactScalar::Integer(1);
            row.source = ConfigParameterSource::Explicit;
        }
    }
    let mut other_subsystem = manifest_of(ids, Some(&section));
    other_subsystem.subsystems.push(ConfigSubsystem {
        name: "recognition_packages".to_owned(),
        enabled: true,
        outcome: Outcome::relayed("config_subsystem_configured"),
    });
    for (manifest, expected, named) in [
        (
            other_row,
            InstanceChangeProblem::ChecksDisagree,
            "bind_port",
        ),
        (
            other_subsystem,
            InstanceChangeProblem::SubsystemsChanged,
            "recognition_packages",
        ),
    ] {
        bench.reader.answer(manifest, &[ONE]);
        let before = summary(host);
        for dry_run in [true, false] {
            let (receipt, outcome, _) = ask(
                host,
                RuntimeOperation::ApplyInstanceChange {
                    config_sha256: CHANGED.to_owned(),
                    part: dry_run.then(|| PART.to_owned()),
                    dry_run,
                    with_paused_tasks: false,
                    with_device: false,
                    expected_binding: None,
                    expected_group_binding: None,
                },
            );
            assert_eq!(receipt.state(), RuntimeReceiptState::Denied, "{receipt:?}");
            let refused = outcome.expect("the refusal's outcome");
            assert_eq!(list(&refused, "keys"), [named], "{dry_run}");
            assert_eq!(problem(Some(refused)), expected.as_str(), "{dry_run}");
        }
        assert_eq!(summary(host), before, "{named}: nothing changes");
    }
    assert!(runners_in_effect(host).is_empty());
    assert!(bench.reader.adopted.lock().expect("the reader").is_empty());
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// (6) B's direct run, whose package names the runner ONE, is prepared and waits in B's queue behind
// another claim that holds B, no device of it opened: ONE removed and ONE replaced are each refused
// as (2) says. The claim let go, the run gets its turn and its runner is the one it named.
#[test]
fn e1_6_a_prepared_run_that_waits_for_its_turn_uses_its_runner() {
    let root = TempDir::new().expect("tempdir");
    let programs = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = [(); 3].map(|()| Arc::new(FakeState::default()));
    stays_at_home(&states[1]);
    let package = external_package(&root);
    let in_use = json!({ONE: copy(&programs, "one", B, "lent")});
    let one_again = copy(&programs, "one-again", B, "lent");
    let bench = start_runners(&root, ids, &states, Some(&in_use));
    let host = &bench.host;
    let claim = host
        .request_host_claim_for_test(B, ClaimKind::DirectTaskRun)
        .expect("a claim of B");
    let token = claim.granted.clone().expect("B is free");
    let opened = states[1].open_count.load(Ordering::Acquire);
    let run = run_request(B, package);
    let ran = thread::scope(|scope| {
        let running = scope.spawn(|| {
            host.process_request_for_test(&run, ConnectionId::new(5186).expect("connection"))
                .expect("B's run")
        });
        wait_until("B's run in B's queue", || {
            host.instance_claims_for_test(B).expect("B's claims")
                == (
                    Some(ClaimKind::DirectTaskRun),
                    vec![ClaimKind::DirectTaskRun],
                )
        });
        for (label, section) in [
            ("ONE removed", json!({})),
            ("ONE replaced", json!({ONE: one_again})),
        ] {
            bench
                .reader
                .answer(manifest_of(ids, Some(&section)), &[ONE]);
            assert_refused_in_use(&bench, B, label);
        }
        assert_eq!(
            states[1].open_count.load(Ordering::Acquire),
            opened,
            "B's run still waits"
        );
        host.release_host_claim_for_test(&claim, &token)
            .expect("let B go");
        running.join().expect("B's run thread")
    });
    assert_eq!(ran.state(), RuntimeReceiptState::Failed, "{ran:?}");
    assert_ne!(
        ran.outcome().code().as_str(),
        RUNNER_UNKNOWN,
        "its runner stayed: {ran:?}"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// (7) A run the policy dispatched, whose package names the runner ONE, is held at its device's open,
// on a host of the policy fixture's one instance (its ladder off, so the run's failed end is all
// there is of it): ONE removed and ONE replaced are each refused as (2) says, naming that instance.
// The run notes its runners at a place of its own (`HostShared::run_scheduled_contained_task`), not
// where a direct run does. It then ends at its first step, its runner the one it named.
#[test]
fn e1_7_a_run_the_policy_dispatched_uses_its_runner() {
    let root = TempDir::new().expect("tempdir");
    let programs = TempDir::new().expect("tempdir");
    let id = instance_id();
    let state = Arc::new(FakeState::default());
    stays_at_home(&state);
    let package = external_package(&root);
    let file = |section: &Value| policy_file(id, section);
    let one = copy(&programs, "one", POLICY_INSTANCE_ALIAS, "lent");
    let one_again = copy(&programs, "one-again", POLICY_INSTANCE_ALIAS, "lent");
    let bench = start_file(
        &root,
        FakeProvider::one(POLICY_INSTANCE_ALIAS, id, Arc::clone(&state)),
        config(&root).with_config_selection(selection(IN_USE)),
        file(&json!({ONE: one})),
    );
    let host = &bench.host;
    let request = ContainedTaskRequest::new(package).expect("task request");
    let context = admit_ladder_run(host, &request);
    let (opening, release) = hold_next_open(&state);
    let ended = thread::scope(|scope| {
        let let_go = release;
        let running = scope.spawn(|| {
            host.run_scheduled_contained_task(&context, &request)
                .map(|receipt| receipt.state())
                .map_err(|error| error.code())
        });
        opening
            .recv_timeout(GATE_WAIT)
            .expect("the policy's run is opening its device");
        for (label, section) in [
            ("ONE removed", json!({})),
            ("ONE replaced", json!({ONE: one_again})),
        ] {
            bench.reader.answer(file(&section), &[ONE]);
            assert_refused_in_use(&bench, POLICY_INSTANCE_ALIAS, label);
        }
        let_go.send(()).expect("let the run's open go on");
        running.join().expect("the run's thread")
    });
    let code = ended.expect_err("the run ends at its first step");
    assert_ne!(code, RUNNER_UNKNOWN, "its runner stayed");
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// (10) A run the policy dispatched whose external step fails by the machine's adb server holds its
// task at that first failure: settled class severe, `paused_task` with no rerun, and told in the
// daemon's log as every pause is. Either the server is another process once the step ended (the
// runner's program is a file of a few bytes, so its start fails and nothing runs):
// `external_adb_server_changed`, naming the process it was and the one there now. Or it is not found
// right before the program would start: `external_run_spawn_failed` at the stage `adb_server`, with
// one `external_adb_server_unknown` in the daemon's log at the Runtime's start and one at the step.
// So is a run that no adb guard is ready for, another file in the guard's place since the start:
// `external_run_spawn_failed` at the stage `adb_guard`, itself one line of the daemon's log.
#[test]
fn a_run_that_fails_by_the_adb_server_holds_its_task_at_once() {
    /// The reads of the server (the start's, the step's before its program and after it), whether
    /// another file takes the guard's place once the host started, the failure they give the run,
    /// and how many lines of the daemon's log say the server changed and that it is not known.
    struct Case {
        name: &'static str,
        reads: Vec<ServerRead>,
        guard_replaced: bool,
        code: Code,
        values: [(&'static str, Value); 2],
        changed: usize,
        unknown: usize,
    }
    let was = Ok(server(7, 1));
    let cases = [
        Case {
            name: "changed",
            reads: vec![was, was, Ok(server(8, 2))],
            guard_replaced: false,
            code: HostCode::ExternalAdbServerChanged.code(),
            values: [("replaced_pid", json!(7)), ("pid", json!(8))],
            changed: 1,
            unknown: 0,
        },
        Case {
            name: "not found",
            reads: vec![Ok(None), Ok(None)],
            guard_replaced: false,
            code: ExecutionKernelCode::ExternalRunSpawnFailed.code(),
            values: [
                ("external_run_stage", json!("adb_server")),
                ("external_runner", json!(ONE)),
            ],
            changed: 0,
            unknown: 2,
        },
        Case {
            name: "no guard",
            reads: vec![was],
            guard_replaced: true,
            code: ExecutionKernelCode::ExternalRunSpawnFailed.code(),
            values: [
                ("external_run_stage", json!("adb_guard")),
                ("state", json!("sha256_mismatch")),
            ],
            changed: 0,
            unknown: 0,
        },
    ];
    for Case {
        name: case,
        reads,
        guard_replaced,
        code,
        values,
        changed,
        unknown,
    } in cases
    {
        let root = TempDir::new().expect("tempdir");
        let programs = TempDir::new().expect("tempdir");
        let id = instance_id();
        let state = Arc::new(FakeState::default());
        stays_at_home(&state);
        // The tap of the package's first step reaches its second page.
        *state.pixel_script.lock().expect("pixel script") =
            Some(Arc::new(|_: usize, inputs: usize| match inputs {
                0 => Vec::<(usize, [u8; 3])>::new(),
                _ => vec![(0_usize, [255_u8, 255, 255])],
            }));
        *state.external_runner_device.lock().expect("the device") = Some(ExternalRunnerDevice {
            adb_path: programs.path().join("adb.exe").display().to_string(),
            address: "127.0.0.1:16384".to_owned(),
        });
        let package = external_package(&root);
        let log = Arc::new(DaemonLines::default());
        let bench = start_file(
            &root,
            FakeProvider::one(POLICY_INSTANCE_ALIAS, id, Arc::clone(&state)),
            config(&root)
                .with_config_selection(selection(IN_USE))
                .with_daemon_reporter(Arc::clone(&log) as Arc<dyn RuntimeDaemonReporter>)
                .with_adb_server_for_test(Arc::new(Servers::reads(reads)), 5037),
            policy_file(
                id,
                &json!({ONE: copy(&programs, "one", POLICY_INSTANCE_ALIAS, "lent")}),
            ),
        );
        let host = &bench.host;
        let request = ContainedTaskRequest::new(package).expect("task request");
        let context = admit_ladder_run(host, &request);
        if guard_replaced {
            let guard = adb_guard_path(&installed_adb_guard(root.path()));
            fs::write(guard, b"another").expect("another file in the guard's place");
        }
        let error = host
            .run_scheduled_contained_task(&context, &request)
            .expect_err("the run fails for its external step");
        assert_eq!(error.code(), code.as_str(), "{case}: {error:?}");
        assert!(!error.is_fatal(), "{case}: {error:?}");

        let failure = host
            .query_persisted_events_for_test(EventQuery {
                run_id: Some(context.run_id()),
                ..EventQuery::default()
            })
            .expect("the run's records")
            .iter()
            .find_map(|event| match event.payload() {
                EventPayload::Policy(PolicyPayload::ExecutionRecorded(payload)) => {
                    match payload.policy_result() {
                        PolicyExecutionOutcome::Failed { failure } => Some(failure.clone()),
                        _ => None,
                    }
                }
                _ => None,
            })
            .expect("the failed execution record");
        assert_eq!(failure.outcome.code().as_str(), code.as_str(), "{case}");
        for (key, value) in &values {
            assert_eq!(failure.outcome.value(key), Some(value), "{case}: {key}");
        }
        assert_eq!(failure.original_class, PolicyFailureClass::Severe, "{case}");
        assert_eq!(
            failure.disposition,
            PolicyFailureDisposition::PausedTask,
            "{case}"
        );
        assert_eq!(failure.retry_at_unix_ms, None, "{case}: no rerun");
        assert_eq!(log.count(HostCode::PolicyTaskPauseHeld), 1, "{case}");
        assert_eq!(
            log.count(HostCode::ExternalAdbServerChanged),
            changed,
            "{case}"
        );
        assert_eq!(
            log.count(HostCode::ExternalAdbServerUnknown),
            unknown,
            "{case}"
        );
        assert_eq!(
            log.count(ExecutionKernelCode::ExternalRunSpawnFailed),
            usize::from(guard_replaced),
            "{case}"
        );
        assert!(host.fatal_error().expect("runtime health").is_none());
        bench.host.close().expect("close the host");
    }
}

// (11) A direct run on a bound handset whose link is down, over an adb server the test gives. The
// server is another process once the external step ended: that is what took the link down, so the
// run keeps `external_adb_server_changed`. The server stays the same and the handset is gone from
// the first step's tap on, so the capture after it fails: the run ends with `device_link_lost`
// caused by that failure, as any run on a handset that left does, and nothing is said of the
// server. (What the first code does to a scheduled run's task is (10)'s.)
#[test]
fn a_changed_adb_server_is_told_on_a_handset_whose_link_is_down_and_a_lost_link_stays_one() {
    let was = Ok(server(7, 1));
    for (case, after, leaves, code) in [
        (
            "the server changed",
            Ok(server(8, 2)),
            false,
            HostCode::ExternalAdbServerChanged,
        ),
        ("the handset left", was, true, HostCode::DeviceLinkLost),
    ] {
        let root = TempDir::new().expect("tempdir");
        let programs = TempDir::new().expect("tempdir");
        let id = instance_id();
        let state = Arc::new(FakeState::default());
        state.observed_open.store(true, Ordering::Release);
        let handset = resolved_handset(
            POLICY_INSTANCE_ALIAS,
            id,
            bound(POLICY_INSTANCE_ALIAS, HANDSET_SERIAL),
        );
        let package = external_package(&root);
        let log = Arc::new(DaemonLines::default());
        let bench = start_file(
            &root,
            FakeProvider::one(POLICY_INSTANCE_ALIAS, id, Arc::clone(&state))
                .with_resolved_for(POLICY_INSTANCE_ALIAS, handset)
                .with_link_watch(Arc::default()),
            config(&root)
                .with_config_selection(selection(IN_USE))
                .with_daemon_reporter(Arc::clone(&log) as Arc<dyn RuntimeDaemonReporter>)
                .with_adb_server_for_test(Arc::new(Servers::reads([was, was, after])), 5037),
            policy_file(
                id,
                &json!({ONE: copy(&programs, "one", POLICY_INSTANCE_ALIAS, "lent")}),
            ),
        );
        let host = &bench.host;
        for link in [DeviceLinkState::Device, DeviceLinkState::Absent] {
            host.device_link_event_for_test(DeviceLinkWatchEvent::Links(BTreeMap::from([(
                POLICY_INSTANCE_ALIAS.to_owned(),
                link,
            )])))
            .expect("the host applies the list");
        }
        stays_at_home(&state);
        // The tap of the package's first step reaches its second page.
        *state.pixel_script.lock().expect("pixel script") =
            Some(Arc::new(|_: usize, inputs: usize| match inputs {
                0 => Vec::<(usize, [u8; 3])>::new(),
                _ => vec![(0_usize, [255_u8, 255, 255])],
            }));
        *state.external_runner_device.lock().expect("the device") = Some(ExternalRunnerDevice {
            adb_path: programs.path().join("adb.exe").display().to_string(),
            address: HANDSET_SERIAL.to_owned(),
        });
        if leaves {
            let device = Arc::downgrade(&state);
            *state.input_hook.lock().expect("input hook") = Some(Box::new(move || {
                if let Some(device) = device.upgrade() {
                    device.fail_capture.store(true, Ordering::Release);
                }
            }));
        }
        let ran = host
            .process_request_for_test(
                &run_request(POLICY_INSTANCE_ALIAS, package),
                ConnectionId::new(5191).expect("connection"),
            )
            .expect("the run's receipt");

        assert_eq!(ran.state(), RuntimeReceiptState::Failed, "{case}: {ran:?}");
        let outcome = ran.outcome();
        assert_eq!(outcome.code().as_str(), code.as_str(), "{case}: {ran:?}");
        assert!(
            !ran.error_projection().expect("the run's failure").fatal,
            "{case}"
        );
        assert_eq!(
            state.fail_capture.load(Ordering::Acquire),
            leaves,
            "{case}: the first step's tap was sent"
        );
        if leaves {
            assert_eq!(outcome_str(outcome, "device_link_state"), Some("absent"));
            assert!(
                !outcome_links(outcome, CauseRelation::CausedBy).is_empty(),
                "{case}: caused by the capture's failure: {outcome:?}"
            );
        } else {
            assert_eq!(outcome.value("replaced_pid"), Some(&json!(7)));
            assert_eq!(outcome.value("pid"), Some(&json!(8)));
        }
        assert_eq!(
            log.count(HostCode::ExternalAdbServerChanged),
            usize::from(!leaves),
            "{case}"
        );
        assert!(host.fatal_error().expect("runtime health").is_none());
        bench.host.close().expect("close the host");
    }
}

/// The tasks of (8) and (9).
const WAITS: &str = "fixture.waits";
const WAITS_FOR_TWO: &str = "fixture.waits_for_two";
const WAITS_OTHERWISE: &str = "fixture.waits_otherwise";
const PAUSED: &str = "fixture.paused";
const PAUSED_OTHERWISE: &str = "fixture.paused_otherwise";
/// The wait a second failure in a row sets (`scheduling.unavailable_probe`, shipped).
const FIRST_WAIT_MS: u64 = 60_000;

/// The catalog of `tasks`, the first ranked highest, each due at every evaluation (which asks the host
/// of every task ranked before the one it dispatches, and of none after it). A failure is rerun
/// without a backoff; a task whose `bool` is set is paused by its own rule at its first failure.
fn runner_tasks(tasks: &[(&'static str, bool)]) -> CatalogSources {
    let slots = tasks
        .iter()
        .zip((1..=100_u32).rev())
        .map(|(&(id, _), priority)| SlotTask {
            id,
            priority,
            trigger: json!({
                "kind": "clock",
                "schedule": {
                    "kind": "interval",
                    "clock_source": {"kind": "local"},
                    "every_ms": 1,
                    "anchor_ms": 0
                }
            }),
            daily_limit: 20,
        })
        .collect::<Vec<_>>();
    let mut catalog = slot_sources(1, &slots, None);
    let mut document: Value =
        serde_json::from_slice(&catalog.tasks.bytes).expect("the task fixture");
    let written = document["tasks"].as_array_mut().expect("the tasks");
    for (task, (_, pauses)) in written.iter_mut().zip(tasks) {
        task["on_failure"] = json!({
            "action": "continue",
            "retry_limit": 1,
            "retry_backoff_ms": 0,
            "escalation_threshold": if *pauses { 1 } else { 3 }
        });
    }
    catalog.tasks.bytes = serde_json::to_vec_pretty(&document).expect("the task bytes");
    catalog
}

/// A start of `root` at `unix_ms` running the file of the policy fixture's one instance with the
/// section `section`, whose hash is `sha256`; and its Runtime clock.
fn start_policy(
    root: &TempDir,
    id: InstanceId,
    section: &Value,
    sha256: &str,
    unix_ms: u64,
) -> (RunnersBench, Arc<ManualRuntimeClock>) {
    let clock = Arc::new(ManualRuntimeClock::new(unix_ms, 0));
    let mut facts = policy_facts();
    facts.outcomes.clear();
    let settings = config(root)
        .with_policy_inputs(PolicyInputSnapshot::new(facts, policy_resources()))
        .with_runtime_clock(clock.clone())
        .with_config_selection(selection(sha256));
    let state = Arc::new(FakeState::default());
    let bench = start_file(
        root,
        FakeProvider::one(POLICY_INSTANCE_ALIAS, id, state),
        settings,
        policy_file(id, section),
    );
    (bench, clock)
}

/// One evaluation at `unix_ms`, the Runtime clock moved there.
fn evaluate_at(host: &RuntimeHost, clock: &ManualRuntimeClock, unix_ms: u64) -> PolicyEvaluation {
    clock.set_unix_ms(unix_ms);
    let sample_capacity = host.capacity_sampler_for_test().expect("capacity owner");
    sample_capacity().expect("capacity sample");
    let mut facts = policy_facts();
    facts.outcomes.clear();
    host.evaluate_policy_cycle_with_test_inputs(
        &facts,
        &policy_resources(),
        EvaluationTime {
            unix_ms,
            monotonic_ms: unix_ms,
        },
        7,
        PolicyTrigger::Recovery,
    )
    .expect("the policy cycle")
    .evaluation
    .expect("an evaluated cycle")
}

/// The tasks `evaluation` dispatches.
fn dispatched(evaluation: &PolicyEvaluation) -> Vec<&str> {
    evaluation
        .dispatch_intents
        .iter()
        .map(|intent| intent.task_id.as_str())
        .collect()
}

/// Whether a reason of `task_id` in `evaluation` has the code `code`.
fn has_reason(evaluation: &PolicyEvaluation, task_id: &str, code: HostCode) -> bool {
    evaluation
        .decisions
        .iter()
        .filter(|decision| decision.task_id == task_id)
        .flat_map(|decision| decision.reasons.iter())
        .any(|reason| reason.outcome.is(code))
}

/// Each of `runs`, a second after the one before from `from` on: the evaluation dispatches that task
/// and no other, and its run is admitted and settled as a recoverable failure with that outcome, its
/// identity unique to it, its lease ended. Returns when the last one was settled.
fn fail_runs(
    host: &RuntimeHost,
    clock: &ManualRuntimeClock,
    from: u64,
    runs: Vec<(&str, Outcome)>,
) -> u64 {
    fail_runs_with(host, clock, from, runs, &|_| {})
}

/// [`fail_runs`], `meanwhile` called with each run's place, from 0, between its admission and its
/// settlement.
fn fail_runs_with(
    host: &RuntimeHost,
    clock: &ManualRuntimeClock,
    from: u64,
    runs: Vec<(&str, Outcome)>,
    meanwhile: &dyn Fn(usize),
) -> u64 {
    let mut now = from;
    for (index, (task_id, outcome)) in runs.into_iter().enumerate() {
        now += 1_000;
        let evaluation = evaluate_at(host, clock, now);
        assert_eq!(dispatched(&evaluation), [task_id], "{index}");
        let intent = &evaluation.dispatch_intents[0];
        let reasons = evaluation
            .reason_chains
            .iter()
            .find(|chain| chain.id == intent.reason_chain_id)
            .expect("the dispatch's reason chain");
        if index == 0 {
            record_policy_approval(host, intent);
        }
        let PolicyDispatchAdmission::Granted { context } = host
            .admit_policy_dispatch(intent, reasons, &policy_context(host, intent))
            .expect("the admission")
        else {
            panic!("{index}: {task_id} is granted");
        };
        meanwhile(index);
        let identity = FailureIdentity {
            base: outcome.code().as_str().to_owned(),
            key: "0".repeat(12),
            main: IdentityPackage {
                id_hash: "0a1b2c3d".to_owned(),
                hash: "x".to_owned(),
            },
            layers: Vec::new(),
            frame: IdentityFrame::unique(&intent.decision_id),
        };
        let input = PolicyExecutionInput::Failed {
            outcome,
            failure_identity: Some(identity.encode()),
            class: PolicyFailureClass::Recoverable,
        };
        host.record_policy_dispatch_outcome(&intent.decision_id, &input)
            .expect("the settlement");
        host.release_policy_dispatch_lease_for_test(&context)
            .expect("end the dispatch's lease");
    }
    now
}

/// What ends a run whose package names `runner` while it is not registered.
fn unregistered(runner: &str) -> Outcome {
    Outcome::new(SharedCode::ExternalRunnerUnknown)
        .pack_operation_id("run")
        .external_runner(runner)
}

/// What ends a run whose package names `runner` while its program is not the registered one.
fn mismatched(runner: &str) -> Outcome {
    Outcome::new(SharedCode::ExternalRunnerHashMismatch)
        .pack_operation_id("run")
        .external_runner(runner)
        .external_runner_file(0_usize)
        .state(FileState::Sha256Mismatch)
}

/// The change an apply that asks for the tasks still paused answers.
#[track_caller]
fn applied_asking(host: &RuntimeHost) -> InstanceChange {
    let (receipt, _, _) = ask(
        host,
        RuntimeOperation::ApplyInstanceChange {
            config_sha256: CHANGED.to_owned(),
            part: None,
            dry_run: false,
            with_paused_tasks: true,
            with_device: false,
            expected_binding: None,
            expected_group_binding: None,
        },
    );
    let Some(RuntimeResult::InstanceChangeApplied { change }) = receipt.result() else {
        panic!("the apply completes: {receipt:?}");
    };
    assert!(change.is_well_formed(), "{change:?}");
    change.clone()
}

/// The pair of `task_id`: its failures in a row, those against it, the time before which it is not
/// dispatched and whether it is set aside.
fn pair(host: &RuntimeHost, task_id: &str) -> Option<(u32, u32, u64, bool)> {
    host.failure_pair_for_test(POLICY_INSTANCE_ALIAS, task_id)
        .expect("the pair")
}

// (8) With no runner registered, five tasks fail: PAUSED once over ONE and PAUSED_OTHERWISE once on a
// page no package knows, each paused by its own rule; WAITS_FOR_TWO twice over TWO, WAITS_OTHERWISE
// twice on such a page and WAITS twice over ONE, each then waiting a minute. Nothing is dispatched. ONE
// is registered: WAITS alone is released, none of its failures counted any more (since 0.12.195), and
// the next evaluation, a
// second later and long before the minute's end, dispatches it; the two others wait on as they did,
// and PAUSED stays paused, the one task the answer names. ONE given another program by an apply that
// does not ask for the tasks still paused: PAUSED is paused as before, and the answer names nothing.
// A restart of the applied file holds it
// paused as well.
#[test]
fn e4_8_a_runner_registered_releases_the_tasks_that_waited_for_it_and_names_those_a_rule_paused() {
    let root = TempDir::new().expect("tempdir");
    let programs = TempDir::new().expect("tempdir");
    let id = instance_id();
    let (bench, clock) = start_policy(&root, id, &json!({}), IN_USE, at(1, 7, 0));
    let host = &bench.host;
    host.activate_policy_catalog(&runner_tasks(&[
        (PAUSED, true),
        (PAUSED_OTHERWISE, true),
        (WAITS_FOR_TWO, false),
        (WAITS_OTHERWISE, false),
        (WAITS, false),
    ]))
    .expect("activate the catalog");
    let unknown_page = || Outcome::new(SharedCode::ContainedTaskPageUnknown);
    let now = fail_runs(
        host,
        &clock,
        at(1, 7, 0),
        vec![
            (PAUSED, unregistered(ONE)),
            (PAUSED_OTHERWISE, unknown_page()),
            (WAITS_FOR_TWO, unregistered(TWO)),
            (WAITS_FOR_TWO, unregistered(TWO)),
            (WAITS_OTHERWISE, unknown_page()),
            (WAITS_OTHERWISE, unknown_page()),
            (WAITS, unregistered(ONE)),
            (WAITS, unregistered(ONE)),
        ],
    );
    let others = [WAITS_FOR_TWO, WAITS_OTHERWISE].map(|task| pair(host, task));
    for (waits, second_failure_at) in [
        (others[0], now - 4_000),
        (others[1], now - 2_000),
        (pair(host, WAITS), now),
    ] {
        assert_eq!(
            waits,
            Some((2, 0, second_failure_at + FIRST_WAIT_MS, false))
        );
    }
    let held = evaluate_at(host, &clock, now + 1_000);
    assert!(dispatched(&held).is_empty(), "{held:#?}");

    let registered = json!({ONE: copy(&programs, "one", POLICY_INSTANCE_ALIAS, "lent")});
    bench.reader.answer(policy_file(id, &registered), &[ONE]);
    let change = applied_asking(host);
    assert_eq!(change.changed_members, members(&[ONE]));
    assert_eq!(
        change.paused_tasks,
        [RunnerPausedTask {
            instance_alias: POLICY_INSTANCE_ALIAS.to_owned(),
            task_id: PAUSED.to_owned(),
            external_runner: ONE.to_owned(),
        }]
    );
    assert_eq!(pair(host, WAITS), Some((0, 0, 0, false)), "released");
    assert_eq!(
        [WAITS_FOR_TWO, WAITS_OTHERWISE].map(|task| pair(host, task)),
        others,
        "no other pair is touched"
    );

    // An answer names no task unasked: a client of before knows no such member and takes none.
    let registered = json!({ONE: copy(&programs, "one-again", POLICY_INSTANCE_ALIAS, "lent")});
    bench.reader.answer(policy_file(id, &registered), &[ONE]);
    let (unasked, _, _) = apply(host, CHANGED, None);
    assert_changed(&unasked, &[ONE], false);
    let free = evaluate_at(host, &clock, now + 2_000);
    assert_eq!(dispatched(&free), [WAITS], "{free:#?}");
    for task in [WAITS_FOR_TWO, WAITS_OTHERWISE] {
        assert!(
            has_reason(&free, task, HostCode::InstanceTaskFailureWaiting),
            "{task}: {free:#?}"
        );
    }
    for task in [PAUSED, PAUSED_OTHERWISE] {
        assert!(
            has_reason(&free, task, HostCode::PolicyTaskPaused),
            "{task}: {free:#?}"
        );
    }
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");

    let (restarted, clock) = start_policy(&root, id, &registered, CHANGED, now + 3_000);
    let host = &restarted.host;
    let again = evaluate_at(host, &clock, now + 4_000);
    for task in [PAUSED, PAUSED_OTHERWISE] {
        assert!(
            has_reason(&again, task, HostCode::PolicyTaskPaused),
            "{task}: {again:#?}"
        );
    }
    assert!(host.fatal_error().expect("runtime health").is_none());
    restarted.host.close().expect("close the restarted host");
}

// (9) With ONE and TWO registered, WAITS fails twice over ONE and WAITS_FOR_TWO twice over TWO, a
// file of each not the registered one, and each waits a minute. A label given to ONE, which no run
// reads, releases nothing. ONE removed and TWO given another program in one file: the pair over TWO is
// released, none of its failures counted any more (since 0.12.195), and the one over ONE waits on, as a
// removal releases nothing. ONE registered again releases
// that one, and the other stays as it was left. No task is paused, so no answer names one. The next
// evaluation dispatches WAITS, the first in rank, and so does the first one after a restart of the
// applied file.
#[test]
fn e4_9_a_removal_releases_nothing_and_a_replaced_runner_releases_the_task_that_waited_for_it() {
    let root = TempDir::new().expect("tempdir");
    let programs = TempDir::new().expect("tempdir");
    let id = instance_id();
    let one = copy(&programs, "one", POLICY_INSTANCE_ALIAS, "lent");
    let two = copy(&programs, "two", POLICY_INSTANCE_ALIAS, "lent");
    let two_again = copy(&programs, "two-again", POLICY_INSTANCE_ALIAS, "lent");
    let mut shown = one.clone();
    shown["label"] = json!("Neutral one");
    let section = json!({ONE: one, TWO: two});
    let (bench, clock) = start_policy(&root, id, &section, IN_USE, at(1, 7, 0));
    let host = &bench.host;
    host.activate_policy_catalog(&runner_tasks(&[(WAITS, false), (WAITS_FOR_TWO, false)]))
        .expect("activate the catalog");
    let now = fail_runs(
        host,
        &clock,
        at(1, 7, 0),
        vec![
            (WAITS, mismatched(ONE)),
            (WAITS, mismatched(ONE)),
            (WAITS_FOR_TWO, mismatched(TWO)),
            (WAITS_FOR_TWO, mismatched(TWO)),
        ],
    );
    let over_one = Some((2, 0, now - 2_000 + FIRST_WAIT_MS, false));
    let over_two = Some((2, 0, now + FIRST_WAIT_MS, false));
    let released = Some((0, 0, 0, false));
    let steps: [(&str, Value, &[&str], _, _); 3] = [
        (
            "a label",
            json!({ONE: shown, TWO: two}),
            &[ONE],
            over_one,
            over_two,
        ),
        (
            "ONE removed, TWO replaced",
            json!({TWO: two_again}),
            &[ONE, TWO],
            over_one,
            released,
        ),
        (
            "ONE registered again",
            json!({ONE: one, TWO: two_again}),
            &[ONE],
            released,
            released,
        ),
    ];
    for (second, (label, section, changed, waits, waits_for_two)) in (1_u64..).zip(steps) {
        clock.set_unix_ms(now + second * 1_000);
        bench.reader.answer(policy_file(id, &section), changed);
        let change = applied_asking(host);
        assert!(change.paused_tasks.is_empty(), "{label}: {change:?}");
        assert_eq!(pair(host, WAITS), waits, "{label}");
        assert_eq!(pair(host, WAITS_FOR_TWO), waits_for_two, "{label}");
    }
    let free = evaluate_at(host, &clock, now + 4_000);
    assert_eq!(dispatched(&free), [WAITS], "{free:#?}");
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");

    let in_use = json!({ONE: one, TWO: two_again});
    let (restarted, clock) = start_policy(&root, id, &in_use, CHANGED, now + 5_000);
    let again = evaluate_at(&restarted.host, &clock, now + 6_000);
    assert_eq!(dispatched(&again), [WAITS], "{again:#?}");
    restarted.host.close().expect("close the restarted host");
}

// (12) Since 0.12.195: with no runner registered WAITS fails once, and ONE is registered while its
// second run is under way, one that asked for its runner before. The run ended for want of ONE, which
// its application has once it is settled: its pair stays as the first failure left it, with no wait,
// and the next evaluation, a second later, dispatches the task. ONE attached to another application
// is none of this one's, and a run that ended over a file of ONE does not say which entry it read: the
// second failure of each sets its minute's wait and nothing is dispatched.
#[test]
fn e4_10_a_run_settled_once_the_runner_it_wanted_is_registered_sets_no_wait() {
    for (case, outcome, alias, waits) in [
        (
            "registered since",
            unregistered(ONE),
            POLICY_INSTANCE_ALIAS,
            false,
        ),
        ("another application's", unregistered(ONE), B, true),
        ("a file of it", mismatched(ONE), POLICY_INSTANCE_ALIAS, true),
    ] {
        let root = TempDir::new().expect("tempdir");
        let programs = TempDir::new().expect("tempdir");
        let id = instance_id();
        let (bench, clock) = start_policy(&root, id, &json!({}), IN_USE, at(1, 7, 0));
        let host = &bench.host;
        host.activate_policy_catalog(&runner_tasks(&[(WAITS, false)]))
            .expect("activate the catalog");
        let section = json!({ONE: copy(&programs, "one", alias, "lent")});
        bench.reader.answer(policy_file(id, &section), &[ONE]);
        let now = fail_runs_with(
            host,
            &clock,
            at(1, 7, 0),
            vec![(WAITS, outcome.clone()), (WAITS, outcome)],
            &|run| {
                if run == 1 {
                    let (applied, _, _) = apply(host, CHANGED, None);
                    assert_changed(&applied, &[ONE], false);
                }
            },
        );
        let after = if waits {
            (2, 0, now + FIRST_WAIT_MS, false)
        } else {
            (1, 0, 0, false)
        };
        assert_eq!(pair(host, WAITS), Some(after), "{case}");
        let next = evaluate_at(host, &clock, now + 1_000);
        let expected: &[&str] = if waits { &[] } else { &[WAITS] };
        assert_eq!(dispatched(&next), expected, "{case}: {next:#?}");
        assert!(host.fatal_error().expect("runtime health").is_none());
        bench.host.close().expect("close the host");
    }
}

// External runners R2: what a runner's attachment to one application decides while the Runtime runs.
mod attached;
