// SPDX-License-Identifier: AGPL-3.0-only

// External runners R1 (`contracts/runtime-config.md`, "External runners", *One copy, one
// application*; `actingd-config` revision 71; the owner's direction of 12-27 that an external
// program is only ever attached to a configured application, and one copy of it to one at most): the
// members `kind`, `home` and `instance` of a runner of `external_runners`.
//
// The configurations have the production's shape: two applications, one on an emulator and one on a
// phone, and a registration written before the revision, with none of the three members, whose
// program is a small host that several registrations start and whose engine is another folder, told
// to it by an argument. A start and check-config assemble the same way, and each refusal is asked of
// both.
//
// - a1: the registration of before is read, attached to nothing and named by one note of
//   check-config and one line of a start; its arguments are what they were.
// - a2: two registrations of one folder are refused `runner_home_shared` however the second writes
//   it (case, a trailing separator, `/`, `\\?\`, a `.`, a folder in it, the folder around it) and
//   whatever identifier and kind it has, and so are two of which one registers a file in the
//   other's folder; two folders are two copies, though one host program starts both.
// - a3: what an attached registration needs: a folder, which holds its program or is named by an
//   argument (`{home}`, which a start of the program fills), an application of the configuration,
//   and to be the only one of its kind there.
// - a4: two folders that became one on the disk after both were written, and one that is gone, set
//   those registrations aside; the start goes on and a third registration stays available. External
//   runners R2: the recheck before a start of a program refuses the two and passes the third.
// - a5: the record of the section carries the three members and reads back the same; without the
//   section nothing of the configuration differs.
// - a6: on a running host, the registration of before starts, is attached by an applied file
//   without a restart, and the candidates that break a rule are refused by the dry run.
// - a7 (fix round 1 of R2): an argument of an attached registration that names another's folder, or
//   a path in it, makes the two one copy, by what is written and by what the disk says later; one
//   that names no folder of another does not.
//
// Every folder and file is made by the test in its own temporary folder; nothing of them is started.
// The ids, names and the phone's key are made up; no device is touched.

use super::device_binding::write_private_file_for_test;
use super::*;
use crate::gate_513_b1_1b::{
    LIVE, entry, file, file_state, instance_id, problem, start_from_file, write,
};
use actingcommand_contract::outcome::{Category, CauseRelation};
use actingcommand_contract::{
    CONFIG_PARAMETERS_FACT_PREFIX, FactScalar, FactValue, InstanceChangeKind,
};
use actingcommand_runtime_config::{
    ConfigCode, EXTERNAL_RUNNERS, EffectiveConfig, ExternalRunners,
};
use actingcommand_runtime_host::codes::InstanceChangeProblem;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::process::Command;
use tempfile::TempDir;

const EMULATOR: &str = "neutral.r1-emulator";
const PHONE: &str = "neutral.r1-phone";
/// What the packages' external steps name, and the identifier of the registration of before.
const ENGINE: &str = "engine_a";
/// A second registration's identifier.
const SECOND: &str = "engine_b";
/// The host program every registration here starts.
const HOST_BYTES: &[u8] = b"a made-up host program";
/// The phone's key the private file holds, made under the installation's own secret.
const KEY: &str = "sha256:4790f3000000000000000000000000000000000000000000000000000000f3a1";

/// The folder `name` of `root`, made.
fn folder(root: &TempDir, name: &str) -> PathBuf {
    let folder = root.path().join(name);
    fs::create_dir_all(&folder).expect("the folder");
    folder
}

fn text(path: &Path) -> &str {
    path.to_str().expect("a UTF-8 path")
}

/// The host program, below `root`, written.
fn host_program(root: &TempDir) -> PathBuf {
    let program = folder(root, "host").join("runner.exe");
    fs::write(&program, HOST_BYTES).expect("write the host program");
    program
}

/// A temporary folder that holds the private file binding the phone.
fn machine() -> TempDir {
    let root = TempDir::new().expect("tempdir");
    write_private_file_for_test(
        root.path(),
        &serde_json::to_vec(&json!({
            "schema": "actingcommand.device-bindings.v2",
            "bindings": [{
                "alias": PHONE,
                "system": "ios",
                "device_key": KEY,
                "bound_at_unix_ms": 1_700_000_000_479_u64,
                "bound_via": "cli"
            }]
        }))
        .expect("the private file"),
    );
    root
}

