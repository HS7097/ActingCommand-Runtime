// SPDX-License-Identifier: AGPL-3.0-only

// The coordinator's ruling of 12-08 on the Lab's gaps, second slice (contracts/install-cli.md,
// "The composition after a placement" and "`place --check`"; contracts/package-variables.md,
// "Shared names and the root check"), the rescue module's half:
// - C1, the row `composition` of a placement whose check-config meets an activation of the Runtime
//   (`catalog_active_source_mismatch`): `pc_c1_a_race_then_a_digest_the_runtime_reaches_passes`
//   (the catalog changes, check-config runs again and gives the digest the Runtime reaches: `pass`,
//   `check_config_runs` 2); `pc_c1_a_race_then_a_digest_the_runtime_does_not_reach_fails` (the
//   same, the Runtime on a third generation: `fail` with the three digests, the hold kept);
//   `pc_c1_a_catalog_that_never_changes_is_not_evaluated` (`not_evaluated`, check-config run once,
//   never a pass); `pc_c1_a_second_race_is_not_evaluated` (check-config run twice, both races:
//   `not_evaluated`);
// - C2, `place --check`:
//   `pc_c2_a_check_of_a_bundle_whose_plan_changes_is_refused_and_writes_nothing`
//   (`actingctl_usage_invalid` `unusable` `<bundle>` beside the plan, nothing paused, journalled,
//   run or written; with `--plan` `conflicting` `--check`);
//   `pc_c2_a_check_of_the_placed_bundle_passes_its_three_rows` (`rerun`, `standard_pack_check`
//   and `composition` pass, done, `installation_changed` false, no pause, no journal);
//   `pc_c2_a_check_whose_row_fails_ends_post_check_failed` (the Tools' check fails:
//   `post_check_failed`, the rows as `checks`, no pause, no journal);
// - D2, the plan holds the variables of the zip's packs:
//   `pc_d2_two_packs_declaring_a_variable_differently_are_refused_in_the_plan` (`pack_invalid`
//   caused by `variable_conflict` at the first pack's `control.json`, by `place` and `place
//   --plan`, nothing paused or written);
//   `pc_d2_a_root_of_more_than_96_names_is_refused_in_the_plan` (`variable_out_of_limits` at the
//   97th name); `pc_d2_a_zip_without_a_problem_is_planned_as_before` (two packs declaring one
//   variable byte for byte: planned).
// The machine is the fake host of `fixture.rs` with its fake Runtime and fake clock: no device, no
// sleep, no clock read; every root is a temporary folder with neutral files (made-up ids, no real
// game).

use super::fixture::{
    BuildSpec, C1, FakeHost, REPOSITORY, code, live_root, preview_rules_digest, run, word,
    write_composed_generation, write_json,
};
use crate::agent_channel::Answer as Answered;
use crate::rescue::{self, Context};
use actingcommand_contract::VARIABLES_PACKAGE_REVISION;
use actingcommand_lab_ops::initiator::Initiator;
use serde_json::{Map, Value, json};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// The initiator the tests run the module as.
const WORD: Initiator = Initiator::LabRescue;
/// The neutral game, its one server and the instance the fake Runtime binds to it.
const GAME: &str = "neutral-game";
const SERVER: &str = "neutral-server";
const INSTANCE: &str = "neutral.a";
/// The `package` range the installer of these tests declares: up to the revision a bundle whose
/// packs declare variables declares.
const INSTALLER_PACKAGE: [u64; 2] = [3, VARIABLES_PACKAGE_REVISION];
/// What a bundle whose packs declare no variable declares, and what one whose packs do.
const RELEASED: [u64; 2] = [3, 3];
const VARIABLES_RELEASED: [u64; 2] = [VARIABLES_PACKAGE_REVISION, VARIABLES_PACKAGE_REVISION];
/// The packs of the placements: one a rule schedules, one a later rule names.
const SCHEDULED: &str = "neutral.scheduled";
const ENTERING: &str = "neutral.entering";
/// Every pack's `control.json` but D2's (placeholder bytes).
const CONTROL: &[u8] = br#"{"neutral": 1}"#;
/// The reference of the authorization the placements name (made up).
const REFERENCE: &str = "board-neutral-place-check";
/// The code check-config answers beside an activation.
const RACE: &str = "catalog_active_source_mismatch";
/// Three generations of the Runtime, as it names them, and their rules digests (made up).
const GENERATION_BEFORE: &str = concat!(
    "sha256:",
    "1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b",
    "1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b"
);
const GENERATION_THIRD: &str = concat!(
    "sha256:",
    "1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c",
    "1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c"
);
const GENERATION_EXPECTED: &str = concat!(
    "sha256:",
    "1e1e1e1e1e1e1e1e1e1e1e1e1e1e1e1e",
    "1e1e1e1e1e1e1e1e1e1e1e1e1e1e1e1e"
);
const DIGEST_BEFORE: &str = "sha256:neutral-pc-rules-before";
const DIGEST_THIRD: &str = "sha256:neutral-pc-rules-third";
const DIGEST_EXPECTED: &str = "sha256:neutral-pc-rules-expected";

