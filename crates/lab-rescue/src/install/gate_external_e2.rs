// SPDX-License-Identifier: AGPL-3.0-only

// External runners E2 (contracts/install-cli.md, "The external runners of a configuration"): the
// rescue rows `external-runner` and `external-runner check` on a temporary root whose configuration
// registers made-up programs, with the fake host's Runtime. Neither row starts a program or writes
// anything (every row here is held to it).
// - l1: with a Runtime running on the file, one row per runner with what the file declares, the
//   newest run of the runner that has one, `in_effect` `yes` and how far the runs were read.
// - l2: with no Runtime the same rows, `in_effect` `runtime_stopped`, no run asked or answered, and
//   the check reads the files all the same.
// - l3: a file the running Runtime does not use is `in_effect` `no` in both rows; a Runtime whose
//   configuration, or whose runs, cannot be read is a warning, `unknown` for the first, and the
//   rows are answered.
// - c1: every file of every runner with its state: found and matching, found with another digest,
//   not there, a folder in its place, and found with no digest written (`sha256_written` false);
//   the files that do not pass are all listed, the first of them the one a recheck refuses. The top
//   is the start's warning for the first such runner, the other its note; the check of a runner
//   whose files pass is done.
// - c2: a configuration without the section, and one with an empty section, answer empty lists and
//   are done; a runner that is not registered is refused by name; a section a start would refuse is
//   `config_unreadable` with that refusal.
// - c3: `--config <candidate>` reads the candidate and neither the root's file (it is not there)
//   nor the Runtime: `in_effect` `not_applicable`; served without a located root too.
// - r1: the newest run of each runner over two pages of runs, newest first; a run without a tag and
//   a runner not asked about are passed over.

use super::fixture::{BuildSpec, C1, FakeHost, live_root, sha256_hex, tree};
use super::runtime::{ExternalRunSeen, ExternalRunsSeen, RunsOf};
use crate::agent_channel::Answer as Answered;
use crate::codes::ActingctlCode;
use crate::rescue::{self, Context};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    ContainedRunEvidence, ContainedRunState, ExternalDeviceAccess, ExternalRunnerTag,
    IdentifierIssuer, QueryRunsRow, RequestId, RunBriefStatus, RunDispatch, RunOrigin,
};
use actingcommand_lab_ops::initiator::Initiator;
use actingcommand_runtime_config::ExternalRunners;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

const LIST: &str = "external-runner";
const CHECK: &str = "external-runner check";
/// The two runners: every file of the first passes, the second has one of every other state.
const SOUND: &str = "engine_a";
const BROKEN: &str = "engine_b";

/// A root with a program folder beside it, its Runtime stopped.
struct Bench {
    temp: TempDir,
    host: FakeHost,
    root: PathBuf,
}

impl Bench {
    /// The root, its configuration registering `section` when one is given.
    fn new(section: impl FnOnce(&Path) -> Option<Value>) -> Self {
        let temp = TempDir::new().expect("tempdir");
        let host = FakeHost::new(&temp.path().join("work"));
        let root = live_root(temp.path(), "runners", &BuildSpec::new(C1));
        let programs = temp.path().join("programs");
        fs::create_dir_all(programs.join("folder.bin")).expect("the program folder");
        let bench = Self { temp, host, root };
        if let Some(section) = section(&programs) {
            write_section(&bench.config(), &bench.config(), section);
        }
        bench
    }

    fn config(&self) -> PathBuf {
        self.root.join("actingd.config.json")
    }

    /// `sha256:<hex>` of the root's configuration, as `config.selection` spells it.
    fn config_hash(&self) -> String {
        file_hash(&self.config())
    }

    /// The Runtime runs and uses the file whose hash is `sha256`.
    fn run_on(&self, sha256: String) {
        self.host.runtime.boot(&["neutral.a"]);
        *self.host.runtime.selection.borrow_mut() = Some(sha256);
    }