/// The registration of before: none of the three members, the engine's folder told by an argument.
fn before(root: &TempDir) -> Value {
    json!({
        "program": host_program(root),
        "sha256": format!("{:x}", Sha256::digest(HOST_BYTES)),
        "args": ["--engine", folder(root, "engine-a")],
        "max_ms": 900_000,
        "device_access": "lent",
        "label": "Engine A",
    })
}

/// A registration of the engine at `home` attached to `alias`.
fn attached(root: &TempDir, home: &str, alias: &str) -> Value {
    json!({
        "kind": ENGINE,
        "home": home,
        "instance": alias,
        "program": host_program(root),
        "args": ["--engine", "{home}"],
        "max_ms": 900_000,
        "device_access": "lent",
    })
}

/// `runner` with `member` as `value`.
fn with(mut runner: Value, member: &str, value: Value) -> Value {
    runner[member] = value;
    runner
}

/// `runner` without `member`.
fn without(mut runner: Value, member: &str) -> Value {
    runner
        .as_object_mut()
        .and_then(|members| members.remove(member))
        .expect("the member was written");
    runner
}

/// The configuration of the two applications, of these ids, with this `external_runners`.
fn configured(root: &TempDir, ids: [InstanceId; 2], section: Option<&Value>) -> Value {
    let mut config = json!({
        "schema_version": CONFIG_SCHEMA_VERSION,
        "state_root": root.path(),
        "bind_host": "127.0.0.1",
        "bind_port": 0,
        "secret_fingerprint_salt": "0123456789abcdef",
        "instances": [
            {
                "alias": EMULATOR,
                "instance_id": ids[0],
                "application_id": "neutral.application",
                "adb_path": root.path().join("missing-adb.exe"),
                "connect": false, "host": "127.0.0.1", "port": 16384,
                "touch_backend": "adb_shell_input",
                "capture_backend": "adb"
            },
            {
                "alias": PHONE,
                "instance_id": ids[1],
                "application_id": "neutral.application",
                "device": {"kind": "handset", "system": "ios"}
            }
        ]
    });
    if let Some(section) = section {
        config[EXTERNAL_RUNNERS] = section.clone();
    }
    config
}

/// The start's assembly of `config`.
fn assembled(config: Value) -> Result<RuntimeAssembly, (Code, Outcome)> {
    serde_json::from_value::<ActingdConfigFile>(config)
        .expect("typed config")
        .assemble_or_refusal()
}

/// The start's assembly of the two applications with `section`, which it takes.
fn started(root: &TempDir, section: &Value) -> RuntimeAssembly {
    assembled(configured(
        root,
        [instance_id(), instance_id()],
        Some(section),
    ))
    .unwrap_or_else(|(code, outcome)| panic!("{section} assembles: {code:?} {outcome:?}"))
}

/// check-config of the two applications with `section`: what it answers, passed or refused.
fn check_config(root: &TempDir, section: Option<&Value>) -> Result<Outcome, Outcome> {
    let path = root.path().join("actingd.config.json");
    let config = configured(root, [instance_id(), instance_id()], section);
    fs::write(
        &path,
        serde_json::to_vec(&config).expect("the configuration JSON"),
    )
    .expect("write the configuration");
    crate::check_config::run(vec![
        OsString::from("check-config"),
        OsString::from("--config"),
        path.into_os_string(),
    ])
    .map(|reported| reported.outcome)
    .map_err(|error| error.outcome())
}

/// What a passed check-config noted with `code`, in order.
fn noted(passed: &Outcome, code: ConfigCode) -> Vec<Outcome> {
    passed
        .causes()
        .iter()
        .filter(|link| link.relation().as_str() == CauseRelation::Note.as_str())
        .map(|link| link.outcome().clone())
        .filter(|note| note.is(code))
        .collect()
}

/// The runners in effect once a start assembled them.
fn in_effect(assembly: &RuntimeAssembly) -> ExternalRunners {
    EffectiveConfig::from_manifest(&assembly.manifest)
        .and_then(|effective| effective.external_runners())
        .expect("the section in effect")
}