/// One game root's content, as a bundle zip carries it and as an installed game root holds it.
struct Layout {
    /// Each pack's id and its `control.json`, in `bundle.json`'s order.
    packs: Vec<(String, Vec<u8>)>,
    /// `schedule.json`'s rules, each `(rule id, package id)`; no file without one.
    rules: Vec<(String, String)>,
    /// The `package` range the zip's `interfaces.json` declares.
    package: [u64; 2],
}

impl Layout {
    fn new(package: [u64; 2]) -> Self {
        Self {
            packs: Vec::new(),
            rules: Vec::new(),
            package,
        }
    }

    fn pack(mut self, package_id: &str) -> Self {
        self.packs.push((package_id.to_owned(), CONTROL.to_vec()));
        self
    }

    /// A pack whose `control.json` declares `variables`.
    fn declaring(mut self, package_id: &str, variables: &Value) -> Self {
        let control = json!({"package_id": package_id, "variables": variables});
        self.packs.push((
            package_id.to_owned(),
            serde_json::to_vec(&control).expect("JSON"),
        ));
        self
    }

    fn rule(mut self, rule_id: &str, package_id: &str) -> Self {
        self.rules.push((rule_id.to_owned(), package_id.to_owned()));
        self
    }

    /// The root files, each `(name, bytes)`: `bundle.json`, and `schedule.json` with rules.
    fn root_files(&self) -> Vec<(&'static str, Vec<u8>)> {
        let packs = self
            .packs
            .iter()
            .map(|(package_id, control)| {
                json!({
                    "package_id": package_id,
                    "server": SERVER,
                    "entry_task_id": format!("{package_id}.entry"),
                    "path": format!("packs/{package_id}"),
                    "file_count": 1,
                    "byte_count": control.len(),
                })
            })
            .collect::<Vec<_>>();
        let mut files = vec![(
            "bundle.json",
            serde_json::to_vec(&json!({
                "schema_version": "actingcommand.bundle.v4",
                "game": GAME,
                "packs": packs,
            }))
            .expect("JSON"),
        )];
        if !self.rules.is_empty() {
            let rules = self
                .rules
                .iter()
                .map(|(rule_id, package_id)| json!({"id": rule_id, "package_id": package_id}))
                .collect::<Vec<_>>();
            files.push((
                "schedule.json",
                serde_json::to_vec(&json!({
                    "schema_version": "actingcommand.schedule.v1",
                    "rules": rules,
                    "held": [],
                }))
                .expect("JSON"),
            ));
        }
        files
    }

    /// Lays the root out as an installed game root: each pack's `<game root>\<id>\control.json`,
    /// each root file.
    fn lay_out(&self, game_root: &Path) {
        for (package_id, control) in &self.packs {
            fs::create_dir_all(game_root.join(package_id)).expect("a pack folder");
            fs::write(game_root.join(package_id).join("control.json"), control).expect("a pack");
        }
        for (name, bytes) in self.root_files() {
            fs::write(game_root.join(name), bytes).expect("a root file");
        }
    }

    /// Writes the bundle zip of the root to `path`, every member stored: the root files, its
    /// `interfaces.json` and each pack's `packs/<id>/control.json`.
    fn write_zip(&self, path: &Path) {
        let mut entries = self
            .root_files()
            .into_iter()
            .map(|(name, bytes)| (name.to_owned(), bytes))
            .collect::<Vec<_>>();
        entries.push((
            "interfaces.json".to_owned(),
            serde_json::to_vec(&json!({
                "schema_version": "actingcommand.component-interfaces.v1",
                "speaks": {"package": self.package},
                "validated_with": {"repository": REPOSITORY, "commit": C1},
            }))
            .expect("JSON"),
        ));
        for (package_id, control) in &self.packs {
            entries.push((format!("packs/{package_id}/control.json"), control.clone()));
        }
        let mut writer = zip::ZipWriter::new(fs::File::create(path).expect("create the bundle"));
        for (name, bytes) in entries {
            writer
                .start_file(
                    name,
                    zip::write::FileOptions::default()
                        .compression_method(zip::CompressionMethod::Stored),
                )
                .expect("start a zip entry");
            writer.write_all(&bytes).expect("write a zip entry");
        }
        writer.finish().expect("finish the bundle");
    }
}

/// One root, adopted, whose configuration names the standard-pack root `<temp>\pc-packs`, with the
/// game root laid out as `before` (empty without one), the fake Runtime running [`INSTANCE`] bound
/// to [`GAME`], and the bundle zip of `after`.
struct Scene {
    host: FakeHost,
    root: PathBuf,
    state_root: PathBuf,
    game_root: PathBuf,
    zip: PathBuf,
    _temp: TempDir,
}

