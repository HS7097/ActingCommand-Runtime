// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #453, since 0.12.205 (contracts/install-cli.md, "The Lab's rescue module", `vision
// place`; contracts/vision-model-folders.md, "Placing a vision root from a folder"): `vision place
// --from <dir> --provider cpu|directml` on a root whose configuration has no `vision` section
// places the files into the default vision root and writes the section in the same operation:
// - `p2_a_root_without_a_section_gets_its_files_and_its_section_in_one_operation`: the files first,
//   then check-config of the configuration with the section while the live one is still the one from
//   before, then the section, then the check; every other member of the configuration as it was, the
//   one from before kept, the salt in no journal and no answer; the programs run are the live
//   build's three reads and nothing else, so nothing is fetched; the same command again changes
//   nothing;
// - `p2_files_put_in_place_beforehand_are_checked_and_get_their_section`: with `--from` the vision
//   root itself, no file moves and the section is written;
// - `p2_a_check_config_that_refuses_or_does_not_answer_takes_everything_back`: the configuration
//   byte for byte as before, every placed file set aside, nothing unfinished, no `next`;
// - `p2_a_failed_check_after_the_section_takes_everything_back`: the same once the section was in,
//   a file that was replaced back in its place;
// - `p2_a_stop_on_the_way_leaves_a_whole_configuration_which_resume_finishes_and_undo_takes_back`: a
//   stop after each step, between the kept copy and the rename of the configuration, and between that
//   rename and its record;
// - `p2_a_stop_while_taking_back_goes_on_taking_back`: `op resume` ends it refused, never done;
// - `p2_a_failed_check_leaves_all_to_a_person_when_another_hand_changed_the_configuration`: nothing is
//   taken back from under a `vision` section that stays, and the operation stays unfinished;
// - `p2_a_section_another_hand_wrote_keeps_the_files_it_may_name`: the same of a section a person wrote
//   while the operation was stopped before its own;
// - `p2_a_configuration_changed_while_it_is_checked_is_never_written_over`: in a first run, and in a
//   resumed one whose copy of the version from before was kept already;
// - `p2_undo_puts_the_configuration_back_and_refuses_one_another_hand_changed`;
// - `p2_a_configuration_laid_out_by_hand_keeps_its_values_its_order_and_its_line_ends`: with CRLF line
//   ends, and with a byte order mark;
// - `p2_no_copy_of_the_configuration_is_open_to_more_than_a_person_let_it_be`: the access of a
//   configuration let to one user alone, of every file the placement and its undo leave beside it;
// - `p2_directml_names_the_one_usable_adapter_or_the_one_given_and_else_refuses`: nothing written by
//   a refusal, whose `adapters` are the ones to choose from;
// - `p2_a_configuration_with_a_section_is_placed_for_as_before`: a provider that agrees changes no
//   byte of the answer, one that does not refuses naming the section's; without a section and a
//   provider, the refusal of before, its `next` the row with each provider (`gate_453_s9` holds the
//   placement itself);
// - `p2_a_provider_that_agrees_places_the_files_as_without_it`: with files to place, the answer, the
//   journal and the programs run, the configuration untouched;
// - `p2_a_refusal_before_the_operation_writes_nothing`.
// The machine is the fake host of `fixture.rs`: its actingd prints the lines a test sets, against a
// made-up manifest of made-up files; no program is spawned and nothing sleeps.

use super::fixture::{BuildSpec, C1, FakeHost, code, live_root, run, sha256_hex, tree, word};
use crate::agent_channel::Answer as Answered;
use crate::rescue::{self, Context};
use actingcommand_host_metrics::file_access::{self, FileAccess};
use actingcommand_lab_ops::initiator::Initiator;
use serde_json::{Map, Value, json};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use tempfile::TempDir;

/// The configuration of a single-location root, and the salt the fixture's holds.
const CONFIG: &str = "actingd.config.json";
const SALT: &str = "0123456789abcdef";

/// One file of the made-up manifest.
struct Pin {
    path: &'static str,
    bytes: &'static [u8],
    license: bool,
}

/// The made-up manifest of `directml`, in byte order of the place; `cpu`'s is it without
/// [`GPU`].
static PINS: [Pin; 4] = [
    Pin {
        path: "models/neutral.ocr/rec.onnx",
        bytes: b"neutral recognizer",
        license: false,
    },
    Pin {
        path: "ort/DirectML.dll",
        bytes: b"neutral graphics library",
        license: false,
    },
    Pin {
        path: "ort/licenses/onnxruntime/LICENSE",
        bytes: b"neutral license text",
        license: true,
    },
    Pin {
        path: "ort/onnxruntime.dll",
        bytes: b"neutral runtime library",
        license: false,
    },
];
const GPU: &str = "ort/DirectML.dll";
const RECOGNIZER: &str = "models/neutral.ocr/rec.onnx";
/// Of an operation for `cpu` on an empty vision root: its last `vision_file` step, its
/// `vision_config` step and its `post_check`.
const LAST_FILE: usize = 3;
const SECTION: usize = 4;
const CHECK: usize = 5;

/// Two adapters of a machine, by their made-up identities.
const CARD: &str = "dxgi-pci:1234:5678:9abcdef0:01";
const OTHER_CARD: &str = "dxgi-pci:4321:8765:0fedcba9:02";

/// The manifest's files for `provider`.
fn pins(provider: &str) -> Vec<&'static Pin> {
    PINS.iter()
        .filter(|pin| provider == "directml" || pin.path != GPU)
        .collect()
}

/// The manifest's files for `provider` as a tree.
fn pinned_tree(provider: &str) -> BTreeMap<String, Vec<u8>> {
    pins(provider)
        .iter()
        .map(|pin| (pin.path.to_owned(), pin.bytes.to_vec()))
        .collect()
}

/// An adopted root whose configuration has no `vision` section, with its empty default vision root
/// (as `new` leaves one), and a folder laid out as a vision root that holds every file of [`PINS`].
struct Prepared {
    temp: TempDir,
    host: FakeHost,
    root: PathBuf,
    /// The state root the configuration names.
    state_root: PathBuf,
    vision: PathBuf,
    from: PathBuf,
    /// The configuration before the row ran.
    config: Vec<u8>,
}

/// Writes `bytes` at the place `relative` below `base`, its folders created.
fn write_at(base: &Path, relative: &str, bytes: &[u8]) {
    let path = relative
        .split('/')
        .fold(base.to_path_buf(), |path, part| path.join(part));
    fs::create_dir_all(path.parent().expect("a parent")).expect("the folders");
    fs::write(&path, bytes).expect("write a file");
}