/// Asserts that a start and check-config refuse `section` alike, as `config_value_invalid` of the
/// key with the values `expected` beside it, and that neither names a path.
fn refused(root: &TempDir, section: &Value, expected: Value) {
    let Err((code, start)) = assembled(configured(
        root,
        [instance_id(), instance_id()],
        Some(section),
    )) else {
        panic!("{section} is refused");
    };
    assert_eq!(code, ConfigCode::ConfigValueInvalid.code(), "{section}");
    let mut values = expected;
    values["config_key"] = json!(EXTERNAL_RUNNERS);
    assert_eq!(Value::Object(start.values().clone()), values, "{section}");

    let checked = check_config(root, Some(section)).expect_err("check-config refuses it too");
    assert!(checked.is(ConfigCode::ConfigValueInvalid), "{checked:?}");
    for (name, value) in values.as_object().expect("the values") {
        assert_eq!(checked.value(name), Some(value), "{section}: {name}");
    }
    let shown = format!("{start:?} {checked:?}");
    let own = root.path().file_name().expect("the folder's name");
    assert!(
        !shown.contains(own.to_string_lossy().as_ref()),
        "no path in {shown}"
    );
}

/// Makes `link` a junction to the folder `target`.
fn junction(link: &Path, target: &Path) {
    let made = Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .output()
        .expect("run mklink");
    assert!(
        made.status.success(),
        "make the junction: {}",
        String::from_utf8_lossy(&made.stderr)
    );
}

/// The section a list of configuration facts records, from the value of its row.
fn recorded(value: &FactValue) -> Option<Value> {
    let FactValue::RecordList(rows) = value else {
        panic!("the parameters are rows: {value:?}");
    };
    let named = FactScalar::String(EXTERNAL_RUNNERS.to_owned());
    match rows
        .iter()
        .find(|row| row.get("key") == Some(&named))?
        .get("value")
    {
        Some(FactScalar::String(text)) => {
            Some(serde_json::from_str(text).expect("the section's JSON"))
        }
        other => panic!("the row holds the section's text: {other:?}"),
    }
}

/// The key of the fact that records the top-level parameters.
fn top_level() -> String {
    format!("{CONFIG_PARAMETERS_FACT_PREFIX}top_level")
}

// a1.
#[test]
fn external_r1_a_registration_of_before_is_attached_to_nothing_and_named() {
    let root = machine();
    let section = json!({ ENGINE: before(&root) });
    let assembly = started(&root, &section);
    let [note] = assembly.external_runners_unattached.as_slice() else {
        panic!("one note: {:?}", assembly.external_runners_unattached);
    };
    assert!(note.is(ConfigCode::ExternalRunnerNotAttached), "{note:?}");
    assert_eq!(note.category(), Category::Info);
    assert_eq!(
        Value::Object(note.values().clone()),
        json!({"external_runner": ENGINE})
    );
    assert!(assembly.external_runners_unavailable.is_empty());

    let runners = in_effect(&assembly);
    let runner = runners.get(ENGINE).expect("the registration");
    assert_eq!(runner.kind, ENGINE, "its own identifier");
    assert_eq!(runner.home, None);
    assert_eq!(runner.instance, None);
    assert_eq!(runners.unattached().count(), 1);
    for alias in [EMULATOR, PHONE] {
        assert!(runners.attached(ENGINE, alias).is_none(), "{alias}");
        assert_eq!(runners.attached_to(alias).count(), 0, "{alias}");
    }
    let verified = runners.recheck(ENGINE).expect("its program is as written");
    assert_eq!(json!(verified.args()), section[ENGINE]["args"]);
    drop(verified);

    let passed = check_config(&root, Some(&section))
        .unwrap_or_else(|refused| panic!("check-config passes: {refused:?}"));
    assert_eq!(
        noted(&passed, ConfigCode::ExternalRunnerNotAttached),
        std::slice::from_ref(note)
    );
    // One attached is not named.
    let home = folder(&root, "engine-a");
    let section = json!({ ENGINE: attached(&root, text(&home), EMULATOR) });
    let assembly = started(&root, &section);
    assert!(assembly.external_runners_unattached.is_empty());
}