    /// The row `name` with `params`: its line and exit code. It writes nothing and runs no program.
    fn row(&self, name: &str, params: Value) -> (Value, u8) {
        let Value::Object(params) = params else {
            panic!("the parameters are an object: {params}");
        };
        let config = self.config();
        let state_root = self.temp.path().join("runners-state");
        let location = rescue::location_of(&self.root, &config, &state_root);
        let context = Context {
            host: &self.host,
            location: &location,
            initiator: Initiator::LabRescue,
        };
        let before = tree(self.temp.path());
        let answered = line_of(rescue::answer_with(&context, name, &params));
        assert_eq!(tree(self.temp.path()), before, "{name} writes nothing");
        assert!(self.host.log.borrow().is_empty(), "{name} runs no program");
        answered
    }
}

fn line_of(answered: Answered) -> (Value, u8) {
    match answered {
        Answered::Line(exit) => (exit.line.expect("an encoded line"), exit.code),
        other => panic!("a line, not {other:?}"),
    }
}

fn file_hash(path: &Path) -> String {
    format!(
        "sha256:{}",
        sha256_hex(&fs::read(path).expect("read the configuration"))
    )
}

/// The configuration at `from` with `section` as its `external_runners`, written to `to`.
fn write_section(from: &Path, to: &Path, section: Value) {
    let mut config = serde_json::from_slice::<Value>(&fs::read(from).expect("the configuration"))
        .expect("the configuration JSON");
    config["external_runners"] = section;
    fs::write(to, serde_json::to_vec(&config).expect("the JSON")).expect("write the configuration");
}

/// A file named `name` in `programs`, written with `bytes`: its path.
fn written(programs: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = programs.join(name);
    fs::write(&path, bytes).expect("write a program file");
    path
}

/// The two runners of l1 to l3 and c1.
fn two_runners(programs: &Path) -> Option<Value> {
    let program = written(programs, "sound.exe", b"a program");
    let library = written(programs, "sound.bin", b"a library");
    let updated = written(programs, "updated.bin", b"an updated file");
    Some(json!({
        SOUND: {
            "program": program,
            "sha256": sha256_hex(b"a program"),
            "files": [
                {"path": library, "sha256": sha256_hex(b"a library")},
                {"path": updated},
            ],
            "args": ["--neutral"],
            "max_ms": 900_000,
            "device_access": "proxy",
        },
        BROKEN: {
            "program": program,
            "files": [
                {"path": updated, "sha256": sha256_hex(b"the file before its update")},
                {"path": programs.join("gone.bin"), "sha256": sha256_hex(b"gone")},
                {"path": library, "sha256": sha256_hex(b"a library")},
                {"path": programs.join("folder.bin")},
            ],
            "max_ms": 60_000,
            "device_access": "lent",
        },
    }))
}

fn request_id() -> RequestId {
    *IdentifierIssuer::new()
        .expect("issuer")
        .mint_request_id()
        .expect("a request id")
        .transport()
}

fn outcome_code(line: &Value) -> &str {
    line["outcome"]["code"].as_str().expect("an outcome's code")
}

