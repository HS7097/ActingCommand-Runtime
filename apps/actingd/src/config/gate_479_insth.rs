// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #479 INST-H (contracts/device-binding.md, "The private binding file";
// contracts/actingd-check-config.md; the coordinator's ruling 2 and 3 on the work order
// rd-1123/brief-479-inst-handset.md): check-config's `--device-bindings <file>` and what a start
// makes of a configuration and a private file the Lab's two swaps leave half done.
// - `insth_c1_check_config_reads_the_named_binding_file_in_place_of_the_private_file`: without the
//   option an unbound iOS handset is noted `device_binding_missing` (since 0.12.205; refused
//   before) and a broken private file is refused `device_binding_file_invalid` naming it, as
//   before; with it the named file binds the handset and check-config passes without that note, the
//   state root's private file unread (a broken one too) and nothing written; a named file that is
//   not there is `device_binding_file_invalid` `unreadable` naming it; the option twice is
//   `check_config_option_invalid`.
// - `insth_c2_a_swap_stopped_between_the_two_files_leaves_a_handset_that_starts_unbound`: the
//   state each direction's order leaves when the operation stops between its two swaps (the
//   configuration new and the private file old when a handset is added or made one; the private
//   file new and the configuration old when one is made an emulator again) assembles as a start
//   assembles it: the handset registered unbound beside the other bound handset, nothing refused.
// - `insth_c3_check_config_restores_the_instructions_over_the_candidate` (fix round 2): without
//   `--instructions` no report member and the values unchecked; with it, another instance's
//   instruction that fits is restored and listed nowhere, an idle `stop_emulator` on a handset is
//   dropped with the other instance's instruction beside it (the `instance` section's check), each
//   in the report by its key and as a note by key and code, never by value; a file of no shape is
//   `check_config_instructions_invalid` naming it.
// - `insth_c4_in_a_group_a_ladder_profile_or_an_idle_action_is_not_restored` (fix round 2): over
//   a group of iOS handsets on one phone, the ladder profiles made to hold `emulator_restart` are
//   dropped, an idle action other than `none` is dropped with the other member's instruction, and
//   that instruction alone is restored.
// The ids, aliases, paths and keys are made up.

use super::device_binding::write_private_file_for_test;
use super::*;
use actingcommand_contract::{DeviceBindingProblem, FactScalar, IdentifierIssuer};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use tempfile::TempDir;

const ADDED: &str = "neutral.insth-added";
const KEPT: &str = "neutral.insth-kept";
/// The two phones' keys, made under the installation's own secret.
const KEYS: [&str; 2] = [
    "sha256:4791000000000000000000000000000000000000000000000000000000000001",
    "sha256:4791000000000000000000000000000000000000000000000000000000000002",
];
const BOUND_AT_UNIX_MS: u64 = 1_700_000_000_479;
const SCHEMA_V2: &str = "actingcommand.device-bindings.v2";

fn instance_id() -> InstanceId {
    *IdentifierIssuer::new()
        .expect("issuer")
        .mint_instance_id()
        .expect("instance id")
        .transport()
}

/// An iOS handset's entry, as the Lab's `instance add --handset ios` writes one.
fn ios_entry(alias: &str) -> Value {
    json!({
        "alias": alias,
        "instance_id": instance_id(),
        "application_id": format!("{alias}.application"),
        "device": {"kind": "handset", "system": "ios"}
    })
}

/// The iOS row binding `alias` to the phone `phone` (0 or 1).
fn ios_row(alias: &str, phone: usize) -> Value {
    json!({
        "alias": alias,
        "system": "ios",
        "device_key": KEYS[phone],
        "bound_at_unix_ms": BOUND_AT_UNIX_MS,
        "bound_via": "cli"
    })
}

fn bindings_file(rows: Vec<Value>) -> Vec<u8> {
    serde_json::to_vec(&json!({"schema": SCHEMA_V2, "bindings": rows})).expect("the binding file")
}