fn prepared(name: &str) -> Prepared {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = live_root(temp.path(), name, &BuildSpec::new(C1));
    let adopted = run(&host, &["adopt", "--root", word(&root)]);
    assert_eq!(code(&adopted), "install_command_done", "{adopted:?}");
    // The writer lock's file, which the first command that takes the lock creates: so the root is
    // compared whole before and after.
    fs::write(root.join("install").join("writer.lock"), b"").expect("the writer lock's file");
    let vision = root.join("vision");
    fs::create_dir_all(&vision).expect("the default vision root");
    let from = temp.path().join(format!("{name}-from"));
    for pin in &PINS {
        write_at(&from, pin.path, pin.bytes);
    }
    host.log.borrow_mut().clear();
    let config = fs::read(root.join(CONFIG)).expect("the configuration");
    let state_root = actingcommand_lab_ops::locate::configured_state_root(&root.join(CONFIG))
        .expect("the configured state root");
    let prepared = Prepared {
        temp,
        host,
        root,
        state_root,
        vision,
        from,
        config,
    };
    answers(&prepared, "cpu", &[], true);
    prepared
}

/// The files of `provider`'s manifest as a report lists them, each in `state` when it is a check's.
fn listed(provider: &str, state: Option<&str>) -> Vec<Value> {
    pins(provider)
        .iter()
        .map(|pin| {
            let mut entry = json!({
                "vision_root_path": pin.path,
                "size": pin.bytes.len(),
                "sha256": sha256_hex(pin.bytes),
                "license": pin.license,
                "pinned": true,
            });
            if let Some(state) = state {
                entry["state"] = json!(state);
            }
            entry
        })
        .collect()
}

/// The line of a check that finds every file of `provider`'s manifest in `state` and the model's
/// identity as `model_matches` says.
fn check_line(prepared: &Prepared, provider: &str, state: &str, model_matches: bool) -> Value {
    let vision_root = canonical(&prepared.root).join("vision");
    vision_line(
        "vision_check_completed",
        &json!({
            "provider": provider,
            "vision_root": vision_root.to_string_lossy(),
            "files": listed(provider, Some(state)),
            "folders": [],
            "models": [{"model_ref": "neutral.ocr", "identity_matches": model_matches}],
        }),
    )
}

/// What the live build's actingd answers from now on: the manifest of `provider` (with `adapters`
/// for `directml`), and a check that finds every file in place and the model's identity as
/// `model_matches` says.
fn answers(prepared: &Prepared, provider: &str, adapters: &[Value], model_matches: bool) {
    let mut manifest = json!({"provider": provider, "files": listed(provider, None), "models": []});
    if provider == "directml" {
        manifest["adapters"] = json!(adapters);
    }
    let mut vision = prepared.host.programs.vision.borrow_mut();
    vision.insert(
        "manifest".to_owned(),
        (0, vision_line("vision_manifest_reported", &manifest)),
    );
    vision.insert(
        "check".to_owned(),
        (0, check_line(prepared, provider, "ok", model_matches)),
    );
}

/// The line `actingd vision` prints for a report.
fn vision_line(code: &str, report: &Value) -> Value {
    json!({
        "schema_version": "actingcommand.actingd.vision.v1",
        "outcome": {"schema_version": "actingcommand.outcome.v1",
            "code": code, "category": "success", "values": {}},
        "report": report,
    })
}

/// An adapter of the manifest report.
fn adapter(dxgi_index: u32, identity: &str, usable: bool) -> Value {
    json!({"dxgi_index": dxgi_index, "identity": identity, "physical": usable, "usable": usable})
}

fn canonical(path: &Path) -> PathBuf {
    fs::canonicalize(path).expect("a path that is there")
}

/// The rescue row `name` with `params` on the prepared root; its one line and exit code.
fn rescue_line(prepared: &Prepared, name: &str, params: Value) -> (Value, u8) {
    let config = prepared.root.join(CONFIG);
    let location = rescue::location_of(&prepared.root, &config, &prepared.state_root);
    let context = Context {
        host: &prepared.host,
        location: &location,
        initiator: Initiator::LabRescue,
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

/// `vision place --from <from>` with the further parameters `more`.
fn place(prepared: &Prepared, more: Value) -> (Value, u8) {
    let mut params = json!({"from": word(&prepared.from)});
    if let Value::Object(more) = more {
        for (name, value) in more {
            params[name.as_str()] = value;
        }
    }
    rescue_line(prepared, "vision place", params)
}

fn top_code(line: &Value) -> &str {
    line["outcome"]["code"].as_str().unwrap_or_default()
}

fn top_value<'a>(line: &'a Value, key: &str) -> &'a Value {
    &line["outcome"]["values"][key]
}

/// The operation an answer names.
fn operation_of(line: &Value) -> String {
    top_value(line, "install_operation_id")
        .as_str()
        .unwrap_or_else(|| panic!("an operation: {line}"))
        .to_owned()
}

/// The live configuration's bytes.
fn live_config(prepared: &Prepared) -> Vec<u8> {
    fs::read(prepared.root.join(CONFIG)).expect("the live configuration is there")
}

/// The JSON document of a configuration's bytes, a byte order mark before it left out.
fn parsed(config: &[u8]) -> Value {
    serde_json::from_slice(super::files::without_bom(config)).expect("the configuration JSON")
}

/// Another hand's `bytes` in place of the live configuration.
fn write_config(prepared: &Prepared, bytes: &[u8]) {
    fs::write(prepared.root.join(CONFIG), bytes).expect("write the configuration");
}

/// The configuration of before with `section` as its last member, as the row writes it.
fn with_section(prepared: &Prepared, section: &Value) -> Vec<u8> {
    let mut document = parsed(&prepared.config);
    assert!(document.get("vision").is_none(), "{document}");
    document["vision"] = section.clone();
    let mut bytes = serde_json::to_vec_pretty(&document).expect("JSON");
    bytes.push(b'\n');
    bytes
}

fn cpu_section() -> Value {
    json!({"execution_provider": "cpu"})
}