#[test]
fn external_e2_l1_the_list_of_a_running_runtime_names_each_runner_and_its_newest_run() {
    let bench = Bench::new(two_runners);
    bench.run_on(bench.config_hash());
    let request = request_id();
    *bench.host.runtime.external_runs.borrow_mut() = Some(Ok(ExternalRunsSeen {
        since_unix_ms: 1_000,
        examined: 500,
        complete: false,
        latest: BTreeMap::from([(
            SOUND.to_owned(),
            ExternalRunSeen {
                request_id: request,
                instance_id: None,
                device_access: ExternalDeviceAccess::Proxy,
                state: ContainedRunState::Succeeded,
                first_fact_unix_ms: 2_000,
                terminal_unix_ms: Some(3_000),
                failure_code: None,
            },
        )]),
    }));

    let (line, exit) = bench.row(LIST, json!({}));

    assert_eq!(exit, 0, "{line}");
    assert_eq!(outcome_code(&line), "install_command_done", "{line}");
    assert_eq!(
        line["outcome"]["values"]["operation"], "install_external_runner",
        "{line}"
    );
    assert_eq!(
        line["config"],
        json!({
            "path": bench.config().to_string_lossy(),
            "sha256": bench.config_hash(),
            "in_effect": "yes",
        })
    );
    let program = bench.temp.path().join("programs").join("sound.exe");
    assert_eq!(
        line["runners"],
        json!([
            {
                "runner": SOUND, "in_effect": "yes", "program": program,
                "program_sha256_written": true, "device_access": "proxy", "max_ms": 900_000,
                "files": 2, "files_sha256_written": 1,
                "kind": SOUND, "home": null, "instance": null,
                "last_run": {
                    "request_id": request, "instance_id": null, "device_access": "proxy",
                    "state": "succeeded", "first_fact_unix_ms": 2_000,
                    "terminal_unix_ms": 3_000, "failure_code": null,
                },
            },
            {
                "runner": BROKEN, "in_effect": "yes", "program": program,
                "program_sha256_written": false, "device_access": "lent", "max_ms": 60_000,
                "files": 4, "files_sha256_written": 3, "last_run": null,
                "kind": BROKEN, "home": null, "instance": null,
            },
        ])
    );
    assert_eq!(
        line["runs"],
        json!({"since_unix_ms": 1_000, "examined": 500, "complete": false})
    );
    assert!(line.get("warnings").is_none(), "{line}");
    assert_eq!(*bench.host.runtime.external_runs_asked.borrow(), [asked()]);
}

/// The runs asked for of the two runners, neither attached to an application: those of its own
/// identifier's kind, on any.
fn asked() -> BTreeMap<String, RunsOf> {
    [SOUND, BROKEN]
        .into_iter()
        .map(|runner| {
            let runs = RunsOf {
                kind: runner.to_owned(),
                instance_id: None,
            };
            (runner.to_owned(), runs)
        })
        .collect()
}

#[test]
fn external_e2_l2_with_no_runtime_the_list_and_the_check_answer_from_the_file() {
    let bench = Bench::new(two_runners);

    let (line, exit) = bench.row(LIST, json!({}));
    assert_eq!(exit, 0, "{line}");
    assert_eq!(outcome_code(&line), "install_command_done", "{line}");
    assert_eq!(line["config"]["in_effect"], "runtime_stopped");
    assert_eq!(line["runs"], Value::Null);
    let rows = line["runners"].as_array().expect("the runners");
    assert_eq!(rows.len(), 2, "{line}");
    for row in rows {
        assert_eq!(row["in_effect"], "runtime_stopped", "{row}");
        assert_eq!(row["last_run"], Value::Null, "{row}");
    }
    assert!(line.get("warnings").is_none(), "{line}");

    let (line, exit) = bench.row(CHECK, json!({"runner": SOUND}));
    assert_eq!(exit, 0, "{line}");
    assert_eq!(outcome_code(&line), "install_command_done", "{line}");
    assert_eq!(line["ok"], true);
    assert_eq!(line["config"]["in_effect"], "runtime_stopped");
    assert!(
        bench.host.runtime.external_runs_asked.borrow().is_empty(),
        "no run is asked of a stopped Runtime"
    );
}