fn config(state_root: &Path, instances: Vec<Value>) -> Value {
    json!({
        "schema_version": CONFIG_SCHEMA_VERSION,
        "state_root": state_root,
        "bind_host": "127.0.0.1",
        "bind_port": 0,
        "secret_fingerprint_salt": "0123456789abcdef",
        "instances": instances
    })
}

/// check-config of the configuration at `path`, with `--device-bindings <file>` when given: its
/// outcome, a refusal's or the pass's.
fn check(path: &Path, bindings: &[&Path]) -> Outcome {
    let mut arguments = vec![
        OsString::from("check-config"),
        OsString::from("--config"),
        path.as_os_str().to_owned(),
    ];
    for file in bindings {
        arguments.push(OsString::from("--device-bindings"));
        arguments.push(file.as_os_str().to_owned());
    }
    match crate::check_config::run(arguments) {
        Ok(reported) => reported.outcome,
        Err(error) => error.outcome(),
    }
}

/// The names in `folder`, none when it is not there.
fn names(folder: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut names = entries
        .map(|entry| {
            entry
                .expect("a folder entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect::<Vec<_>>();
    names.sort();
    names
}

#[test]
fn insth_c1_check_config_reads_the_named_binding_file_in_place_of_the_private_file() {
    let temp = TempDir::new().expect("tempdir");
    let state_root = temp.path().join("state");
    fs::create_dir_all(&state_root).expect("the state root");
    let path = temp.path().join("candidate.json");
    fs::write(
        &path,
        serde_json::to_vec(&config(&state_root, vec![ios_entry(ADDED)])).expect("the JSON"),
    )
    .expect("the candidate");
    let named = temp.path().join("candidate-bindings.json");
    fs::write(&named, bindings_file(vec![ios_row(ADDED, 0)])).expect("the named file");

    // Without the option: the state root's private file, which binds nothing; since 0.12.205 a note.
    let unbound = |checked: &Outcome| {
        checked
            .causes()
            .iter()
            .map(|link| link.outcome())
            .filter(|note| note.code().as_str() == "device_binding_missing")
            .map(|note| note.value("alias").cloned())
            .collect::<Vec<_>>()
    };
    let passed = check(&path, &[]);
    assert_eq!(passed.code().as_str(), "check_config_passed", "{passed}");
    assert_eq!(unbound(&passed), [Some(json!(ADDED))], "{passed}");

    // With it: the named file binds the handset; nothing is written below the state root.
    let passed = check(&path, &[named.as_path()]);
    assert_eq!(passed.code().as_str(), "check_config_passed", "{passed}");
    assert!(unbound(&passed).is_empty(), "{passed}");
    assert!(names(&state_root).is_empty(), "{:?}", names(&state_root));

    // A broken private file: refused without the option, naming it; not read with it.
    write_private_file_for_test(&state_root, b"{not json");
    let refused = check(&path, &[]);
    assert_eq!(
        refused.code().as_str(),
        "device_binding_file_invalid",
        "{refused}"
    );
    assert_eq!(
        refused.value("device_binding_problem"),
        Some(&json!(DeviceBindingProblem::Malformed.as_str())),
        "{refused}"
    );
    assert_ne!(
        refused.value("path"),
        Some(&json!(named.to_string_lossy())),
        "{refused}"
    );
    let passed = check(&path, &[named.as_path()]);
    assert_eq!(passed.code().as_str(), "check_config_passed", "{passed}");

    // A named file that is not there binds nothing: it cannot be read.
    let missing = temp.path().join("no-such-bindings.json");
    let refused = check(&path, &[missing.as_path()]);
    assert_eq!(
        refused.code().as_str(),
        "device_binding_file_invalid",
        "{refused}"
    );
    assert_eq!(
        refused.value("device_binding_problem"),
        Some(&json!(DeviceBindingProblem::Unreadable.as_str())),
        "{refused}"
    );
    assert_eq!(
        refused.value("path"),
        Some(&json!(missing.to_string_lossy())),
        "{refused}"
    );

    // The option twice.
    let refused = check(&path, &[named.as_path(), named.as_path()]);
    assert_eq!(
        refused.code().as_str(),
        "check_config_option_invalid",
        "{refused}"
    );
}

/// Fix round 1: the `schema` of the file `--instructions` names.
const INSTRUCTIONS_SCHEMA: &str = "actingcommand.actingd.check-config.instructions.v1";

/// Fix round 1: a `host.config_overrides` row setting `key` to `value_json` over `base_json` of
/// `base_source`, each field its fact scalar, as a start reads it.
fn override_row(key: &str, value_json: &str, base_source: &str, base_json: &str) -> Value {
    json!({
        "config_key": {"type": "string", "value": key},
        "value_json": {"type": "string", "value": value_json},
        "base_json": {"type": "string", "value": base_json},
        "base_source": {"type": "string", "value": base_source},
        "set_unix_ms": {"type": "timestamp_ms", "value": 1},
        "set_in_owner_epoch": {"type": "string", "value": "epoch_neutral"},
        "request_id": {"type": "string", "value": "request_neutral"}
    })
}

/// Fix round 1: check-config of the configuration at `path`, with `--instructions <file>` when
/// given: its outcome and its report (`null` when refused).
fn reported(path: &Path, instructions: Option<&Path>) -> (Outcome, Value) {
    let mut arguments = vec![
        OsString::from("check-config"),
        OsString::from("--config"),
        path.as_os_str().to_owned(),
    ];
    if let Some(file) = instructions {
        arguments.push(OsString::from("--instructions"));
        arguments.push(file.as_os_str().to_owned());
    }
    match crate::check_config::run(arguments) {
        Ok(reported) => {
            let report = reported.data.get("report").cloned().unwrap_or(Value::Null);
            (reported.outcome, report)
        }
        Err(error) => (error.outcome(), Value::Null),
    }
}

/// Fix round 1: the notes of `outcome` of a code a start gives an instruction it does not restore
/// as it was, each `(config_key, code)`, sorted.
fn not_restored_notes(outcome: &Outcome) -> Vec<(String, String)> {
    let mut notes = outcome
        .causes()
        .iter()
        .filter(|link| link.relation().as_str() == "note")
        .map(|link| link.outcome())
        .filter(|note| note.code().as_str().starts_with("config_override_"))
        .map(|note| {
            (
                note.value("config_key")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                note.code().as_str().to_owned(),
            )
        })
        .collect::<Vec<_>>();
    notes.sort();
    notes
}

/// One side of a change the Lab makes: the configuration's instances and the private file's rows.
struct Side {
    instances: Vec<Value>,
    rows: Vec<Value>,
}

/// Fix round 1: the state an operation that stops between its two swaps leaves, from the two
/// sides of its change: with the binding file swapped first (a binding taken away), the old
/// configuration and the new file; otherwise (a binding added), the new configuration and the old
/// file.
fn stopped_between(before: Side, after: Side, bindings_first: bool) -> Side {
    if bindings_first {
        Side {
            instances: before.instances,
            rows: after.rows,
        }
    } else {
        Side {
            instances: after.instances,
            rows: before.rows,
        }
    }
}

/// `entry` with the device group `group`.
fn grouped(mut entry: Value, group: &str) -> Value {
    entry["device_group"] = json!(group);
    entry
}

/// The assembly a start makes of `side`, the private file written below a new state root.
fn assembled(side: Side) -> Result<RuntimeAssembly, Code> {
    let root = TempDir::new().expect("tempdir");
    write_private_file_for_test(root.path(), &bindings_file(side.rows));
    let file: ActingdConfigFile =
        serde_json::from_value(config(root.path(), side.instances)).expect("typed config");
    file.assemble()
}

#[test]
fn insth_c2_a_swap_stopped_between_the_two_files_leaves_a_handset_that_starts_unbound() {
    // Added (the configuration swapped first): the new configuration gains the handset, the old
    // file binds only the other one. Made an emulator again (the file swapped first): the old
    // configuration still names the handset (first, here), the new file has its row taken out.
    // Fix round 1: each state built from its own two sides by its own order.
    let kept = ios_entry(KEPT);
    let added = ios_entry(ADDED);
    let cases = [
        (
            "added, configuration first",
            stopped_between(
                Side {
                    instances: vec![kept.clone()],
                    rows: vec![ios_row(KEPT, 1)],
                },
                Side {
                    instances: vec![kept.clone(), added.clone()],
                    rows: vec![ios_row(KEPT, 1), ios_row(ADDED, 0)],
                },
                false,
            ),
        ),
        (
            "made an emulator, bindings first",
            stopped_between(
                Side {
                    instances: vec![added.clone(), kept.clone()],
                    rows: vec![ios_row(ADDED, 0), ios_row(KEPT, 1)],
                },
                Side {
                    instances: Vec::new(),
                    rows: vec![ios_row(KEPT, 1)],
                },
                true,
            ),
        ),
    ];
    for (case, state) in cases {
        let assembly = assembled(state)
            .unwrap_or_else(|code| panic!("{case}: a start assembles it: {code:?}"));
        assert_eq!(assembly.unbound_handsets, vec![ADDED.to_owned()], "{case}");
        assert!(assembly.unused_device_bindings.is_empty(), "{case}");
        assert!(assembly.mismatched_handsets.is_empty(), "{case}");
    }

    // Fix round 1: in a device group of several on one phone the other member is bound, so either
    // direction's state is `device_group_config_invalid` at a start (contracts/device-binding.md,
    // "The private binding file"): the operation is unfinished then, and no start runs before it
    // is resumed or undone (the Lab's gate `insth_l12`).
    let kept = grouped(ios_entry(KEPT), "neutral.phone-group");
    let added = grouped(ios_entry(ADDED), "neutral.phone-group");
    let cases = [
        (
            "joined, configuration first",
            stopped_between(
                Side {
                    instances: vec![kept.clone()],
                    rows: vec![ios_row(KEPT, 0)],
                },
                Side {
                    instances: vec![kept.clone(), added.clone()],
                    rows: vec![ios_row(KEPT, 0), ios_row(ADDED, 0)],
                },
                false,
            ),
        ),
        (
            "left, bindings first",
            stopped_between(
                Side {
                    instances: vec![kept.clone(), added.clone()],
                    rows: vec![ios_row(KEPT, 0), ios_row(ADDED, 0)],
                },
                Side {
                    instances: Vec::new(),
                    rows: vec![ios_row(KEPT, 0)],
                },
                true,
            ),
        ),
    ];
    for (case, state) in cases {
        match assembled(state) {
            Ok(_) => panic!("{case}: a start refuses it"),
            Err(code) => assert_eq!(
                code,
                crate::codes::ActingdCode::DeviceGroupConfigInvalid.code(),
                "{case}"
            ),
        }
    }
}

#[test]
fn insth_c3_check_config_restores_the_instructions_over_the_candidate() {
    let temp = TempDir::new().expect("tempdir");
    let state_root = temp.path().join("state");
    fs::create_dir_all(&state_root).expect("the state root");
    write_private_file_for_test(
        &state_root,
        &bindings_file(vec![ios_row(ADDED, 0), ios_row(KEPT, 1)]),
    );
    let added = ios_entry(ADDED);
    let kept = ios_entry(KEPT);
    let id_of = |entry: &Value| entry["instance_id"].as_str().expect("an id").to_owned();
    let (added_id, kept_id) = (id_of(&added), id_of(&kept));
    let path = temp.path().join("candidate.json");
    fs::write(
        &path,
        serde_json::to_vec(&config(&state_root, vec![added, kept])).expect("the JSON"),
    )
    .expect("the candidate");
    let instructions = |name: &str, rows: Vec<Value>| {
        let file = temp.path().join(name);
        fs::write(
            &file,
            serde_json::to_vec(&json!({"schema": INSTRUCTIONS_SCHEMA, "rows": rows}))
                .expect("the JSON"),
        )
        .expect("the instructions file");
        file
    };

    // Without the option: the report has no `instructions` and the values stay unchecked.
    let (outcome, report) = reported(&path, None);
    assert_eq!(outcome.code().as_str(), "check_config_passed", "{outcome}");
    assert!(report.get("instructions").is_none(), "{report}");
    assert!(
        report["not_checked"]
            .as_array()
            .is_some_and(|items| items.iter().any(|item| item == "instruction_values")),
        "{report}"
    );
    assert!(not_restored_notes(&outcome).is_empty(), "{outcome}");

    // The other instance's instruction alone fits its entry: restored, nothing listed.
    let quiet = format!("instance.{kept_id}.scheduling.day_boundary.quiet");
    let alone = instructions(
        "alone.json",
        vec![override_row(&quiet, "true", "default", "false")],
    );
    let (outcome, report) = reported(&path, Some(&alone));
    assert_eq!(outcome.code().as_str(), "check_config_passed", "{outcome}");
    assert_eq!(
        report["instructions"],
        json!({"rows": 1, "not_restored": []}),
        "{report}"
    );
    assert!(
        report["not_checked"]
            .as_array()
            .is_some_and(|items| !items.iter().any(|item| item == "instruction_values")),
        "{report}"
    );
    assert!(not_restored_notes(&outcome).is_empty(), "{outcome}");

    // `stop_emulator` on the handset, an emulator's idle action: its instance's checks fail at the
    // restore, so every instruction of the instance section is dropped, the other instance's too;
    // each listed by its key in the report and, with the code why, as a note, never by its value.
    let action = format!("instance.{added_id}.idle.action");
    let both = instructions(
        "both.json",
        vec![
            override_row(&action, "\"stop_emulator\"", "default", "\"none\""),
            override_row(&quiet, "true", "default", "false"),
        ],
    );
    let (outcome, report) = reported(&path, Some(&both));
    assert_eq!(outcome.code().as_str(), "check_config_passed", "{outcome}");
    let mut expected = vec![
        (action.clone(), "config_override_dropped".to_owned()),
        (quiet.clone(), "config_override_dropped".to_owned()),
    ];
    expected.sort();
    assert_eq!(not_restored_notes(&outcome), expected, "{outcome}");
    // The report names the keys alone (the notes say why): each row is `{config_key}`.
    let mut listed = report["instructions"]["not_restored"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    listed.sort_by_key(|row| row["config_key"].as_str().unwrap_or_default().to_owned());
    let expected_rows = expected
        .iter()
        .map(|(key, _)| json!({"config_key": key}))
        .collect::<Vec<_>>();
    assert_eq!(listed, expected_rows, "{report}");
    assert_eq!(report["instructions"]["rows"], json!(2), "{report}");
    // The value itself is nowhere: not a JSON string of the report (the configuration's own key
    // names, such as `idle.stop_emulator_min_gap_ms`, stay in its manifest), not a value of the
    // outcome or of one of its notes (`key=value` in its line).
    assert!(
        !report.to_string().contains("\"stop_emulator\""),
        "{report}"
    );
    assert!(!outcome.to_string().contains("=stop_emulator"), "{outcome}");

    // A file not of the shape: `check_config_instructions_invalid` naming it.
    let shapeless = temp.path().join("shapeless.json");
    fs::write(&shapeless, b"{\"rows\": 1}").expect("the file");
    let (refused, report) = reported(&path, Some(&shapeless));
    assert_eq!(
        refused.code().as_str(),
        "check_config_instructions_invalid",
        "{refused}"
    );
    assert_eq!(
        refused.value("path"),
        Some(&json!(shapeless.to_string_lossy())),
        "{refused}"
    );
    assert!(report.is_null());
}

#[test]
fn insth_c4_in_a_group_a_ladder_profile_or_an_idle_action_is_not_restored() {
    let root = TempDir::new().expect("tempdir");
    write_private_file_for_test(
        root.path(),
        &bindings_file(vec![ios_row(ADDED, 0), ios_row(KEPT, 0)]),
    );
    // Two iOS handsets of one group on one phone, as the Lab writes them, the first with the
    // defaults file's profile without `emulator_restart`.
    let member = |alias: &str, profile: bool| {
        let mut entry = grouped(ios_entry(alias), "neutral.phone-group");
        entry["startup_package"] =
            json!({"package": root.path().join(format!("{alias}-startup.zip"))});
        entry["idle"] = json!({"action": "none"});
        if profile {
            entry["recovery_ladder_profile"] = json!("without_emulator_restart");
        }
        entry
    };
    let added = member(ADDED, true);
    let kept = member(KEPT, false);
    let id_of = |entry: &Value| entry["instance_id"].as_str().expect("an id").to_owned();
    let (added_id, kept_id) = (id_of(&added), id_of(&kept));
    let file: ActingdConfigFile =
        serde_json::from_value(config(root.path(), vec![added, kept])).expect("typed config");
    let assembly = file
        .assemble()
        .unwrap_or_else(|code| panic!("the group assembles: {code:?}"));
    let not_restored = |rows: Vec<Value>| {
        let rows = rows
            .into_iter()
            .map(|row| serde_json::from_value::<BTreeMap<String, FactScalar>>(row).expect("a row"))
            .collect::<Vec<_>>();
        let Ok(notes) = crate::check_config::not_restored_instructions(
            &assembly.host,
            &assembly.manifest,
            &rows,
        ) else {
            panic!("the rows restore");
        };
        let mut keys = notes
            .iter()
            .map(|note| {
                (
                    note.value("config_key")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    note.code().as_str().to_owned(),
                )
            })
            .collect::<Vec<_>>();
        keys.sort();
        keys
    };
    let quiet = format!("instance.{kept_id}.scheduling.day_boundary.quiet");
    let quiet_row = || override_row(&quiet, "true", "default", "false");

    // The other member's instruction alone: restored.
    assert!(not_restored(vec![quiet_row()]).is_empty());

    // The ladder: the profile the first member names made to hold `emulator_restart`, a
    // device-level action no member of a group of several turns on: the profiles are dropped.
    let profiles = json!({
        "handset": {"rungs": [{"action": "return_home"}, {"action": "application_restart"}]},
        "without_emulator_restart": {"rungs": [
            {"action": "return_home"},
            {"action": "application_restart"},
            {"action": "emulator_restart"},
        ]},
    })
    .to_string();
    assert_eq!(
        not_restored(vec![override_row(
            "recovery_ladder.profiles",
            &profiles,
            "default",
            "null"
        )]),
        vec![(
            "recovery_ladder.profiles".to_owned(),
            "config_override_dropped".to_owned()
        )]
    );

    // An idle action other than `none` over the member's own `none`: dropped, and with it every
    // instruction of the instance section, the other member's too.
    let action = format!("instance.{added_id}.idle.action");
    let mut expected = vec![
        (action.clone(), "config_override_dropped".to_owned()),
        (quiet.clone(), "config_override_dropped".to_owned()),
    ];
    expected.sort();
    assert_eq!(
        not_restored(vec![
            override_row(&action, "\"close_app\"", "explicit", "\"none\""),
            quiet_row(),
        ]),
        expected
    );
}