/// The names beside the live configuration that begin with its name, the milliseconds of a kept
/// one written `<ms>`, sorted.
fn config_names(prepared: &Prepared) -> Vec<String> {
    let mut names = fs::read_dir(&prepared.root)
        .expect("the root")
        .map(|entry| {
            entry
                .expect("an entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .filter(|name| name.starts_with(CONFIG))
        .map(|name| match name.rsplit_once('-') {
            Some((kept, ms)) if ms.bytes().all(|byte| byte.is_ascii_digit()) => {
                format!("{kept}-<ms>")
            }
            _ => name,
        })
        .collect::<Vec<_>>();
    names.sort();
    names
}

/// The programs the host ran, in order.
fn programs(prepared: &Prepared) -> Vec<String> {
    prepared
        .host
        .log
        .borrow()
        .iter()
        .filter(|entry| entry.starts_with("live "))
        .cloned()
        .collect()
}

/// That everything is as before the row: the configuration byte for byte, the vision root's own
/// files `vision` in their places, no operation unfinished; what the operation placed is beside it
/// under a name set aside. Those files, by their places.
fn assert_taken_back(
    prepared: &Prepared,
    vision: &BTreeMap<String, Vec<u8>>,
    label: &str,
) -> BTreeMap<String, Vec<u8>> {
    assert_eq!(live_config(prepared), prepared.config, "{label}");
    let (aside, in_place): (BTreeMap<_, _>, BTreeMap<_, _>) = tree(&prepared.vision)
        .into_iter()
        .partition(|(path, _)| path.contains(".rolledback-"));
    assert_eq!(&in_place, vision, "{label}");
    assert_eq!(
        super::unfinished_operation(&prepared.root),
        None,
        "{label}: nothing unfinished"
    );
    aside
        .into_iter()
        .map(|(path, bytes)| {
            let place = path
                .split(".rolledback-")
                .next()
                .unwrap_or_default()
                .to_owned();
            (place, bytes)
        })
        .collect()
}

// A root as `new` leaves it. One command: the three files of the manifest placed, the configuration
// with the section and every other member as it was, in order, the one from before kept as
// `.prev-<ms>`. The steps are the files, `vision_config` and `post_check`, and the live build is asked
// for the manifest before anything, for a check-config of the part after the files and before the
// section (the live file still the one from before), and for the check after it; nothing else runs.
// The salt is in neither the journal nor the answer. The same command again: the section agrees and
// the root is complete, so nothing is changed.
#[test]
fn p2_a_root_without_a_section_gets_its_files_and_its_section_in_one_operation() {
    let prepared = prepared("fresh");
    let from_before = tree(&prepared.from);
    let at_check = Rc::new(RefCell::new(None));
    let seen = Rc::clone(&at_check);
    let (live, vision) = (prepared.root.join(CONFIG), prepared.vision.clone());
    prepared
        .host
        .programs
        .on_check_config
        .replace(Some(Box::new(move || {
            seen.replace(Some((
                fs::read(&live).expect("the live file"),
                tree(&vision),
            )));
        })));

    let (placed, exit) = place(&prepared, json!({"provider": "cpu"}));

    assert_eq!(exit, 0, "{placed}");
    assert_eq!(top_code(&placed), "install_command_done", "{placed}");
    assert_eq!(top_value(&placed, "operation"), "install_vision_place");
    assert_eq!(top_value(&placed, "installation_changed"), &json!(true));
    assert_eq!(tree(&prepared.vision), pinned_tree("cpu"));
    let written = with_section(&prepared, &cpu_section());
    assert_eq!(live_config(&prepared), written);
    assert_eq!(
        *at_check.borrow(),
        Some((prepared.config.clone(), pinned_tree("cpu"))),
        "check-config runs with the files placed and the live file still the one from before"
    );

    let operation_id = operation_of(&placed);
    let ms = operation_id.strip_prefix("op-").expect("an operation id");
    assert_eq!(
        config_names(&prepared),
        [CONFIG.to_owned(), format!("{CONFIG}.prev-<ms>")]
    );
    let backup = prepared.root.join(format!("{CONFIG}.prev-{ms}"));
    assert_eq!(fs::read(&backup).expect("the kept copy"), prepared.config);
    assert_eq!(placed["config"]["section"], cpu_section(), "{placed}");
    assert_eq!(
        placed["config"]["config_sha256"],
        json!(format!("sha256:{}", sha256_hex(&written))),
        "{placed}"
    );
    assert_eq!(
        placed["config"]["backup"],
        json!(super::files::plain(&canonical(&backup))),
        "{placed}"
    );
    assert_eq!(placed["checks"]["failed"], json!([]), "{placed}");
    assert_eq!(
        placed["next"],
        json!({"undo": ["undo", operation_id]}),
        "{placed}"
    );

    let text = fs::read_to_string(
        prepared
            .root
            .join("install")
            .join("operations")
            .join(format!("{operation_id}.json")),
    )
    .expect("the journal");
    assert!(!text.contains(SALT), "the salt is in no journal");
    assert!(!placed.to_string().contains(SALT), "nor in the answer");
    let journal: Value = serde_json::from_str(&text).expect("journal JSON");
    let steps = journal["steps"].as_array().expect("the steps");
    assert_eq!(
        steps
            .iter()
            .map(|step| step["kind"].as_str().unwrap_or_default())
            .collect::<Vec<_>>(),
        [
            "vision_file",
            "vision_file",
            "vision_file",
            "vision_config",
            "post_check"
        ]
    );
    assert!(
        steps.iter().all(|step| step["state"] == "done"),
        "{journal}"
    );

    // What ran, and when: three reads of the live build and no other program, and the folder given
    // only read, so nothing was fetched.
    let root = canonical(&prepared.root);
    let root = root.display();
    let manifest = "live actingcommand-actingd.exe vision manifest --provider cpu".to_owned();
    let check_config = format!(
        "live actingcommand-actingd.exe check-config --config {root}\\{CONFIG}.new-{ms}.part \
         --install-root {root}"
    );
    let check = format!(
        "live actingcommand-actingd.exe vision check --config {root}\\{CONFIG} --install-root {root}"
    );
    assert_eq!(
        prepared.host.log.borrow().as_slice(),
        [
            manifest,
            "step 1".to_owned(),
            "step 2".to_owned(),
            format!("step {LAST_FILE}"),
            check_config,
            format!("step {SECTION}"),
            check.clone(),
            format!("step {CHECK}"),
        ]
    );
    assert_eq!(tree(&prepared.from), from_before, "--from is only read");

    let before = tree(&prepared.root);
    prepared.host.log.borrow_mut().clear();
    let (again, exit) = place(&prepared, json!({"provider": "cpu"}));
    assert_eq!(exit, 0, "{again}");
    assert_eq!(top_code(&again), "install_command_done", "{again}");
    assert_eq!(top_value(&again, "installation_changed"), &json!(false));
    assert_eq!(again["placed"], json!([]), "{again}");
    assert_eq!(programs(&prepared), [check]);
    assert_eq!(tree(&prepared.root), before);
}

// Every file put into the default vision root beforehand, and `--from` naming that folder itself: no
// file is placed or moved, and the section is written all the same: `vision_config` and
// `post_check` are the steps.
#[test]
fn p2_files_put_in_place_beforehand_are_checked_and_get_their_section() {
    let prepared = prepared("inplace");
    for pin in pins("cpu") {
        write_at(&prepared.vision, pin.path, pin.bytes);
    }

    let (placed, exit) = rescue_line(
        &prepared,
        "vision place",
        json!({"from": word(&prepared.vision), "provider": "cpu"}),
    );

    assert_eq!(exit, 0, "{placed}");
    assert_eq!(top_value(&placed, "installation_changed"), &json!(true));
    assert_eq!(placed["placed"], json!([]), "{placed}");
    assert_eq!(tree(&prepared.vision), pinned_tree("cpu"));
    assert_eq!(
        live_config(&prepared),
        with_section(&prepared, &cpu_section())
    );
    assert_eq!(
        prepared
            .host
            .log
            .borrow()
            .iter()
            .filter(|entry| entry.starts_with("step "))
            .count(),
        2
    );
}

// The live build's check-config refuses the configuration with the section, or is still running at
// its deadline. Each ends the command refused, its own reason, and everything is as before by itself:
// the live configuration never changed, its part set aside, the three placed files set aside, the
// operation ended, nothing for `next` to name; the check after the section never ran.
#[test]
fn p2_a_check_config_that_refuses_or_does_not_answer_takes_everything_back() {
    for (label, refusal) in [
        ("refuses", "config_refused_by_target"),
        ("stalls", "check_config_unanswered"),
    ] {
        let prepared = prepared(label);
        if label == "refuses" {
            prepared
                .host
                .programs
                .refuse_check_config
                .borrow_mut()
                .push("live".to_owned());
        } else {
            prepared
                .host
                .programs
                .stall
                .borrow_mut()
                .push("check-config");
        }

        let (refused, exit) = place(&prepared, json!({"provider": "cpu"}));

        assert_eq!(exit, 1, "{label}: {refused}");
        assert_eq!(top_code(&refused), "install_command_refused", "{refused}");
        assert_eq!(top_value(&refused, "operation"), "install_vision_place");
        assert_eq!(top_value(&refused, "install_refusal"), refusal, "{refused}");
        assert_eq!(refused["taken_back"], json!(true), "{refused}");
        assert_eq!(refused.get("next"), None, "{refused}");
        let aside = assert_taken_back(&prepared, &BTreeMap::new(), label);
        assert_eq!(aside, pinned_tree("cpu"), "{label}: nothing is deleted");
        assert_eq!(
            config_names(&prepared),
            [CONFIG.to_owned(), format!("{CONFIG}.abandoned-<ms>")],
            "{label}"
        );
        assert_eq!(
            refused["kept"].as_array().map(Vec::len),
            Some(LAST_FILE + 1),
            "{label}: {refused}"
        );
        assert!(
            programs(&prepared)
                .iter()
                .all(|program| !program.contains("vision check")),
            "{label}: {:?}",
            programs(&prepared)
        );
    }
}

// A vision root that holds another recognizer. Everything is placed and the section written, then the
// check finds the manifest's model of another identity: `post_check_failed` with what it read, and
// everything back by itself: the configuration byte for byte, the operation's own kept beside it, the
// other recognizer in its place again, the placed files set aside.
#[test]
fn p2_a_failed_check_after_the_section_takes_everything_back() {
    let prepared = prepared("unmatched");
    answers(&prepared, "cpu", &[], false);
    write_at(
        &prepared.vision,
        RECOGNIZER,
        b"a recognizer of another build",
    );
    let vision_before = tree(&prepared.vision);

    let (refused, exit) = place(&prepared, json!({"provider": "cpu"}));

    assert_eq!(exit, 1, "{refused}");
    assert_eq!(top_code(&refused), "install_command_refused", "{refused}");
    assert_eq!(
        top_value(&refused, "install_refusal"),
        "post_check_failed",
        "{refused}"
    );
    assert_eq!(
        refused["checks"]["failed"],
        json!(["vision_check"]),
        "{refused}"
    );
    assert_eq!(refused["taken_back"], json!(true), "{refused}");
    assert_eq!(refused.get("next"), None, "{refused}");
    let aside = assert_taken_back(&prepared, &vision_before, "unmatched");
    assert_eq!(aside, pinned_tree("cpu"));
    assert_eq!(
        config_names(&prepared),
        [CONFIG.to_owned(), format!("{CONFIG}.rolledback-<ms>")]
    );
    let ms = operation_of(&refused);
    let ms = ms.strip_prefix("op-").expect("an operation id");
    assert_eq!(
        fs::read(prepared.root.join(format!("{CONFIG}.rolledback-{ms}")))
            .expect("the operation's own configuration"),
        with_section(&prepared, &cpu_section())
    );
}

/// Where a test stops the placement: after its step `n`, or in its `vision_config` step between the
/// kept copy and the one rename, or between that rename and the record that the step is done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stop {
    After(usize),
    BeforeTheRename,
    AfterTheRename,
}

// A stop after each of the five steps, and inside the fourth with the kept copy written and the live
// file not yet replaced, or replaced and the step still recorded as started (the rename of the process
// that died right after it is done here, as it would have done it): the configuration is whole there,
// the one from before until the section went in and the one with it from then on, and the operation is
// unfinished, so that no watchdog and no start runs a Runtime on it. `op resume` ends it as if it had
// not stopped; on another root, `undo` puts everything back.
#[test]
fn p2_a_stop_on_the_way_leaves_a_whole_configuration_which_resume_finishes_and_undo_takes_back() {
    for stop in [
        Stop::After(1),
        Stop::After(2),
        Stop::After(LAST_FILE),
        Stop::BeforeTheRename,
        Stop::AfterTheRename,
        Stop::After(SECTION),
        Stop::After(CHECK),
    ] {
        for way in ["op resume", "undo"] {
            let label = format!("{stop:?}, {way}");
            let prepared = prepared("stopped");
            let in_place = match stop {
                Stop::After(step) => {
                    prepared.host.crash_after.set(Some(step));
                    step >= SECTION
                }
                Stop::BeforeTheRename | Stop::AfterTheRename => {
                    prepared.host.crash_between_renames.set(Some(SECTION));
                    stop == Stop::AfterTheRename
                }
            };

            let (stopped, exit) = place(&prepared, json!({"provider": "cpu"}));

            assert_eq!(exit, 2, "{label}: {stopped}");
            assert_eq!(
                top_code(&stopped),
                "install_operation_interrupted",
                "{label}: {stopped}"
            );
            let operation_id = operation_of(&stopped);
            assert_eq!(
                super::unfinished_operation(&prepared.root),
                Some(Some(operation_id.clone())),
                "{label}"
            );
            if stop == Stop::AfterTheRename {
                let ms = operation_id.strip_prefix("op-").expect("an operation id");
                fs::rename(
                    prepared.root.join(format!("{CONFIG}.new-{ms}.part")),
                    prepared.root.join(CONFIG),
                )
                .expect("the rename the operation was about to do");
            }
            let written = with_section(&prepared, &cpu_section());
            let whole = if in_place { &written } else { &prepared.config };
            assert_eq!(&live_config(&prepared), whole, "{label}");

            let (ended, exit) = rescue_line(&prepared, way, json!({"op": operation_id}));

            assert_eq!(exit, 0, "{label}: {ended}");
            assert_eq!(top_code(&ended), "install_command_done", "{label}: {ended}");
            if way == "undo" {
                assert_taken_back(&prepared, &BTreeMap::new(), &label);
            } else {
                assert_eq!(live_config(&prepared), written, "{label}");
                assert_eq!(tree(&prepared.vision), pinned_tree("cpu"), "{label}");
                assert_eq!(super::unfinished_operation(&prepared.root), None, "{label}");
            }
        }
    }
}

// The check after the section fails and the operation is stopped while it takes back, with the
// configuration back and the files still in place. It is unfinished; `op resume` takes the rest back
// and ends with the refusal the check had found, never as done, and asks the live build nothing again.
#[test]
fn p2_a_stop_while_taking_back_goes_on_taking_back() {
    let prepared = prepared("halfback");
    answers(&prepared, "cpu", &[], false);
    prepared.host.crash_after_undone.set(Some(SECTION));

    let (stopped, exit) = place(&prepared, json!({"provider": "cpu"}));

    assert_eq!(exit, 2, "{stopped}");
    assert_eq!(
        top_code(&stopped),
        "install_operation_interrupted",
        "{stopped}"
    );
    let operation_id = operation_of(&stopped);
    assert_eq!(
        super::unfinished_operation(&prepared.root),
        Some(Some(operation_id.clone()))
    );
    assert_eq!(live_config(&prepared), prepared.config);
    assert_eq!(tree(&prepared.vision), pinned_tree("cpu"));
    prepared.host.log.borrow_mut().clear();

    let (refused, exit) = rescue_line(&prepared, "op resume", json!({"op": operation_id}));

    assert_eq!(exit, 1, "{refused}");
    assert_eq!(top_code(&refused), "install_command_refused", "{refused}");
    assert_eq!(
        top_value(&refused, "install_refusal"),
        "post_check_failed",
        "{refused}"
    );
    assert_eq!(refused["taken_back"], json!(true), "{refused}");
    assert_eq!(
        refused["checks"]["failed"],
        json!(["vision_check"]),
        "{refused}"
    );
    assert_eq!(
        refused["kept"].as_array().map(Vec::len),
        Some(LAST_FILE + 1),
        "what the first run set aside too: {refused}"
    );
    let aside = assert_taken_back(&prepared, &BTreeMap::new(), "halfback");
    assert_eq!(aside, pinned_tree("cpu"));
    assert_eq!(programs(&prepared), Vec::<String>::new());
}

/// The outcome in `outcome`, or in a link below it, that refuses with `refusal`.
fn refusal_of<'a>(outcome: &'a Value, refusal: &str) -> Option<&'a Value> {
    if outcome["values"]["install_refusal"] == refusal {
        return Some(outcome);
    }
    outcome["causes"]
        .as_array()?
        .iter()
        .find_map(|link| refusal_of(link, refusal))
}