// a2, the folder: the second registration has another identifier each time and is of another
// application; the last three have another kind, a first registration attached to nothing, and
// neither attached.
#[test]
fn external_r1_one_folder_is_registered_once_however_it_is_written() {
    let root = machine();
    let home = folder(&root, "engine-a");
    let home = text(&home);
    let shared = json!({
        "config_value_problem": "runner_home_shared",
        "external_runner": SECOND,
        "alias": EMULATOR,
        "keys": ["external_runners.engine_a"],
    });
    let forward = home.replace('\\', "/");
    for spelled in [
        home.to_owned(),
        home.to_uppercase(),
        format!("{home}\\"),
        forward.clone(),
        format!("{forward}/"),
        format!(r"\\?\{home}"),
        home.replace("engine-a", r".\engine-a"),
        // A folder in it, and the one around it.
        format!(r"{home}\plugins"),
        text(root.path()).to_owned(),
    ] {
        let section = json!({
            ENGINE: attached(&root, home, EMULATOR),
            SECOND: attached(&root, &spelled, PHONE),
        });
        refused(&root, &section, shared.clone());
    }

    let other_kind = with(attached(&root, home, PHONE), "kind", json!("engine_z"));
    refused(
        &root,
        &json!({ ENGINE: attached(&root, home, EMULATOR), SECOND: other_kind }),
        shared.clone(),
    );
    let of_nobody = without(shared, "alias");
    let nobodys = without(attached(&root, home, EMULATOR), "instance");
    refused(
        &root,
        &json!({ ENGINE: nobodys, SECOND: attached(&root, home, PHONE) }),
        of_nobody.clone(),
    );
    refused(
        &root,
        &json!({ ENGINE: nobodys, SECOND: nobodys }),
        of_nobody,
    );
}

// a2, the files: a program or a file of one registration in the other's folder is that copy too, a
// registration of before among them; and two folders, the name of one the beginning of the other's,
// are two copies, each application with its own.
#[test]
fn external_r1_a_file_in_anothers_folder_is_that_copy_and_two_folders_are_two() {
    let root = machine();
    let (one, two) = (folder(&root, "engine-a"), folder(&root, "engine-a-2"));
    let (one, two) = (text(&one), text(&two));
    let inside = Path::new(one).join("runner.exe");
    fs::write(&inside, HOST_BYTES).expect("write the program in the folder");
    let first = attached(&root, one, EMULATOR);
    let shared = json!({
        "config_value_problem": "runner_home_shared",
        "external_runner": SECOND,
        "alias": EMULATOR,
        "keys": ["external_runners.engine_a"],
    });
    let own = attached(&root, two, PHONE);
    for second in [
        with(own.clone(), "program", json!(inside)),
        with(own.clone(), "files", json!([{ "path": inside }])),
        with(before(&root), "files", json!([{ "path": inside }])),
    ] {
        refused(
            &root,
            &json!({ ENGINE: first, SECOND: second }),
            shared.clone(),
        );
    }

    let assembly = started(&root, &json!({ ENGINE: first, SECOND: own }));
    assert!(assembly.external_runners_unattached.is_empty());
    assert!(assembly.external_runners_unavailable.is_empty());
    let runners = in_effect(&assembly);
    for (alias, id, home) in [(EMULATOR, ENGINE, one), (PHONE, SECOND, two)] {
        let runner = runners.attached(ENGINE, alias).expect("its own copy");
        assert_eq!(runner.id, id);
        assert_eq!(runner.home.as_deref(), Some(Path::new(home)));
        let ids = runners
            .attached_to(alias)
            .map(|runner| runner.id.as_str())
            .collect::<Vec<_>>();
        assert_eq!(ids, [id], "{alias}");
    }
    assert!(runners.attached(SECOND, PHONE).is_none(), "a kind, no id");
}