fn staged(before: Option<&Layout>, after: &Layout) -> Scene {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = live_root(temp.path(), "pc", &BuildSpec::new(C1));
    let packs = temp.path().join("pc-packs");
    let game_root = packs.join(GAME);
    fs::create_dir_all(&game_root).expect("the game root");
    let config_path = root.join("actingd.config.json");
    let mut config: Value =
        serde_json::from_slice(&fs::read(&config_path).expect("the configuration")).expect("JSON");
    config["standard_packs"] = json!({"root": packs});
    write_json(&config_path, &config);
    let adopted = run(&host, &["adopt", "--root", word(&root)]);
    assert_eq!(code(&adopted), "install_command_done", "{adopted:?}");
    host.installer_package.set(Some(INSTALLER_PACKAGE));
    if let Some(before) = before {
        before.lay_out(&game_root);
    }
    host.runtime.boot(&[INSTANCE]);
    for instance in host.runtime.instances.borrow_mut().iter_mut() {
        instance.game = Some(GAME.to_owned());
    }
    let state_root = actingcommand_lab_ops::locate::configured_state_root(&config_path)
        .expect("the configured state root");
    let zip = temp.path().join("neutral-bundle.zip");
    after.write_zip(&zip);
    Scene {
        host,
        root,
        state_root,
        game_root,
        zip,
        _temp: temp,
    }
}

impl Scene {
    /// The rescue row `name` with `params` on the root, as [`WORD`]: its one line and exit code.
    fn line(&self, name: &str, params: Value) -> (Value, u8) {
        let config = self.root.join("actingd.config.json");
        let location = rescue::location_of(&self.root, &config, &self.state_root);
        let context = Context {
            host: &self.host,
            location: &location,
            initiator: WORD,
        };
        let params = match params {
            Value::Object(params) => params,
            _ => Map::new(),
        };
        match rescue::answer_with(&context, name, &params) {
            Answered::Line(exit) => (exit.line.expect("an encoded line"), exit.code),
            other => panic!("{name}: a line, not {other:?}"),
        }
    }