/// That `answered`, the line and exit code of `op resume`, leaves the operation to a person: it says
/// which file another hand changed, that nothing is taken back, and to resume once it is settled; that
/// hand's `config` and every placed file are in their places, and the operation is unfinished.
fn assert_left_to_a_person(
    prepared: &Prepared,
    answered: &(Value, u8),
    operation_id: &str,
    config: &[u8],
) {
    let (left, exit) = answered;
    assert_eq!(*exit, 2, "{left}");
    assert_eq!(top_code(left), "install_operation_interrupted", "{left}");
    let changed = refusal_of(&left["outcome"], "config_base_changed")
        .unwrap_or_else(|| panic!("it says the configuration was changed: {left}"));
    assert!(
        changed["values"]["path"]
            .as_str()
            .is_some_and(|path| path.ends_with(CONFIG)),
        "{left}"
    );
    assert_eq!(left["taken_back"], json!(false), "{left}");
    assert_eq!(
        left["next"],
        json!({"resume": ["op", "resume", operation_id]}),
        "{left}"
    );
    assert_eq!(live_config(prepared), config, "another hand's file stays");
    assert_eq!(tree(&prepared.vision), pinned_tree("cpu"), "no file moved");
    assert_eq!(
        super::unfinished_operation(&prepared.root),
        Some(Some(operation_id.to_owned()))
    );
}