// a3, the folder: `home` is there, holds the program or is named by `{home}`, and is a folder's
// absolute path on a drive.
#[test]
fn external_r1_an_attached_registration_names_the_folder_its_program_is_of() {
    let root = machine();
    let home = folder(&root, "engine-a");
    let home = text(&home);
    let whole = attached(&root, home, EMULATOR);
    let problem = |word: &str| json!({ "config_value_problem": word, "external_runner": ENGINE });

    // The folder left out, and one nothing ties to the program.
    refused(
        &root,
        &json!({ ENGINE: without(whole.clone(), "home") }),
        problem("required_missing"),
    );
    let untied = with(whole.clone(), "args", json!(["--engine", home]));
    refused(
        &root,
        &json!({ ENGINE: untied }),
        problem("required_missing"),
    );
    // It is no mistake of one attached to nothing.
    started(&root, &json!({ ENGINE: without(untied, "instance") }));

    // The program in the folder, no argument naming it.
    let inside = Path::new(home).join("runner.exe");
    fs::write(&inside, HOST_BYTES).expect("write the program in the folder");
    let held = with(without(whole.clone(), "args"), "program", json!(inside));
    let runners = in_effect(&started(&root, &json!({ ENGINE: held })));
    let verified = runners.recheck(ENGINE).expect("the program is there");
    assert!(verified.args().is_empty());
    drop(verified);

    // An argument naming the folder, more than once and inside a longer text: a start of the program
    // is given it filled, and the section in effect keeps it as written.
    let args = json!(["--engine={home}", r"{home}\parts;{home}\more", "plain"]);
    let named = with(whole.clone(), "args", args.clone());
    let runners = in_effect(&started(&root, &json!({ ENGINE: named })));
    let runner = runners.get(ENGINE).expect("the registration");
    assert_eq!(json!(runner.args), args);
    let verified = runners.recheck(ENGINE).expect("the program is there");
    assert_eq!(
        verified.args().to_vec(),
        [
            format!("--engine={home}"),
            format!(r"{home}\parts;{home}\more"),
            "plain".to_owned(),
        ]
    );
    drop(verified);

    // No folder's absolute path on a drive of this machine.
    for spelled in [
        "engine-a".to_owned(),
        format!(r"{home}\..\engine-a"),
        r"\\neutral-server\share\engine-a".to_owned(),
        "//neutral-server/share/engine-a".to_owned(),
        r"\\?\UNC\neutral-server\share\engine-a".to_owned(),
    ] {
        refused(
            &root,
            &json!({ ENGINE: with(whole.clone(), "home", json!(spelled)) }),
            problem("path_not_absolute"),
        );
    }
}

// a3, the application and the kind: an alias no application has, or none can have; two of one kind
// on one application; a kind outside its form; a member of another type. Two kinds on one
// application are taken.
#[test]
fn external_r1_an_application_that_is_not_there_and_a_kind_twice_on_one_are_refused() {
    let root = machine();
    let (one, two) = (folder(&root, "engine-a"), folder(&root, "engine-b"));
    let (one, two) = (text(&one), text(&two));
    let whole = attached(&root, one, EMULATOR);
    let problem = |word: &str| json!({ "config_value_problem": word, "external_runner": ENGINE });

    refused(
        &root,
        &json!({ ENGINE: attached(&root, one, "neutral.r1-gone") }),
        with(
            problem("instance_unknown"),
            "alias",
            json!("neutral.r1-gone"),
        ),
    );
    for alias in ["", "two\nlines"] {
        refused(
            &root,
            &json!({ ENGINE: attached(&root, one, alias) }),
            problem("instance_unknown"),
        );
    }

    let beside = attached(&root, two, EMULATOR);
    refused(
        &root,
        &json!({ ENGINE: whole, SECOND: beside }),
        json!({
            "config_value_problem": "runner_kind_repeated",
            "external_runner": SECOND,
            "alias": EMULATOR,
            "keys": ["external_runners.engine_a"],
        }),
    );
    // The second takes its own identifier for its kind: two kinds.
    let section = json!({ ENGINE: whole, SECOND: without(beside, "kind") });
    let runners = in_effect(&started(&root, &section));
    let ids = runners
        .attached_to(EMULATOR)
        .map(|runner| (runner.id.as_str(), runner.kind.as_str()))
        .collect::<Vec<_>>();
    assert_eq!(ids, [(ENGINE, ENGINE), (SECOND, SECOND)]);
    assert_eq!(runners.attached_to(PHONE).count(), 0);

    refused(
        &root,
        &json!({ ENGINE: with(whole.clone(), "kind", json!("Engine-A")) }),
        problem("runner_id_invalid"),
    );
    for member in ["kind", "home", "instance"] {
        refused(
            &root,
            &json!({ ENGINE: with(whole.clone(), member, json!(7)) }),
            problem("wrong_type"),
        );
    }
}