    /// The ids of the root's journals, sorted.
    fn journal_ids(&self) -> Vec<String> {
        let directory = self.root.join("install").join("operations");
        let mut ids = fs::read_dir(&directory)
            .map(|entries| {
                entries
                    .flatten()
                    .map(|entry| entry.file_name().to_string_lossy().into_owned())
                    .filter(|name| name.starts_with("op-") && name.ends_with(".json"))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        ids.sort();
        ids
    }

    /// The journal the latest operation wrote.
    fn last_journal(&self) -> Value {
        let id = self
            .journal_ids()
            .pop()
            .unwrap_or_else(|| panic!("no journal in {}", self.root.display()));
        let path = self.root.join("install").join("operations").join(id);
        serde_json::from_slice(&fs::read(path).expect("a journal")).expect("journal JSON")
    }

    /// The bundle placed with [`REFERENCE`] and, when its plan lists packages that enter
    /// scheduling, those as `enables`: the line and its exit code.
    fn place(&self) -> (Value, u8) {
        let bundle = word(&self.zip);
        let (planned, exit) = self.line("place", json!({"bundle": bundle, "plan": true}));
        assert_eq!(exit, 0, "{planned}");
        let enters = planned["plan"]["schedule_changes"]["enters"].clone();
        let mut params = json!({"bundle": bundle, "authorization": REFERENCE});
        if enters.as_array().is_some_and(|enters| !enters.is_empty()) {
            params["enables"] = enters;
        }
        self.line("place", params)
    }

    /// `place --check` of the bundle: the line and its exit code.
    fn check(&self) -> (Value, u8) {
        self.line("place", json!({"bundle": word(&self.zip), "check": true}))
    }

    /// Every call of the fake Runtime that starts with `prefix`.
    fn calls_of(&self, prefix: &str) -> Vec<String> {
        self.host
            .runtime
            .calls
            .borrow()
            .iter()
            .filter(|call| call.starts_with(prefix))
            .cloned()
            .collect()
    }

    /// The live build's check-config runs the fake host made after its first `since` runs and
    /// steps, each as its log line.
    fn check_config_runs(&self, since: usize) -> Vec<String> {
        self.host
            .log
            .borrow()
            .iter()
            .skip(since)
            .filter(|entry| entry.starts_with("live actingcommand-actingd.exe check-config "))
            .cloned()
            .collect()
    }

    /// Every file below the game root by its path there, with its bytes.
    fn game_root_files(&self) -> Vec<(String, Vec<u8>)> {
        let mut found = Vec::new();
        let mut pending = vec![self.game_root.clone()];
        while let Some(directory) = pending.pop() {
            for entry in fs::read_dir(&directory).expect("a folder").flatten() {
                let path = entry.path();
                if path.is_dir() {
                    pending.push(path);
                } else {
                    let relative = path
                        .strip_prefix(&self.game_root)
                        .expect("below the game root")
                        .to_string_lossy()
                        .into_owned();
                    found.push((relative, fs::read(&path).expect("a file")));
                }
            }
        }
        found.sort();
        found
    }
}

/// The installed root: [`SCHEDULED`] named by a rule, [`ENTERING`] named by none.
fn without_entering_rule() -> Layout {
    Layout::new(RELEASED)
        .pack(SCHEDULED)
        .pack(ENTERING)
        .rule("rule.scheduled", SCHEDULED)
}

/// The bundle that adds a rule naming [`ENTERING`].
fn with_entering_rule() -> Layout {
    without_entering_rule().rule("rule.entering", ENTERING)
}

/// What check-config answers when it read the ledger and the State on the two sides of an
/// activation (its preview's refusal at the stage `policy_state`; no report).
fn race_line() -> (i32, Value) {
    (
        1,
        json!({
            "schema_version": "actingcommand.actingd.check-config.v2",
            "outcome": {"schema_version": "actingcommand.outcome.v1",
                "code": RACE, "category": "error",
                "values": {"operation": "preview_policy_catalog", "stage": "policy_state"}},
        }),
    )
}

/// C1: a placement of the rule that enters, the Runtime's latest evaluation running under
/// [`GENERATION_BEFORE`] when the operation begins and then under each of `catalogs`, one per read
/// (the first of them the read before the hold), every generation with its composition record;
/// check-config answering `lines` first, then the preview of [`DIGEST_EXPECTED`].
fn raced(catalogs: &[&str], lines: Vec<(i32, Value)>) -> Scene {
    let scene = staged(Some(&without_entering_rule()), &with_entering_rule());
    write_composed_generation(&scene.state_root, GENERATION_BEFORE, DIGEST_BEFORE);
    write_composed_generation(&scene.state_root, GENERATION_THIRD, DIGEST_THIRD);
    write_composed_generation(&scene.state_root, GENERATION_EXPECTED, DIGEST_EXPECTED);
    *scene.host.runtime.catalog.borrow_mut() = Some(GENERATION_BEFORE.to_owned());
    scene
        .host
        .runtime
        .catalogs
        .borrow_mut()
        .extend(catalogs.iter().map(|catalog| (*catalog).to_owned()));
    scene
        .host
        .programs
        .check_config_lines
        .borrow_mut()
        .extend(lines);
    preview_rules_digest(&scene.host, DIGEST_EXPECTED);
    scene
}

/// The row `id` of the `post_check` step of `journal`.
fn journal_row(journal: &Value, id: &str) -> Value {
    journal["steps"]
        .as_array()
        .expect("the steps")
        .iter()
        .find(|step| step["kind"] == "post_check")
        .and_then(|step| step["evidence"]["checks"].as_array())
        .and_then(|rows| rows.iter().find(|row| row["id"] == id))
        .cloned()
        .unwrap_or_else(|| panic!("no row {id}: {journal}"))
}

/// The names of an object's members, sorted.
fn keys(value: &Value) -> Vec<String> {
    let mut keys = value
        .as_object()
        .map(|members| members.keys().cloned().collect::<Vec<_>>())
        .unwrap_or_default();
    keys.sort();
    keys
}

// C1: the check's first read finds the Runtime still on the generation read before the hold, the
// second on the generation of the expected digest: the activation committed. check-config runs
// again, gives the expected digest, and the row compares as usual: it passes on the Runtime's
// generation with `expected` `new` and `check_config_runs` 2. Two check-config runs, both with
// `--install-root`; the operation is done and resumes the instance.
#[test]
fn pc_c1_a_race_then_a_digest_the_runtime_reaches_passes() {
    let scene = raced(
        &[GENERATION_BEFORE, GENERATION_BEFORE, GENERATION_EXPECTED],
        vec![race_line()],
    );
    let logged = scene.host.log.borrow().len();
    let (placed, exit) = scene.place();
    assert_eq!(exit, 0, "{placed}");
    assert_eq!(
        placed["outcome"]["code"], "install_command_done",
        "{placed}"
    );
    let journal = scene.last_journal();
    assert_eq!(
        journal_row(&journal, "composition"),
        json!({"id": "composition", "result": "pass", "values": {
            "catalog_hash": GENERATION_EXPECTED,
            "catalog_before": GENERATION_BEFORE,
            "expected": "new",
            "rules_digest": DIGEST_EXPECTED,
            "check_config_runs": 2,
        }}),
        "{journal}"
    );
    let runs = scene.check_config_runs(logged);
    assert_eq!(runs.len(), 2, "{runs:?}");
    assert!(
        runs.iter().all(|line| line.contains(" --install-root ")),
        "{runs:?}"
    );
    assert_eq!(scene.calls_of("resume "), [format!("resume {INSTANCE}")]);
}

// C1: the same race, and after it the Runtime runs under a third generation whose digest is not
// the expected one: the row compares as usual and fails when its wait ends, with the three
// digests and `check_config_runs` 2; the operation ends `post_check_failed` with the hold kept,
// its `next` naming the `undo` and the `release_hold` (fix round 1).
#[test]
fn pc_c1_a_race_then_a_digest_the_runtime_does_not_reach_fails() {
    let scene = raced(&[GENERATION_BEFORE, GENERATION_THIRD], vec![race_line()]);
    let (placed, exit) = scene.place();
    assert_eq!(exit, 1, "{placed}");
    assert_eq!(
        placed["outcome"]["values"]["install_refusal"], "post_check_failed",
        "{placed}"
    );
    let journal = scene.last_journal();
    let composition = journal_row(&journal, "composition");
    assert_eq!(composition["result"], "fail", "{journal}");
    let values = &composition["values"];
    assert_eq!(
        keys(values),
        [
            "catalog_hash",
            "check_config_runs",
            "expected",
            "rules_digest",
            "rules_digest_before",
            "rules_digest_expected",
            "waited_ms"
        ],
        "{journal}"
    );
    assert_eq!(values["catalog_hash"], GENERATION_THIRD, "{journal}");
    assert_eq!(values["rules_digest"], DIGEST_THIRD, "{journal}");
    assert_eq!(
        values["rules_digest_expected"], DIGEST_EXPECTED,
        "{journal}"
    );
    assert_eq!(values["rules_digest_before"], DIGEST_BEFORE, "{journal}");
    assert_eq!(values["check_config_runs"], 2, "{journal}");
    assert!(scene.calls_of("resume ").is_empty());
    // Fix round 1: with the hold kept, `next` names the placement's `undo` beside its release.
    assert!(placed["next"]["undo"].is_array(), "{placed}");
    assert!(placed["next"]["release_hold"].is_array(), "{placed}");
}

// C1: check-config meets an activation, and the Runtime's catalog stays the one read before the
// hold for the whole of the row's wait: check-config is not run again, and the row is
// `not_evaluated`, not a pass, with what the race answered, the last catalog read, `waited_ms` and
// `check_config_runs` 1. Nothing else fails: the operation is done and resumes the instance.
#[test]
fn pc_c1_a_catalog_that_never_changes_is_not_evaluated() {
    let scene = raced(&[], vec![race_line()]);
    let logged = scene.host.log.borrow().len();
    let (placed, exit) = scene.place();
    assert_eq!(exit, 0, "{placed}");
    let journal = scene.last_journal();
    let composition = journal_row(&journal, "composition");
    assert_eq!(composition["result"], "not_evaluated", "{journal}");
    let values = &composition["values"];
    assert_eq!(
        keys(values),
        [
            "catalog_before",
            "catalog_hash",
            "check_config",
            "check_config_runs",
            "expected",
            "problems",
            "rules_digest_expected",
            "waited_ms"
        ],
        "{journal}"
    );
    assert_eq!(values["check_config"], RACE, "{journal}");
    assert_eq!(values["catalog_hash"], GENERATION_BEFORE, "{journal}");
    assert_eq!(values["catalog_before"], GENERATION_BEFORE, "{journal}");
    assert_eq!(values["expected"], "unknown", "{journal}");
    assert!(values["rules_digest_expected"].is_null(), "{journal}");
    assert_eq!(values["check_config_runs"], 1, "{journal}");
    assert!(
        values["waited_ms"]
            .as_u64()
            .is_some_and(|waited| waited >= 500),
        "{journal}"
    );
    assert_eq!(scene.check_config_runs(logged).len(), 1);
    assert_eq!(scene.calls_of("resume "), [format!("resume {INSTANCE}")]);
}

// C1: the catalog changes after the race, and check-config, run again, meets another activation:
// the row is `not_evaluated` with what the second answered and `check_config_runs` 2, never a
// pass; two check-config runs.
#[test]
fn pc_c1_a_second_race_is_not_evaluated() {
    let scene = raced(
        &[GENERATION_BEFORE, GENERATION_EXPECTED],
        vec![race_line(), race_line()],
    );
    let logged = scene.host.log.borrow().len();
    let (placed, exit) = scene.place();
    assert_eq!(exit, 0, "{placed}");
    let journal = scene.last_journal();
    assert_eq!(
        journal_row(&journal, "composition"),
        json!({"id": "composition", "result": "not_evaluated", "values": {
            "catalog_before": GENERATION_BEFORE,
            "expected": "unknown",
            "rules_digest_expected": null,
            "check_config": RACE,
            "problems": null,
            "check_config_runs": 2,
        }}),
        "{journal}"
    );
    assert_eq!(scene.check_config_runs(logged).len(), 2);
}

// C2: `place --check` of a bundle whose plan changes the installed game root (its `schedule.json`
// gains a rule) is `actingctl_usage_invalid` `unusable` naming `<bundle>` (fix round 1; `--check`
// before), the plan beside it: no
// pause, no journal, no check-config and no Tools' check run, the game root byte for byte as it
// was. With `--plan` as well, `--check` is `conflicting`, before anything is read.
#[test]
fn pc_c2_a_check_of_a_bundle_whose_plan_changes_is_refused_and_writes_nothing() {
    let scene = staged(Some(&without_entering_rule()), &with_entering_rule());
    let journals = scene.journal_ids();
    let files = scene.game_root_files();
    let logged = scene.host.log.borrow().len();

    let (refused, exit) = scene.check();
    assert_ne!(exit, 0, "{refused}");
    assert_eq!(
        refused["outcome"]["code"], "actingctl_usage_invalid",
        "{refused}"
    );
    // Fix round 1: what cannot be used is the bundle, not the switch.
    assert_eq!(
        refused["outcome"]["values"]["argument"], "<bundle>",
        "{refused}"
    );
    assert_eq!(
        refused["outcome"]["values"]["argument_problem"], "unusable",
        "{refused}"
    );
    assert!(
        refused["plan"]["items"]
            .as_array()
            .is_some_and(|items| items.iter().any(|item| item["state"] == "replace")),
        "{refused}"
    );
    assert!(scene.calls_of("pause ").is_empty());
    assert_eq!(scene.journal_ids(), journals);
    assert_eq!(scene.game_root_files(), files);
    assert_eq!(
        scene.host.log.borrow().len(),
        logged,
        "no program ran: {:?}",
        scene.host.log.borrow()
    );

    let (conflicting, exit) = scene.line(
        "place",
        json!({"bundle": word(&scene.zip), "check": true, "plan": true}),
    );
    assert_ne!(exit, 0, "{conflicting}");
    assert_eq!(
        conflicting["outcome"]["values"]["argument_problem"], "conflicting",
        "{conflicting}"
    );
    assert_eq!(conflicting["outcome"]["values"]["argument"], "--check");
}

/// C2: a root on which the bundle is in place (the game root laid out as the zip carries it), the
/// Runtime on [`GENERATION_BEFORE`] (its record with [`DIGEST_BEFORE`]), check-config previewing
/// that digest, and the Tools' `actinglab.exe` in the root, its check of the game root answering
/// `exit`.
fn in_place(exit: i32) -> Scene {
    let scene = staged(Some(&with_entering_rule()), &with_entering_rule());
    write_composed_generation(&scene.state_root, GENERATION_BEFORE, DIGEST_BEFORE);
    *scene.host.runtime.catalog.borrow_mut() = Some(GENERATION_BEFORE.to_owned());
    preview_rules_digest(&scene.host, DIGEST_BEFORE);
    fs::write(
        scene.root.join("tools").join("actinglab.exe"),
        b"neutral lab",
    )
    .expect("the Tools' program");
    scene
        .host
        .programs
        .standard_pack_checks
        .borrow_mut()
        .insert(
            super::files::plain(&scene.game_root),
            (exit, json!({"status": "checked", "exit": exit})),
        );
    scene
}

/// The rows of the step `check` of a `place --check` line.
fn check_rows(line: &Value) -> Vec<Value> {
    line["steps"]
        .as_array()
        .and_then(|steps| steps.iter().find(|step| step["step"] == "check"))
        .and_then(|step| step["result"]["checks"].as_array().cloned())
        .unwrap_or_else(|| panic!("no step check: {line}"))
}

// C2: `place --check` of the bundle in place runs the three rows over the game root as it is:
// `rerun` (every item of the plan unchanged), the Tools' `standard_pack_check` and `composition`,
// which passes at its first read on the generation read now, `expected` `unchanged` and no
// `schedule_changed_rules_unchanged`; done, `installation_changed` false. No pause, no journal,
// one check-config run, two reads of the catalog.
#[test]
fn pc_c2_a_check_of_the_placed_bundle_passes_its_three_rows() {
    let scene = in_place(0);
    let journals = scene.journal_ids();
    let files = scene.game_root_files();
    let logged = scene.host.log.borrow().len();

    let (checked, exit) = scene.check();
    assert_eq!(exit, 0, "{checked}");
    assert_eq!(
        checked["outcome"]["code"], "install_command_done",
        "{checked}"
    );
    assert_eq!(
        checked["outcome"]["values"]["installation_changed"], false,
        "{checked}"
    );
    let items = checked["plan"]["items"]
        .as_array()
        .map(Vec::len)
        .unwrap_or_default();
    assert_eq!(
        check_rows(&checked),
        [
            json!({"id": "rerun", "result": "pass", "values": {"items": items, "differ": []}}),
            json!({"id": "standard_pack_check", "result": "pass", "values": {"exit": 0}}),
            json!({"id": "composition", "result": "pass", "values": {
                "catalog_hash": GENERATION_BEFORE,
                "catalog_before": GENERATION_BEFORE,
                "expected": "unchanged",
                "rules_digest": DIGEST_BEFORE,
            }}),
        ],
        "{checked}"
    );
    assert!(scene.calls_of("pause ").is_empty());
    assert!(scene.calls_of("resume ").is_empty());
    assert_eq!(scene.calls_of("catalog").len(), 2);
    assert_eq!(scene.journal_ids(), journals);
    assert_eq!(scene.game_root_files(), files);
    assert_eq!(scene.check_config_runs(logged).len(), 1);
}

// C2: the same, the Tools' check of the game root failing (exit 2): the row
// `standard_pack_check` fails and the command ends `post_check_failed` (`count` 1, the game), the
// rows also as the line's `checks`; still no pause, no journal, nothing written.
#[test]
fn pc_c2_a_check_whose_row_fails_ends_post_check_failed() {
    let scene = in_place(2);
    let journals = scene.journal_ids();
    let files = scene.game_root_files();

    let (refused, exit) = scene.check();
    assert_eq!(exit, 1, "{refused}");
    assert_eq!(
        refused["outcome"]["values"]["install_refusal"], "post_check_failed",
        "{refused}"
    );
    assert_eq!(refused["outcome"]["values"]["count"], 1, "{refused}");
    assert_eq!(refused["outcome"]["values"]["game"], GAME, "{refused}");
    assert_eq!(
        refused["checks"]["failed"],
        json!(["standard_pack_check"]),
        "{refused}"
    );
    let rows = check_rows(&refused);
    assert_eq!(rows[1]["result"], "fail", "{refused}");
    assert_eq!(rows[1]["values"]["exit"], 2, "{refused}");
    assert!(scene.calls_of("pause ").is_empty());
    assert_eq!(scene.journal_ids(), journals);
    assert_eq!(scene.game_root_files(), files);
}

// C2 fix round 1: `place --check` of the bundle in place while no Runtime runs checks as a
// placement while stopped does: `rerun` and `standard_pack_check` pass, `check_config` passes with
// `bound` the instances the configuration binds to the game (none), and `composition` is
// `not_evaluated` with `{runtime: stopped}`. The command is done, `installation_changed` false,
// its top noting `check_not_evaluated` (`game`, `count` 1, `names` the row `composition`), so a
// reader of the top alone does not take the check for whole. Nothing paused, journalled or
// written, no catalog read, one check-config run.
#[test]
fn pc_c2_a_check_while_the_runtime_is_stopped_leaves_the_composition_not_evaluated() {
    let scene = in_place(0);
    scene.host.runtime.running.set(false);
    let journals = scene.journal_ids();
    let files = scene.game_root_files();
    let logged = scene.host.log.borrow().len();

    let (checked, exit) = scene.check();
    assert_eq!(exit, 0, "{checked}");
    assert_eq!(
        checked["outcome"]["code"], "install_command_done",
        "{checked}"
    );
    assert_eq!(
        checked["outcome"]["values"]["installation_changed"], false,
        "{checked}"
    );
    let rows = check_rows(&checked);
    let results = rows
        .iter()
        .map(|row| {
            format!(
                "{} {}",
                row["id"].as_str().unwrap_or_default(),
                row["result"].as_str().unwrap_or_default()
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        results,
        [
            "rerun pass",
            "standard_pack_check pass",
            "check_config pass",
            "composition not_evaluated",
        ],
        "{checked}"
    );
    assert_eq!(rows[2]["values"]["bound"], json!([]), "{checked}");
    assert_eq!(
        rows[3]["values"],
        json!({"runtime": "stopped"}),
        "{checked}"
    );
    let noted = caveat_of(&checked["outcome"], "check_not_evaluated")
        .unwrap_or_else(|| panic!("no caveat check_not_evaluated at the top: {checked}"));
    assert_eq!(noted["install_caveat"], "check_not_evaluated", "{checked}");
    assert_eq!(noted["game"], GAME, "{checked}");
    assert_eq!(noted["count"], 1, "{checked}");
    assert_eq!(noted["names"], json!(["composition"]), "{checked}");
    assert!(scene.calls_of("pause ").is_empty());
    assert!(scene.calls_of("catalog").is_empty());
    assert_eq!(scene.journal_ids(), journals);
    assert_eq!(scene.game_root_files(), files);
    assert_eq!(scene.check_config_runs(logged).len(), 1);
}

/// A switch variable named `name` with its `default`.
fn switch(name: &str, default: bool) -> Value {
    json!({"name": name, "type": "switch", "title": {"en": "Switch"}, "default": default})
}

/// The values of the first outcome with `code` anywhere in `line` (an outcome or one of its
/// causes).
fn values_of<'a>(line: &'a Value, code: &str) -> Option<&'a Value> {
    match line {
        Value::Object(members) => {
            if members.get("code").and_then(Value::as_str) == Some(code) {
                return members.get("values");
            }
            members.values().find_map(|inner| values_of(inner, code))
        }
        Value::Array(items) => items.iter().find_map(|inner| values_of(inner, code)),
        _ => None,
    }
}

/// C2 fix round 1: the values of the first `install_caveat_noted` whose `install_caveat` is `word`
/// anywhere in `line` (an outcome or one of its links).
fn caveat_of<'a>(line: &'a Value, word: &str) -> Option<&'a Value> {
    match line {
        Value::Object(members) => {
            let values = members.get("values");
            let noted = members.get("code").and_then(Value::as_str) == Some("install_caveat_noted")
                && values
                    .and_then(|values| values.get("install_caveat"))
                    .and_then(Value::as_str)
                    == Some(word);
            if noted {
                return values;
            }
            members.values().find_map(|inner| caveat_of(inner, word))
        }
        Value::Array(items) => items.iter().find_map(|inner| caveat_of(inner, word)),
        _ => None,
    }
}