#[test]
fn external_e2_l3_a_file_not_in_effect_and_a_runtime_that_cannot_be_read_are_said() {
    let bench = Bench::new(two_runners);
    // The Runtime uses the file as it was before another hand changed it.
    bench.run_on(format!("sha256:{}", "0".repeat(64)));
    for name in [LIST, CHECK] {
        let (line, _) = bench.row(name, json!({}));
        assert_eq!(line["config"]["in_effect"], "no", "{name}: {line}");
        for row in line["runners"].as_array().expect("the runners") {
            assert_eq!(row["in_effect"], "no", "{name}: {row}");
        }
        assert!(line.get("warnings").is_none(), "{name}: {line}");
    }

    // Its runs cannot be read: a warning, the rest answered.
    let unread = Outcome::new(ActingctlCode::ShutdownWaitTimeout)
        .pid(7_000_u32)
        .timeout_ms(std::time::Duration::from_millis(60_000));
    *bench.host.runtime.external_runs.borrow_mut() = Some(Err(unread));
    let (line, exit) = bench.row(LIST, json!({}));
    assert_eq!(exit, 0, "{line}");
    assert_eq!(line["runs"], Value::Null);
    let warnings = line["warnings"].as_array().expect("the warnings");
    assert_eq!(warnings.len(), 1, "{line}");
    assert_eq!(outcome_code(&warnings[0]), "shutdown_wait_timeout");

    // Nor its configuration facts: what it uses is unknown, the files are read all the same.
    bench.host.runtime.whole_over_frame.set(true);
    let (line, _) = bench.row(CHECK, json!({"runner": SOUND}));
    assert_eq!(line["config"]["in_effect"], "unknown", "{line}");
    assert_eq!(line["runners"][0]["in_effect"], "unknown", "{line}");
    assert_eq!(line["ok"], true, "{line}");
    let warnings = line["warnings"].as_array().expect("the warnings");
    assert_eq!(warnings.len(), 1, "{line}");
    assert_eq!(
        outcome_code(&warnings[0]),
        "runtime_fact_snapshot_too_large_for_frame"
    );
}

/// The file rows of the runner `row`, each its place, whether a digest is written and its state.
fn states(row: &Value) -> Vec<(u64, bool, String)> {
    row["files"]
        .as_array()
        .expect("the files")
        .iter()
        .map(|file| {
            (
                file["file"].as_u64().expect("a place"),
                file["sha256_written"].as_bool().expect("a flag"),
                file["state"].as_str().expect("a state").to_owned(),
            )
        })
        .collect()
}

#[test]
fn external_e2_c1_the_check_lists_every_file_with_its_state() {
    let bench = Bench::new(|programs| {
        let mut section = two_runners(programs)?;
        // A second runner with a file that does not pass: its program is not there.
        section["engine_c"] = json!({
            "program": programs.join("gone.exe"), "max_ms": 1_000, "device_access": "lent",
        });
        Some(section)
    });

    let (line, exit) = bench.row(CHECK, json!({}));

    // A finding, not a failure of the check: a warning, exit 0.
    assert_eq!(exit, 0, "{line}");
    assert_eq!(line["ok"], false, "{line}");
    let rows = line["runners"].as_array().expect("the runners");
    let ok = "ok".to_owned();
    assert_eq!(rows[0]["runner"], SOUND);
    assert_eq!(rows[0]["ok"], true);
    assert_eq!(
        states(&rows[0]),
        [
            (0, true, ok.clone()),
            (1, true, ok.clone()),
            // Found, its digest not written: never compared.
            (2, false, ok.clone()),
        ]
    );
    assert_eq!(rows[1]["runner"], BROKEN);
    assert_eq!(rows[1]["ok"], false);
    assert_eq!(
        states(&rows[1]),
        [
            (0, false, ok.clone()),
            (1, true, "sha256_mismatch".to_owned()),
            (2, true, "missing".to_owned()),
            (3, true, ok),
            (4, false, "missing".to_owned()),
        ]
    );
    let programs = bench.temp.path().join("programs");
    assert_eq!(
        rows[1]["files"][2]["path"],
        json!(programs.join("gone.bin"))
    );

    // The top: the first runner with a file that does not pass, its first such file; the other
    // runner its note.
    let outcome = &line["outcome"];
    assert_eq!(outcome_code(&line), "external_runner_unavailable", "{line}");
    assert_eq!(outcome["category"], "warning");
    assert_eq!(
        outcome["values"],
        json!({
            "operation": "install_external_runner_check", "external_runner": BROKEN,
            "external_runner_file": 1, "state": "sha256_mismatch",
        })
    );
    let notes = outcome["causes"].as_array().expect("the notes");
    assert_eq!(notes.len(), 1, "{line}");
    assert_eq!(notes[0]["relation"], "note");
    assert_eq!(notes[0]["code"], "external_runner_unavailable");

    // The recheck before a start of the program, by the same reads, stops at the first of them.
    let config = serde_json::from_slice::<Value>(&fs::read(bench.config()).expect("the file"))
        .expect("the JSON");
    let runners = ExternalRunners::parse(&config["external_runners"]).expect("the section");
    let failing = |id: &str| {
        runners
            .get(id)
            .expect("the runner")
            .failing_files()
            .iter()
            .filter_map(actingcommand_runtime_config::RunnerRefusal::file_index)
            .collect::<Vec<_>>()
    };
    assert_eq!(failing(BROKEN), [1, 2, 4]);
    let refused = runners.recheck(BROKEN).expect_err("the recheck refuses it");
    assert_eq!(refused.file_index(), Some(1));
    assert_eq!(failing(SOUND), Vec::<usize>::new());
    assert!(runners.recheck(SOUND).is_ok(), "and passes the sound one");

    // One runner by name.
    let (line, exit) = bench.row(CHECK, json!({"runner": SOUND}));
    assert_eq!(exit, 0, "{line}");
    assert_eq!(outcome_code(&line), "install_command_done", "{line}");
    assert_eq!(line["runners"].as_array().map(Vec::len), Some(1), "{line}");
}