// Stopped with the section in place, then the configuration changed by another hand, its section still
// there, and a check that fails (the manifest's model of another identity). `op resume` takes nothing
// back: the section would stay and name files that are gone, and no start would come up. It answers
// what the check read beside the change, and stays unfinished. With the operation's own version there
// again, `op resume` finds the same and takes everything back.
#[test]
fn p2_a_failed_check_leaves_all_to_a_person_when_another_hand_changed_the_configuration() {
    let prepared = prepared("held");
    prepared.host.crash_after.set(Some(SECTION));
    let (stopped, exit) = place(&prepared, json!({"provider": "cpu"}));
    assert_eq!(exit, 2, "{stopped}");
    let operation_id = operation_of(&stopped);
    let written = live_config(&prepared);
    assert_eq!(written, with_section(&prepared, &cpu_section()));
    let mut changed = written.clone();
    changed.extend_from_slice(b"\n");
    write_config(&prepared, &changed);
    answers(&prepared, "cpu", &[], false);

    let left = rescue_line(&prepared, "op resume", json!({"op": operation_id}));

    assert_left_to_a_person(&prepared, &left, &operation_id, &changed);
    let (left, _) = left;
    assert!(
        refusal_of(&left["outcome"], "post_check_failed").is_some(),
        "and what was found: {left}"
    );
    assert_eq!(left["checks"]["failed"], json!(["vision_check"]), "{left}");
    assert_eq!(
        config_names(&prepared),
        [CONFIG.to_owned(), format!("{CONFIG}.prev-<ms>")]
    );

    write_config(&prepared, &written);
    let (refused, exit) = rescue_line(&prepared, "op resume", json!({"op": operation_id}));
    assert_eq!(exit, 1, "{refused}");
    assert_eq!(
        top_value(&refused, "install_refusal"),
        "post_check_failed",
        "{refused}"
    );
    assert_eq!(refused["taken_back"], json!(true), "{refused}");
    let aside = assert_taken_back(&prepared, &BTreeMap::new(), "held");
    assert_eq!(aside, pinned_tree("cpu"));
}