// a4: the second folder is moved away after both were written, then a junction to the first one is
// put in its place.
#[test]
fn external_r1_folders_that_became_one_on_the_disk_are_set_aside_and_the_start_goes_on() {
    let root = machine();
    let (one, two) = (folder(&root, "engine-a"), folder(&root, "engine-b"));
    let third = folder(&root, "engine-c");
    let section = json!({
        ENGINE: attached(&root, text(&one), EMULATOR),
        SECOND: attached(&root, text(&two), PHONE),
        "engine_c": without(attached(&root, text(&third), EMULATOR), "kind"),
    });
    let aside = |runner: &str, state: &str| {
        json!({
            "external_runner": runner,
            "external_runner_file": 0,
            "state": state,
        })
    };
    // The registrations a start sets aside, as their values; the row stays on, the third being
    // available; check-config passes and notes the same.
    let set_aside = || {
        let assembly = started(&root, &section);
        let row = assembly
            .manifest
            .subsystems
            .iter()
            .find(|subsystem| subsystem.name == EXTERNAL_RUNNERS)
            .expect("the external_runners row");
        assert!(row.enabled);
        let passed = check_config(&root, Some(&section))
            .unwrap_or_else(|refused| panic!("check-config passes: {refused:?}"));
        assert_eq!(
            noted(&passed, ConfigCode::ExternalRunnerUnavailable),
            assembly.external_runners_unavailable
        );
        assembly.external_runners_unavailable
    };
    let values = |warnings: &[Outcome]| {
        warnings
            .iter()
            .map(|warning| Value::Object(warning.values().clone()))
            .collect::<Vec<_>>()
    };
    assert!(set_aside().is_empty(), "three folders, three copies");

    fs::rename(&two, root.path().join("moved-away")).expect("move the second folder away");
    let gone = set_aside();
    assert_eq!(values(&gone), [aside(SECOND, "home_unresolved")]);
    assert_eq!(
        gone[0].causes()[0].outcome().value("io_kind"),
        Some(&json!("not_found"))
    );

    junction(&two, &one);
    let one_copy = |runner: &str, other: &str| {
        with(
            aside(runner, "home_shared"),
            "keys",
            json!([format!("{EXTERNAL_RUNNERS}.{other}")]),
        )
    };
    assert_eq!(
        values(&set_aside()),
        [one_copy(ENGINE, SECOND), one_copy(SECOND, ENGINE)]
    );

    // External runners R2: so does the recheck a run makes before the program starts, which names
    // each of the two alone; the third passes it.
    let runners = in_effect(&started(&root, &section));
    for runner in [ENGINE, SECOND] {
        let refusal = runners
            .recheck(runner)
            .expect_err("one copy with the other");
        let outcome = refusal.outcome();
        assert!(
            outcome.is(SharedCode::ExternalRunnerHashMismatch),
            "{outcome:?}"
        );
        assert_eq!(
            Value::Object(outcome.values().clone()),
            aside(runner, "home_shared")
        );
    }
    assert!(runners.recheck("engine_c").is_ok(), "the third");
}