#[test]
fn external_e2_c2_no_runner_is_an_empty_answer_and_a_name_not_registered_is_refused() {
    for section in [None, Some(json!({}))] {
        let bench = Bench::new(|_| section);
        bench.run_on(bench.config_hash());
        for name in [LIST, CHECK] {
            let (line, exit) = bench.row(name, json!({}));
            assert_eq!(exit, 0, "{name}: {line}");
            assert_eq!(
                outcome_code(&line),
                "install_command_done",
                "{name}: {line}"
            );
            assert_eq!(line["runners"], json!([]), "{name}: {line}");
            assert_eq!(line["config"]["in_effect"], "yes", "{name}: {line}");
        }
        assert!(
            bench.host.runtime.external_runs_asked.borrow().is_empty(),
            "no run is asked about no runner"
        );
    }

    let bench = Bench::new(two_runners);
    for (id, named) in [("engine_z", json!("engine_z")), ("Engine Z", Value::Null)] {
        let (line, exit) = bench.row(CHECK, json!({"runner": id}));
        assert_eq!(exit, 1, "{line}");
        assert_eq!(outcome_code(&line), "install_command_refused", "{line}");
        let values = &line["outcome"]["values"];
        assert_eq!(values["install_refusal"], "runner_not_registered");
        assert_eq!(values["external_runner"], named, "{line}");
    }

    let bench = Bench::new(|_| Some(json!({SOUND: {"program": "relative.exe"}})));
    for name in [LIST, CHECK] {
        let (line, exit) = bench.row(name, json!({}));
        assert_eq!(exit, 1, "{name}: {line}");
        let outcome = &line["outcome"];
        assert_eq!(outcome["values"]["install_refusal"], "config_unreadable");
        assert_eq!(outcome["values"]["config_key"], "external_runners");
        assert_eq!(outcome["causes"][0]["code"], "config_value_invalid");
    }
}