/// D2: `place` of the zip of `scene` refused in its plan, with and without `--plan`:
/// `pack_invalid` caused by `standard_pack_root_invalid` with `problem` at `pointer` of the
/// `control.json` of `package_id` below the zip, its game and package; nothing paused, journalled
/// or written, the game root (empty, or fix round 1's installed one) byte for byte as it was.
fn refused_in_the_plan(scene: &Scene, package_id: &str, problem: &str, pointer: &str) {
    let journals = scene.journal_ids();
    let files = scene.game_root_files();
    let canonical = fs::canonicalize(&scene.zip).expect("the canonical bundle");
    for params in [
        json!({"bundle": word(&scene.zip), "plan": true}),
        json!({"bundle": word(&scene.zip), "authorization": REFERENCE}),
    ] {
        let (refused, exit) = scene.line("place", params);
        assert_eq!(exit, 1, "{refused}");
        assert_eq!(
            refused["outcome"]["values"]["install_refusal"], "pack_invalid",
            "{refused}"
        );
        let cause = values_of(&refused, "standard_pack_root_invalid")
            .unwrap_or_else(|| panic!("no standard_pack_root_invalid in {refused}"));
        assert_eq!(cause["standard_pack_problem"], problem, "{cause}");
        assert_eq!(cause["json_pointer"], pointer, "{cause}");
        assert_eq!(cause["package_id"], package_id, "{cause}");
        assert_eq!(cause["game"], GAME, "{cause}");
        assert_eq!(
            cause["path"],
            json!(
                canonical
                    .join("packs")
                    .join(package_id)
                    .join("control.json")
                    .to_string_lossy()
            ),
            "{cause}"
        );
    }
    assert!(scene.calls_of("pause ").is_empty());
    assert_eq!(scene.journal_ids(), journals);
    assert_eq!(scene.game_root_files(), files);
}