// a5.
#[test]
fn external_r1_the_record_carries_the_members_and_no_section_changes_nothing() {
    let root = machine();
    let home = folder(&root, "engine-a");
    let section = json!({ SECOND: attached(&root, text(&home), PHONE) });
    let ids = [instance_id(), instance_id()];
    let assemble = |section: Option<&Value>| {
        assembled(configured(&root, ids, section))
            .unwrap_or_else(|(code, outcome)| panic!("it assembles: {code:?} {outcome:?}"))
    };

    // The record of the top-level parameters a start writes.
    let with_it = assemble(Some(&section));
    let effective = EffectiveConfig::from_manifest(&with_it.manifest).expect("in effect");
    let records = crate::check_config::start_records(
        &with_it.manifest,
        with_it.config_selection.as_ref(),
        None,
        &effective.manifest(),
    );
    let record = records
        .iter()
        .find(|record| record.key == top_level())
        .expect("the record of the top-level parameters");
    let read = recorded(&record.value).expect("the section's row");
    assert_eq!(read, section);
    let runners = ExternalRunners::parse(&read).expect("the record reads back");
    assert_eq!(runners, in_effect(&with_it));
    let runner = runners.attached(ENGINE, PHONE).expect("attached");
    assert_eq!((runner.id.as_str(), runner.kind.as_str()), (SECOND, ENGINE));
    assert_eq!(runner.home.as_deref(), Some(home.as_path()));
    assert_eq!(runner.instance.as_deref(), Some(PHONE));

    // Without the section: no row of it, no note, and every other row as with it.
    let without_it = assemble(None);
    assert!(without_it.external_runners_unattached.is_empty());
    assert!(without_it.external_runners_unavailable.is_empty());
    let mut others = serde_json::to_value(&with_it.manifest).expect("the manifest's JSON");
    for (list, name) in [("parameters", "key"), ("subsystems", "name")] {
        let rows = others[list].as_array_mut().expect("the rows");
        let all = rows.len();
        rows.retain(|row| row[name] != EXTERNAL_RUNNERS);
        assert_eq!(rows.len() + 1, all, "{list}: one row of the section");
    }
    assert_eq!(
        serde_json::to_value(&without_it.manifest).expect("the manifest's JSON"),
        others
    );
    let passed = check_config(&root, None)
        .unwrap_or_else(|refused| panic!("check-config passes: {refused:?}"));
    for code in [
        ConfigCode::ExternalRunnerNotAttached,
        ConfigCode::ExternalRunnerUnavailable,
    ] {
        assert!(noted(&passed, code).is_empty(), "{passed:?}");
    }
}

// a6, on a host of two simulated applications.
#[test]
fn external_r1_a_running_host_takes_an_attached_registration_and_refuses_the_rest() {
    let root = TempDir::new().expect("tempdir");
    let b = instance_id();
    let mut in_use = file(
        root.path(),
        vec![entry(EMULATOR, instance_id()), entry(PHONE, b)],
    );
    in_use[EXTERNAL_RUNNERS] = json!({ ENGINE: before(&root) });
    write(&root.path().join(LIVE), &in_use);
    let (host, client) = start_from_file(&root);
    let section_of = |host: &actingcommand_runtime_host::RuntimeHost| {
        file_state(host).get(&top_level()).and_then(recorded)
    };
    assert_eq!(
        section_of(&host).as_ref(),
        Some(&in_use[EXTERNAL_RUNNERS]),
        "the registration of before starts"
    );

    let home = folder(&root, "engine-a");
    let home = text(&home);
    let mut attached_to_a = in_use.clone();
    attached_to_a[EXTERNAL_RUNNERS] = json!({ ENGINE: attached(&root, home, EMULATOR) });
    let sha256 = write(&root.path().join(LIVE), &attached_to_a);
    let change = client
        .apply_instance_change(&sha256, None, false)
        .unwrap_or_else(|error| panic!("it is attached: {:?}", error.outcome()));
    assert_eq!(change.kind, InstanceChangeKind::ExternalRunners);
    assert_eq!(
        change.changed_members,
        [format!("{EXTERNAL_RUNNERS}.{ENGINE}")]
    );
    let after = file_state(&host);
    assert_eq!(
        section_of(&host).as_ref(),
        Some(&attached_to_a[EXTERNAL_RUNNERS])
    );

    let mut twice = attached_to_a.clone();
    twice[EXTERNAL_RUNNERS][SECOND] = attached(&root, &home.to_uppercase(), PHONE);
    let mut removed = attached_to_a.clone();
    removed["instances"] = json!([entry(PHONE, b)]);
    for (ms, candidate, word) in [
        (1, twice, "runner_home_shared"),
        (2, removed, "instance_unknown"),
    ] {
        let part = format!("{LIVE}.new-{ms}.part");
        let sha256 = write(&root.path().join(&part), &candidate);
        let refused = client
            .apply_instance_change(&sha256, Some(part.as_str()), true)
            .expect_err(word);
        assert_eq!(
            problem(&refused),
            InstanceChangeProblem::CandidateInvalid.as_str(),
            "{word}"
        );
        let outcome = refused.outcome();
        assert!(
            outcome
                .causes()
                .iter()
                .any(|link| link.outcome().value("config_value_problem") == Some(&json!(word))),
            "{word}: {outcome:?}"
        );
        assert_eq!(file_state(&host), after, "{word}: nothing changes");
    }
    drop(client);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");

    let (host, client) = start_from_file(&root);
    assert_eq!(file_state(&host), after, "a restart of the file");
    drop(client);
    host.close().expect("close the host");
}