#[test]
fn external_e2_c3_a_candidate_is_read_without_the_root_or_its_runtime() {
    let bench = Bench::new(|_| None);
    let candidate = bench.temp.path().join("candidate.json");
    let programs = bench.temp.path().join("programs");
    let section = two_runners(&programs).expect("the section");
    write_section(&bench.config(), &candidate, section);
    // A Runtime runs, and the root's own file is not there.
    bench.run_on(file_hash(&candidate));
    fs::rename(bench.config(), bench.temp.path().join("aside.json")).expect("move the file");

    for (name, params) in [
        (LIST, json!({"config": candidate})),
        (CHECK, json!({"config": candidate, "runner": SOUND})),
    ] {
        let (line, exit) = bench.row(name, params.clone());
        assert_eq!(exit, 0, "{name}: {line}");
        assert_eq!(
            line["config"],
            json!({
                "path": candidate.to_string_lossy(), "sha256": file_hash(&candidate),
                "in_effect": "not_applicable",
            }),
            "{name}"
        );
        assert_eq!(line["runners"][0]["runner"], SOUND, "{name}: {line}");
        assert_eq!(
            line["runners"][0]["in_effect"], "not_applicable",
            "{name}: {line}"
        );
        // The same answer where the program's place locates no root.
        let params = match params {
            Value::Object(params) => params,
            _ => Map::new(),
        };
        let here = line_of(rescue::answer_here(name, &params, Initiator::LabCli));
        assert_eq!(here, (line, exit), "{name}");
    }
    assert!(bench.host.runtime.status_reads.borrow().is_empty());
    assert!(bench.host.runtime.config_reads.borrow().is_empty());
    assert!(bench.host.runtime.external_runs_asked.borrow().is_empty());
}

/// r1: a run whose first fact is at `at`, which `runners` took part in; External runners L1:
/// `gate_external_l1` puts it on an application.
pub(super) fn run(at: u64, runners: &[(&str, ExternalDeviceAccess)]) -> QueryRunsRow {
    QueryRunsRow {
        status: RunBriefStatus {
            request_id: request_id(),
            correlation_id: None,
            run_id: None,
            task_id: None,
            instance_id: None,
            dispatch: RunDispatch::Scheduled,
            origin: RunOrigin::Scheduler,
            package_label: None,
            recovery_package_labels: Vec::new(),
            external: runners
                .iter()
                .map(|(runner, device_access)| ExternalRunnerTag {
                    runner: (*runner).to_owned(),
                    device_access: *device_access,
                })
                .collect(),
            state: ContainedRunState::Running,
            terminal: None,
            lease: None,
            evidence: ContainedRunEvidence {
                snapshot_ledger_position: 1_000,
                admitted_sequence: None,
                restarted_after_admission: false,
            },
        },
        catalog_task_id: None,
        order_sequence: at,
        first_fact_unix_ms: at,
        terminal_unix_ms: None,
        settled: None,
        opened_in_window: true,
        reclaimed: None,
    }
}

#[test]
fn external_e2_r1_the_newest_run_of_each_runner_is_the_first_that_carries_its_tag() {
    let asked = asked();
    let mut seen = ExternalRunsSeen::default();
    let lent = ExternalDeviceAccess::Lent;
    let proxy = ExternalDeviceAccess::Proxy;

    let page = [
        run(90, &[]),
        run(80, &[("engine_z", lent)]),
        run(70, &[(SOUND, proxy)]),
        run(60, &[(SOUND, lent)]),
    ];
    assert!(!seen.examine(&asked, &page), "one has no run yet");
    assert!(seen.examine(&asked, &[run(50, &[(BROKEN, lent), (SOUND, lent)])]));

    assert_eq!(seen.examined, 5);
    assert_eq!(seen.latest.len(), 2, "{seen:?}");
    let sound = &seen.latest[SOUND];
    assert_eq!(
        (sound.first_fact_unix_ms, sound.device_access),
        (70, proxy),
        "{seen:?}"
    );
    assert_eq!(sound.request_id, page[2].status.request_id);
    assert_eq!(seen.latest[BROKEN].first_fact_unix_ms, 50);
}