// D2: two packs of the zip declare the variable `extra` with different defaults: the plan refuses
// the placement `pack_invalid` caused by `variable_conflict` at the first pack's declaration.
#[test]
fn pc_d2_two_packs_declaring_a_variable_differently_are_refused_in_the_plan() {
    let after = Layout::new(VARIABLES_RELEASED)
        .declaring("neutral.a", &json!([switch("extra", false)]))
        .declaring("neutral.b", &json!([switch("extra", true)]));
    let scene = staged(None, &after);
    refused_in_the_plan(&scene, "neutral.a", "variable_conflict", "/variables/0");
}

// D2, the shape of 12-08 (fix round 1): the installed game root holds two packs declaring `extra`
// byte for byte; the zip carries one of them with its declaration changed and the other as it is
// installed, whose item the plan answers `unchanged` (the zip of the installed root is planned
// with that pack `unchanged`). The plan refuses the placement `pack_invalid` caused by
// `variable_conflict` at the first pack's declaration, by `place` and `place --plan`: nothing
// paused, journalled or written, the installed game root byte for byte as it was.
#[test]
fn pc_d2_a_changed_pack_beside_an_unchanged_one_is_refused_in_the_plan() {
    let declaring = |default: bool| {
        Layout::new(VARIABLES_RELEASED)
            .declaring("neutral.a", &json!([switch("extra", default)]))
            .declaring("neutral.b", &json!([switch("extra", false)]))
    };
    let installed = declaring(false);
    let scene = staged(Some(&installed), &declaring(true));

    let as_installed = scene.zip.with_file_name("neutral-installed.zip");
    installed.write_zip(&as_installed);
    let (planned, exit) = scene.line(
        "place",
        json!({"bundle": word(&as_installed), "plan": true}),
    );
    assert_eq!(exit, 0, "{planned}");
    let unchanged = planned["plan"]["items"]
        .as_array()
        .and_then(|items| items.iter().find(|item| item["item"] == "neutral.b"))
        .map(|item| item["state"].clone());
    assert_eq!(unchanged, Some(json!("unchanged")), "{planned}");

    refused_in_the_plan(&scene, "neutral.a", "variable_conflict", "/variables/0");
}