// a7: each registration has a folder of its own, and the name of one begins the other's; the
// argument asked about stands beside one that names the registration's own folder.
#[test]
fn external_r1_an_argument_that_names_anothers_folder_is_that_copy() {
    let root = machine();
    let (one, two) = (folder(&root, "engine-a"), folder(&root, "engine-a-2"));
    let (one, two) = (text(&one), text(&two));
    let naming = |home: &str, alias: &str, argument: &str| {
        let args = json!(["--log", r"{home}\log", "--engine", argument]);
        with(attached(&root, home, alias), "args", args)
    };
    let shared = json!({
        "config_value_problem": "runner_home_shared",
        "external_runner": SECOND,
        "alias": EMULATOR,
        "keys": ["external_runners.engine_a"],
    });
    for argument in [
        one.to_owned(),
        one.to_uppercase(),
        one.replace('\\', "/"),
        format!(r"{one}\plugins\new"),
        format!("--engine={one}"),
        format!(r"{{home}}\parts;{one}"),
    ] {
        let section = json!({
            ENGINE: attached(&root, one, EMULATOR),
            SECOND: naming(two, PHONE, &argument),
        });
        refused(&root, &section, shared.clone());
    }
    // The earlier registration's argument names the later one's folder.
    let section = json!({
        ENGINE: naming(one, EMULATOR, two),
        SECOND: attached(&root, two, PHONE),
    });
    refused(&root, &section, shared);

    // A folder of neither whose name begins as theirs do, a relative path, and no path at all.
    let beside = folder(&root, "engine-a-20");
    for argument in [text(&beside), r"parts\engine-a", "engine-a", "--mode=fast"] {
        let section = json!({
            ENGINE: attached(&root, one, EMULATOR),
            SECOND: naming(two, PHONE, argument),
        });
        let assembly = started(&root, &section);
        assert!(
            assembly.external_runners_unavailable.is_empty(),
            "{argument}"
        );
    }
    // The registration of before, attached to nothing, whose argument names the first one's folder.
    let section = json!({ ENGINE: attached(&root, one, EMULATOR), SECOND: before(&root) });
    let assembly = started(&root, &section);
    assert!(assembly.external_runners_unavailable.is_empty());

    // A file to be made in a folder that becomes a link to the first one's after both were written.
    let link = root.path().join("elsewhere");
    let log = link.join("new.log");
    let section = json!({
        ENGINE: attached(&root, one, EMULATOR),
        SECOND: naming(two, PHONE, text(&log)),
    });
    let assembly = started(&root, &section);
    assert!(assembly.external_runners_unavailable.is_empty());
    junction(&link, Path::new(one));
    let assembly = started(&root, &section);
    let aside = assembly
        .external_runners_unavailable
        .iter()
        .map(|warning| (warning.value("external_runner"), warning.value("state")))
        .collect::<Vec<_>>();
    let state = json!("home_shared");
    assert_eq!(
        aside,
        [
            (Some(&json!(ENGINE)), Some(&state)),
            (Some(&json!(SECOND)), Some(&state)),
        ]
    );
    let runners = in_effect(&assembly);
    for runner in [ENGINE, SECOND] {
        let refusal = runners
            .recheck(runner)
            .expect_err("one copy with the other");
        assert_eq!(refusal.outcome().value("state"), Some(&state), "{runner}");
    }
}