// Stopped with the files placed and the section not written yet; a person then writes one by hand, which
// names the same files. `op resume` neither writes over that configuration nor takes the files from under
// it: it stays unfinished. With the section taken out again, `op resume` finishes the placement.
#[test]
fn p2_a_section_another_hand_wrote_keeps_the_files_it_may_name() {
    let prepared = prepared("by-hand");
    prepared.host.crash_after.set(Some(LAST_FILE));
    let (stopped, exit) = place(&prepared, json!({"provider": "cpu"}));
    assert_eq!(exit, 2, "{stopped}");
    let operation_id = operation_of(&stopped);
    assert_eq!(live_config(&prepared), prepared.config);
    let mut by_hand = with_section(&prepared, &cpu_section());
    by_hand.extend_from_slice(b"\n");
    write_config(&prepared, &by_hand);

    let left = rescue_line(&prepared, "op resume", json!({"op": operation_id}));

    assert_left_to_a_person(&prepared, &left, &operation_id, &by_hand);

    write_config(&prepared, &prepared.config);
    let (ended, exit) = rescue_line(&prepared, "op resume", json!({"op": operation_id}));
    assert_eq!(exit, 0, "{ended}");
    assert_eq!(
        live_config(&prepared),
        with_section(&prepared, &cpu_section())
    );
    assert_eq!(tree(&prepared.vision), pinned_tree("cpu"));
    assert_eq!(super::unfinished_operation(&prepared.root), None);
}

// Another hand changes the configuration, which has no section, while check-config judges the version with
// one: in the first run, and in an `op resume` of a placement stopped with the copy of the version from
// before kept already, where nothing else would look at the live file again. Its change is never written
// over: the command ends `config_base_changed`, the placed files set aside, that hand's file in place.
#[test]
fn p2_a_configuration_changed_while_it_is_checked_is_never_written_over() {
    for (label, copy_kept) in [("first-run", false), ("resumed", true)] {
        let mut prepared = prepared(label);
        let mut operation_id = None;
        if copy_kept {
            prepared.host.crash_between_renames.set(Some(SECTION));
            let (stopped, exit) = place(&prepared, json!({"provider": "cpu"}));
            assert_eq!(exit, 2, "{label}: {stopped}");
            operation_id = Some(operation_of(&stopped));
        }
        let mut changed = prepared.config.clone();
        changed.extend_from_slice(b"\n");
        let (live, bytes) = (prepared.root.join(CONFIG), changed.clone());
        prepared
            .host
            .programs
            .on_check_config
            .replace(Some(Box::new(move || {
                fs::write(&live, &bytes).expect("another hand's change");
            })));

        let (refused, exit) = match operation_id {
            Some(operation_id) => rescue_line(&prepared, "op resume", json!({"op": operation_id})),
            None => place(&prepared, json!({"provider": "cpu"})),
        };

        assert_eq!(exit, 1, "{label}: {refused}");
        assert_eq!(
            top_value(&refused, "install_refusal"),
            "config_base_changed",
            "{label}: {refused}"
        );
        assert_eq!(refused["taken_back"], json!(true), "{label}: {refused}");
        // The configuration is that hand's now.
        prepared.config = changed;
        let aside = assert_taken_back(&prepared, &BTreeMap::new(), label);
        assert_eq!(aside, pinned_tree("cpu"), "{label}");
    }
}

// A finished placement. With the configuration changed by another hand since, `undo` is refused
// `config_base_changed` naming it and moves nothing: its section may name the files. With the
// operation's own version there again it puts the one from before back and sets the files aside.
#[test]
fn p2_undo_puts_the_configuration_back_and_refuses_one_another_hand_changed() {
    let prepared = prepared("undone");
    let (placed, exit) = place(&prepared, json!({"provider": "cpu"}));
    assert_eq!(exit, 0, "{placed}");
    let operation_id = operation_of(&placed);
    let written = live_config(&prepared);
    let mut changed = written.clone();
    changed.extend_from_slice(b"\n");
    fs::write(prepared.root.join(CONFIG), &changed).expect("another hand's change");
    let before = tree(&prepared.root);

    let (refused, exit) = rescue_line(&prepared, "undo", json!({"op": operation_id}));

    assert_eq!(exit, 1, "{refused}");
    assert_eq!(
        top_value(&refused, "install_refusal"),
        "config_base_changed",
        "{refused}"
    );
    assert_eq!(top_value(&refused, "operation"), "install_undo");
    assert_eq!(tree(&prepared.root), before, "nothing moved");

    fs::write(prepared.root.join(CONFIG), &written).expect("the operation's version again");
    let (undone, exit) = rescue_line(&prepared, "undo", json!({"op": operation_id}));
    assert_eq!(exit, 0, "{undone}");
    assert_eq!(top_code(&undone), "install_command_done", "{undone}");
    let aside = assert_taken_back(&prepared, &BTreeMap::new(), "undone");
    assert_eq!(aside, pinned_tree("cpu"));
}

// A configuration a person laid out by hand: members in an order of their own, several on a line, a list
// within one, tabs; once with CRLF line ends, once with a byte order mark and LF. The whole file is laid
// out anew with the section its last member: every value as it was and every member in its order, at each
// level, the line ends the ones it had, no byte order mark. The version from before is kept byte for byte,
// and `undo` puts exactly those bytes back.
#[test]
fn p2_a_configuration_laid_out_by_hand_keeps_its_values_its_order_and_its_line_ends() {
    for (label, mark, line_end) in [("crlf", "", "\r\n"), ("marked", "\u{feff}", "\n")] {
        let mut prepared = prepared(label);
        let text = [
            format!("{mark}{{ \"secret_fingerprint_salt\": \"{SALT}\","),
            "\t\"bind_host\":\"127.0.0.1\", \"instances\": [ ],".to_owned(),
            "    \"neutral\": {\"second\": [3, 1, 2.5], \"first\": null},".to_owned(),
            format!("  \"state_root\": {},", json!(prepared.state_root)),
            "  \"schema_version\": \"actingcommand.actingd.config.v1\" }".to_owned(),
        ]
        .join(line_end);
        prepared.config = text.into_bytes();
        write_config(&prepared, &prepared.config);

        let (placed, exit) = place(&prepared, json!({"provider": "cpu"}));

        assert_eq!(exit, 0, "{label}: {placed}");
        let written = live_config(&prepared);
        let expected = String::from_utf8(with_section(&prepared, &cpu_section()))
            .expect("JSON")
            .replace('\n', line_end);
        assert_eq!(
            String::from_utf8_lossy(&written),
            expected,
            "{label}: one layout, the line ends it had and no mark"
        );
        let mut after = parsed(&written);
        let section = after
            .as_object_mut()
            .and_then(|members| members.shift_remove("vision"));
        assert_eq!(section, Some(cpu_section()), "{label}");
        // As text, which holds the order of the members too.
        assert_eq!(
            after.to_string(),
            parsed(&prepared.config).to_string(),
            "{label}"
        );
        let operation_id = operation_of(&placed);
        let ms = operation_id.strip_prefix("op-").expect("an operation id");
        assert_eq!(
            fs::read(prepared.root.join(format!("{CONFIG}.prev-{ms}"))).expect("the kept copy"),
            prepared.config,
            "{label}"
        );

        let (undone, exit) = rescue_line(&prepared, "undo", json!({"op": operation_id}));
        assert_eq!(exit, 0, "{label}: {undone}");
        assert_eq!(live_config(&prepared), prepared.config, "{label}");
    }
}