// D2: seven packs declare fourteen variables each, 98 names: the root's 97th name, the
// thirteenth of the seventh pack, is `variable_out_of_limits` at its name.
#[test]
fn pc_d2_a_root_of_more_than_96_names_is_refused_in_the_plan() {
    let mut after = Layout::new(VARIABLES_RELEASED);
    for pack in 0..7 {
        let variables = (0..14)
            .map(|index| switch(&format!("p{pack}_v{index}"), false))
            .collect::<Vec<_>>();
        after = after.declaring(&format!("neutral.p{pack}"), &json!(variables));
    }
    let scene = staged(None, &after);
    refused_in_the_plan(
        &scene,
        "neutral.p6",
        "variable_out_of_limits",
        "/variables/12/name",
    );
}

// D2: two packs declaring `extra` byte for byte form one variable: the zip is planned as before,
// each pack and `bundle.json` new; nothing is paused.
#[test]
fn pc_d2_a_zip_without_a_problem_is_planned_as_before() {
    let after = Layout::new(VARIABLES_RELEASED)
        .declaring("neutral.a", &json!([switch("extra", false)]))
        .declaring("neutral.b", &json!([switch("extra", false)]));
    let scene = staged(None, &after);
    let (planned, exit) = scene.line("place", json!({"bundle": word(&scene.zip), "plan": true}));
    assert_eq!(exit, 0, "{planned}");
    let items = planned["plan"]["items"]
        .as_array()
        .expect("the plan's items")
        .iter()
        .map(|item| {
            format!(
                "{} {}",
                item["item"].as_str().unwrap_or_default(),
                item["state"].as_str().unwrap_or_default()
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        items,
        ["neutral.a new", "neutral.b new", "bundle.json new"],
        "{planned}"
    );
    assert!(scene.calls_of("pause ").is_empty());
}