/// The access of the live configuration and of every file beside it that begins with its name.
fn accesses(root: &Path) -> BTreeMap<String, FileAccess> {
    fs::read_dir(root)
        .expect("the root")
        .map(|entry| entry.expect("an entry"))
        .map(|entry| {
            (
                entry.file_name().to_string_lossy().into_owned(),
                entry.path(),
            )
        })
        .filter(|(name, _)| name.starts_with(CONFIG))
        .map(|(name, path)| {
            let access = fs::File::open(&path)
                .and_then(|file| file_access::access_of(&file))
                .expect("the access of a file this user may read");
            (name, access)
        })
        .collect()
}

// A configuration a person let one user alone open, in a folder that hands down more. Every file the
// placement makes of it has its access and not the folder's: the part check-config judges, the live file
// with the section and the kept version from before; after `undo`, the version put back and the copy of
// the operation's own.
#[test]
fn p2_no_copy_of_the_configuration_is_open_to_more_than_a_person_let_it_be() {
    let prepared = prepared("tightened");
    let handed_down = accesses(&prepared.root);
    let one_user = file_access::only_the_current_user().expect("an access for one user");
    file_access::create_with_access(&prepared.root.join(CONFIG), &one_user)
        .and_then(|mut file| file.write_all(&prepared.config))
        .expect("the configuration, for one user");
    let tight = accesses(&prepared.root)
        .remove(CONFIG)
        .expect("the live configuration");
    assert_ne!(handed_down.get(CONFIG), Some(&tight));
    let assert_tight = |found: &BTreeMap<String, FileAccess>, count: usize| {
        assert_eq!(found.len(), count, "{:?}", found.keys());
        for (name, access) in found {
            assert_eq!(access, &tight, "{name}");
        }
    };
    let at_check = Rc::new(RefCell::new(BTreeMap::new()));
    let (seen, root) = (Rc::clone(&at_check), prepared.root.clone());
    prepared
        .host
        .programs
        .on_check_config
        .replace(Some(Box::new(move || {
            seen.replace(accesses(&root));
        })));

    let (placed, exit) = place(&prepared, json!({"provider": "cpu"}));

    assert_eq!(exit, 0, "{placed}");
    assert_tight(&at_check.borrow(), 2);
    assert_eq!(
        config_names(&prepared),
        [CONFIG.to_owned(), format!("{CONFIG}.prev-<ms>")]
    );
    assert_tight(&accesses(&prepared.root), 2);

    let undo = json!({"op": operation_of(&placed)});
    let (undone, exit) = rescue_line(&prepared, "undo", undo);
    assert_eq!(exit, 0, "{undone}");
    assert_eq!(live_config(&prepared), prepared.config);
    assert_eq!(
        config_names(&prepared),
        [CONFIG.to_owned(), format!("{CONFIG}.rolledback-<ms>")]
    );
    assert_tight(&accesses(&prepared.root), 2);
}

// `directml`, whose section must name its adapter. The live build is asked for its adapters with the
// manifest. One usable: it is named without being asked for. Two usable: refused before anything is
// written, `--directml-device` `required`, the answer's `adapters` the ones to choose from; the one
// then given is named, in lowercase. One that no section can name is `unusable`, and one beside
// `cpu` is `conflicting`, each with nothing written.
#[test]
fn p2_directml_names_the_one_usable_adapter_or_the_one_given_and_else_refuses() {
    let section = |identity: &str| json!({"execution_provider": "directml", "directml_device": {"expected_identity": identity}});
    let one = prepared("one-card");
    answers(
        &one,
        "directml",
        &[adapter(0, CARD, true), adapter(1, OTHER_CARD, false)],
        true,
    );
    let (placed, exit) = place(&one, json!({"provider": "directml"}));
    assert_eq!(exit, 0, "{placed}");
    assert_eq!(live_config(&one), with_section(&one, &section(CARD)));
    assert_eq!(tree(&one.vision), pinned_tree("directml"));
    assert_eq!(
        programs(&one)[0],
        "live actingcommand-actingd.exe vision manifest --provider directml --adapters"
    );

    let two = prepared("two-cards");
    let cards = [adapter(0, CARD, true), adapter(1, OTHER_CARD, true)];
    answers(&two, "directml", &cards, true);
    let before = tree(&two.root);
    for (more, problem) in [
        (json!({"provider": "directml"}), "required"),
        (
            json!({"provider": "directml", "directml_device": "dxgi-pci:0fed:0001:00000000:00"}),
            "unusable",
        ),
        (
            json!({"provider": "cpu", "directml_device": CARD}),
            "conflicting",
        ),
    ] {
        let (refused, exit) = place(&two, more);
        assert_ne!(exit, 0, "{problem}: {refused}");
        assert_eq!(top_code(&refused), "actingctl_usage_invalid", "{refused}");
        assert_eq!(top_value(&refused, "argument"), "--directml-device");
        assert_eq!(
            top_value(&refused, "argument_problem"),
            problem,
            "{refused}"
        );
        if problem != "conflicting" {
            assert_eq!(refused["adapters"], json!(cards), "{problem}: {refused}");
        }
        assert_eq!(tree(&two.root), before, "{problem}: nothing written");
    }

    let (placed, exit) = place(
        &two,
        json!({"provider": "directml", "directml_device": OTHER_CARD.to_ascii_uppercase()}),
    );
    assert_eq!(exit, 0, "{placed}");
    assert_eq!(live_config(&two), with_section(&two, &section(OTHER_CARD)));
}

// A configuration that has the section, its vision root complete: `--provider cpu`, which agrees with
// it, answers byte for byte what the row answers without it; `directml` refuses naming `--provider` and
// the provider the section names; the live build is asked for its check alone each time, as before, and
// nothing is written. And without a section and without a provider, actingd's refusal is the row's, as
// before, with nothing written; `next` is the same row with each provider, which would write the section.
#[test]
fn p2_a_configuration_with_a_section_is_placed_for_as_before() {
    let prepared = prepared("configured");
    fs::write(
        prepared.root.join(CONFIG),
        with_section(&prepared, &cpu_section()),
    )
    .expect("a configuration with the section");
    for pin in pins("cpu") {
        write_at(&prepared.vision, pin.path, pin.bytes);
    }
    let before = tree(&prepared.root);

    let (plain, exit) = place(&prepared, json!({}));
    assert_eq!(exit, 0, "{plain}");
    assert_eq!(top_value(&plain, "installation_changed"), &json!(false));
    let (agreeing, exit) = place(&prepared, json!({"provider": "cpu"}));
    assert_eq!(exit, 0, "{agreeing}");
    assert_eq!(agreeing, plain);
    let (refused, exit) = place(&prepared, json!({"provider": "directml"}));
    assert_ne!(exit, 0, "{refused}");
    assert_eq!(top_code(&refused), "actingctl_usage_invalid", "{refused}");
    assert_eq!(top_value(&refused, "argument"), "--provider");
    assert_eq!(top_value(&refused, "argument_problem"), "unusable");
    assert_eq!(refused["provider"], "cpu", "the section's: {refused}");
    let ran = programs(&prepared);
    assert_eq!(ran.len(), 3, "{ran:?}");
    assert!(
        ran.iter().all(|program| program.contains(" vision check ")),
        "{ran:?}"
    );
    assert_eq!(tree(&prepared.root), before);

    let unasked = self::prepared("unasked");
    unasked.host.programs.vision.borrow_mut().insert(
        "check".to_owned(),
        (
            1,
            json!({
                "schema_version": "actingcommand.actingd.vision.v1",
                "outcome": {"schema_version": "actingcommand.outcome.v1",
                    "code": "vision_config_invalid", "category": "error",
                    "values": {"stage": "config_vision"}},
            }),
        ),
    );
    let before = tree(&unasked.root);
    let (refused, exit) = place(&unasked, json!({}));
    assert_eq!(exit, 1, "{refused}");
    assert_eq!(
        top_value(&refused, "install_refusal"),
        "vision_root_unresolved",
        "{refused}"
    );
    let from = super::files::plain(&canonical(&unasked.from));
    let with = |provider: &str| json!(["vision", "place", "--from", from, "--provider", provider]);
    assert_eq!(
        refused["next"],
        json!({"cpu": with("cpu"), "directml": with("directml")}),
        "{refused}"
    );
    assert_eq!(tree(&unasked.root), before);
}

// A configuration that has the section and an empty vision root, whose check finds every file missing
// until the last is placed. On two roots alike, one given `--provider cpu`, which agrees, and one not: the
// same files placed, the same answer, journal and programs, and the configuration untouched, with no
// `vision_config` step and no file beside it.
#[test]
fn p2_a_provider_that_agrees_places_the_files_as_without_it() {
    let placed_with = |more: Value| {
        let prepared = prepared("agreeing");
        let config = with_section(&prepared, &cpu_section());
        write_config(&prepared, &config);
        let in_place = check_line(&prepared, "cpu", "ok", true);
        let vision = Rc::clone(&prepared.host.programs.vision);
        vision.borrow_mut().insert(
            "check".to_owned(),
            (0, check_line(&prepared, "cpu", "missing", false)),
        );
        prepared.host.on_step.replace(Some(Box::new(move |step| {
            if step == LAST_FILE {
                vision
                    .borrow_mut()
                    .insert("check".to_owned(), (0, in_place.clone()));
            }
        })));

        let (placed, exit) = place(&prepared, more);

        assert_eq!(exit, 0, "{placed}");
        assert_eq!(top_value(&placed, "installation_changed"), &json!(true));
        assert_eq!(
            placed["placed"].as_array().map(Vec::len),
            Some(LAST_FILE),
            "{placed}"
        );
        assert_eq!(tree(&prepared.vision), pinned_tree("cpu"));
        assert_eq!(live_config(&prepared), config, "the configuration stays");
        assert_eq!(config_names(&prepared), [CONFIG.to_owned()]);
        let operation_id = operation_of(&placed);
        let journal = fs::read_to_string(
            prepared
                .root
                .join("install")
                .join("operations")
                .join(format!("{operation_id}.json")),
        )
        .expect("the journal");
        assert!(!journal.contains("vision_config"), "{journal}");
        // Each root lies in a temporary folder of its own, which its configuration names too.
        let folder = super::files::plain(&canonical(prepared.temp.path()));
        let sha256 = sha256_hex(&config);
        let neutral = |text: &str| {
            text.replace(&folder.replace('\\', "\\\\"), "<folder>")
                .replace(&folder, "<folder>")
                .replace(&sha256, "<config>")
        };
        let ran = prepared.host.log.borrow().join("\n");
        [
            neutral(&placed.to_string()),
            neutral(&journal),
            neutral(&ran),
        ]
    };

    assert_eq!(
        placed_with(json!({"provider": "cpu"})),
        placed_with(json!({}))
    );
}

// Each refused with the whole root byte for byte as before, its configuration and its installer
// folder too: a file of the manifest missing below `--from` (`vision_source_invalid` naming it), a
// Runtime running under the root (`runtime_running`), and a live build that answers no manifest
// (`vision_report_unanswered`).
#[test]
fn p2_a_refusal_before_the_operation_writes_nothing() {
    let assert_refused = |prepared: &Prepared, provider: &str, refusal: &str| {
        let before = tree(&prepared.root);
        let (refused, exit) = place(prepared, json!({"provider": provider}));
        assert_eq!(exit, 1, "{refusal}: {refused}");
        assert_eq!(top_code(&refused), "install_command_refused", "{refused}");
        assert_eq!(top_value(&refused, "install_refusal"), refusal, "{refused}");
        assert_eq!(tree(&prepared.root), before, "{refusal}");
        refused
    };

    let source = prepared("source");
    answers(&source, "directml", &[adapter(0, CARD, true)], true);
    fs::rename(
        source.from.join("ort").join("DirectML.dll"),
        source.from.join("ort").join("elsewhere.dll"),
    )
    .expect("the library is not where the manifest names it");
    let refused = assert_refused(&source, "directml", "vision_source_invalid");
    assert_eq!(refused["source"]["vision_root_path"], GPU, "{refused}");
    assert_eq!(refused["source"]["state"], "missing", "{refused}");

    let running = prepared("running");
    running.host.runtime.running.set(true);
    assert_refused(&running, "cpu", "runtime_running");

    let unanswered = prepared("unanswered");
    unanswered
        .host
        .programs
        .vision
        .borrow_mut()
        .remove("manifest");
    assert_refused(&unanswered, "cpu", "vision_report_unanswered");
}
