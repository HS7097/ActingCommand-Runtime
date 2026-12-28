// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #479 G1 (contracts/device-binding.md, "The private binding file", "Choosing a
// device"): one handset device may be bound to the members of one device group. adb and `acib`
// are scripted as in the DB-2 and F-2 gates: the install root's `tools\acib.exe` is an empty file
// the scripted run stands for, adb's listing one Android device and `acib`'s one phone. No device,
// no adb, no `acib`, no process and no clock read here; the serial and the phone's identifier are
// neutral fakes and never leave the scripts.
// - g1_t1: `devices bind` binds a device another alias holds when both name one `device_group` of
//   the configuration, and refuses it (`device_bindings_invalid` `duplicate_serial`, nothing
//   written) for an alias of another group or of none; `devices list` names every alias of the
//   device (`bound_aliases`, in the file's order). An Android and an iOS handset; no answer names
//   the serial, the phone's identifier or the secret. Since 0.12.200 (Workflow #513 hot slice 6) the first
//   bind of a group binds the group whole and says so (`changed_aliases`), and the second changes its own
//   row alone.
// - g1_t2: the group is checked in the configuration the bind runs against and nowhere else:
//   against the selected configuration, which groups the two aliases, both are bound, though the
//   candidate does not group them and though the entries hold nothing else a group needs at
//   check-config; against the candidate, which does not group them, the second is refused, though
//   the selected configuration groups them.
// - g1_t3: the file's reader takes a device bound to two aliases (both kinds of row) and still
//   refuses an alias twice; a file of one row per device reads and is written back byte for byte,
//   version 1 and version 2; a row's bound device shows neither serial nor key.

use crate::cli_line::Exit;
use crate::devices::{self, AcibCall, AcibRun, AdbRun};
use actingcommand_contract::{
    DeviceBinding, DeviceBindingProblem, DeviceBindingsFile, DeviceBoundVia, SecretField,
    SecretFingerprinter, device_bindings_schema, parse_device_bindings,
};
use actingcommand_ledger::Sha256SecretFingerprinter;
use serde_json::{Value, json};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// Android handsets: two of one group, one of another group, one of none.
const PHONE_A: &str = "neutral.g1-a";
const PHONE_B: &str = "neutral.g1-b";
const PHONE_OTHER: &str = "neutral.g1-c";
const PHONE_ALONE: &str = "neutral.g1-d";
/// iOS handsets: two of one group, one of none.
const IPHONE_A: &str = "neutral.g1-ia";
const IPHONE_B: &str = "neutral.g1-ib";
const IPHONE_ALONE: &str = "neutral.g1-ic";
const GROUP: &str = "device.g1";
const OTHER_GROUP: &str = "device.g1-other";
const IOS_GROUP: &str = "device.g1-ios";
/// The one Android device adb lists, and the one phone the scripted `acib` lists.
const SERIAL: &str = "TESTSERIAL4793";
const IDENTIFIER: &str = "TESTPHONEID4793";
/// The installation's own secret, of the selected and of the candidate configuration.
const SECRET: &str = "neutral-secret-0479-g1";
/// adb's listing: the Android device on USB, transport id 7.
const LISTING: &str = "List of devices attached\n\
    TESTSERIAL4793         device usb:1-1 product:neutral model:Neutral_Phone device:neutral transport_id:7\n\n";

/// An install root with its tools (`acib` laid) and its selected configuration, a state root for
/// binds against it, and a candidate configuration naming a state root of its own, all in `_temp`.
struct Roots {
    /// Kept so that the folders live as long as the test.
    _temp: TempDir,
    root: PathBuf,
    selected_state: PathBuf,
    candidate: PathBuf,
    candidate_state: PathBuf,
}

/// The configuration of `instances` with the installation's secret, and `state_root` when given.
fn configuration(instances: &Value, state_root: Option<&Path>) -> String {
    let mut document = json!({"secret_fingerprint_salt": SECRET, "instances": instances});
    if let Some(state_root) = state_root {
        document["schema_version"] = json!("actingcommand.actingd.config.v1");
        document["state_root"] = json!(state_root);
    }
    document.to_string()
}

fn roots(selected: &Value, candidate: &Value) -> Roots {
    let temp = TempDir::new().expect("tempdir");
    let root = temp.path().join("root");
    fs::create_dir_all(root.join("tools").join("platform-tools")).expect("the root's tools");
    fs::write(root.join("tools").join("acib.exe"), b"").expect("the laid acib");
    fs::write(
        root.join("actingd.config.json"),
        configuration(selected, None),
    )
    .expect("the selected configuration");
    let candidate_state = temp.path().join("candidate-state");
    let candidate_file = temp.path().join("candidate.json");
    fs::write(
        &candidate_file,
        configuration(candidate, Some(&candidate_state)),
    )
    .expect("the candidate");
    Roots {
        selected_state: temp.path().join("selected-state"),
        _temp: temp,
        root,
        candidate: candidate_file,
        candidate_state,
    }
}

/// A handset entry of `system` (`None`: Android), in `group` when one is given: what a bind reads
/// of an entry, and nothing else a group needs at check-config.
fn handset(alias: &str, system: Option<&str>, group: Option<&str>) -> Value {
    let mut entry = json!({"alias": alias, "device": {"kind": "handset"}});
    if let Some(system) = system {
        entry["device"]["system"] = json!(system);
    }
    if let Some(group) = group {
        entry["device_group"] = json!(group);
    }
    entry
}

/// The contract's fingerprint of `identifier` under `salt`, the function `acib` and the ledger
/// share.
fn fingerprint(salt: &str, identifier: &str) -> String {
    Sha256SecretFingerprinter::new(salt)
        .expect("a fingerprinter")
        .fingerprint(SecretField::DeviceSerial, identifier)
        .expect("a fingerprint")
        .as_str()
        .to_owned()
}

/// adb's listing, answered only for the adb of the install root `root`.
fn listing_of(root: &Path) -> impl Fn(&Path, u16) -> AdbRun {
    let adb = root.join("tools").join("platform-tools").join("adb.exe");
    move |asked: &Path, _: u16| {
        if asked == adb.as_path() {
            AdbRun::Printed(LISTING.to_owned())
        } else {
            AdbRun::NotStarted(std::io::Error::from(std::io::ErrorKind::NotFound))
        }
    }
}

/// The scripted `acib devices`: the one phone on USB, its `device_key` under the salt in the
/// variable `--key-salt-env` names and its `binding_key` under the one `--binding-salt-env` names,
/// each from the call's environment.
fn acib(_: &Path, call: &AcibCall) -> AcibRun {
    let salt_of = |flag: &str| {
        let at = call
            .arguments
            .iter()
            .position(|argument| argument == flag)?;
        let variable = call.arguments.get(at + 1)?;
        call.environment
            .iter()
            .find(|(name, _)| name == variable)
            .map(|(_, value)| value.clone())
    };
    let mut row = json!({"device": 3, "connection": "usb"});
    if let Some(salt) = salt_of("--key-salt-env") {
        row["device_key"] = json!(fingerprint(&salt, IDENTIFIER));
    }
    if let Some(salt) = salt_of("--binding-salt-env") {
        row["binding_key"] = json!(fingerprint(&salt, IDENTIFIER));
    }
    AcibRun::Answered(
        json!({"command": "devices", "devices": [row]})
            .to_string()
            .into_bytes(),
    )
}

fn nothing(_: &str) -> Option<OsString> {
    None
}

fn text(path: &Path) -> String {
    path.to_str()
        .expect("the temporary folder is UTF-8")
        .to_owned()
}

/// Where a call binds and lists: the candidate configuration, or the selected one with a state
/// root of its own.
#[derive(Clone, Copy)]
enum Against {
    Candidate,
    Selected,
}

/// `devices` with `head`, against `against` of `at`, with the install root `at.root`.
fn run(at: &Roots, against: Against, head: &[&str]) -> Exit {
    let (root, candidate, state) = (
        text(&at.root),
        text(&at.candidate),
        text(&at.selected_state),
    );
    let mut argv = head.iter().map(OsString::from).collect::<Vec<_>>();
    let place = match against {
        Against::Candidate => ["--config", candidate.as_str()],
        Against::Selected => ["--state-root", state.as_str()],
    };
    argv.extend(place.iter().map(OsString::from));
    argv.extend(["--root", root.as_str()].iter().map(OsString::from));
    devices::dispatch_in_with_acib(&argv, &listing_of(&at.root), &acib, &nothing)
        .expect("devices answers")
}

/// `devices bind <alias>` of the Android device by its handle, or of the phone by its key under
/// the installation's secret, against `against` of `at`.
fn bind(at: &Roots, against: Against, alias: &str, ios: bool) -> Exit {
    let key = fingerprint(SECRET, IDENTIFIER);
    let chosen = if ios {
        ["--device-key", key.as_str()].to_vec()
    } else {
        ["usb:7"].to_vec()
    };
    let mut head = vec!["devices", "bind", alias];
    head.extend(chosen);
    run(at, against, &head)
}

/// The success line of `exit`: its members but `outcome`.
fn answered(exit: &Exit) -> Value {
    assert_eq!(exit.code, 0, "{exit:?}");
    let mut line = exit.line.clone().expect("the line encodes");
    if let Some(members) = line.as_object_mut() {
        members.remove("outcome");
    }
    line
}

/// `exit` refused the bind as a device bound outside the alias's group: `device_bindings_invalid`
/// `duplicate_serial`.
fn refused_outside_the_group(exit: &Exit, case: &str) {
    assert_eq!(exit.code, 1, "{case}: {exit:?}");
    let outcome = exit.line.clone().expect("the line encodes")["outcome"].clone();
    assert_eq!(
        outcome["code"], "device_bindings_invalid",
        "{case}: {outcome}"
    );
    assert_eq!(
        outcome["values"]["device_binding_problem"], "duplicate_serial",
        "{case}: {outcome}"
    );
}

/// Neither the serial, the phone's identifier nor the secret in what `exit` prints.
fn nothing_private(exit: &Exit) {
    let line = exit.line.as_ref().map(Value::to_string).unwrap_or_default();
    let developer = exit
        .developer
        .as_ref()
        .map(|developer| developer.line("actinglab"))
        .unwrap_or_default();
    let printed = format!("{line}\n{developer}");
    for value in [SERIAL, IDENTIFIER, SECRET] {
        assert!(!printed.contains(value), "{value} in {printed}");
    }
}

/// The private binding file's bytes in `state_root`: the one file of its `private` folder.
fn private_file(state_root: &Path) -> Option<Vec<u8>> {
    let folder = state_root.join("private");
    if !folder.exists() {
        return None;
    }
    let mut entries = fs::read_dir(&folder)
        .expect("list the private folder")
        .map(|entry| entry.expect("a folder entry").path())
        .collect::<Vec<_>>();
    assert!(entries.len() <= 1, "{entries:?}");
    entries
        .pop()
        .map(|path| fs::read(path).expect("read the file"))
}

/// The aliases of the file in `state_root` and what each is bound to: the serial of an Android
/// row, the key of an iOS row.
fn bound(state_root: &Path) -> Vec<(String, String)> {
    let bytes = private_file(state_root).expect("the private file");
    parse_device_bindings(&bytes)
        .expect("the file's own rules")
        .iter()
        .map(|binding| {
            let device = binding
                .serial()
                .or_else(|| binding.device_key())
                .expect("a device");
            (binding.alias.clone(), device.to_owned())
        })
        .collect()
}

fn pairs(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(alias, device)| ((*alias).to_owned(), (*device).to_owned()))
        .collect()
}

/// The configuration of g1_t1: the Android handsets of [`GROUP`] and their neighbours, the iOS
/// handsets of [`IOS_GROUP`] and theirs.
fn grouped() -> Value {
    json!([
        handset(PHONE_A, None, Some(GROUP)),
        handset(PHONE_B, None, Some(GROUP)),
        handset(PHONE_OTHER, None, Some(OTHER_GROUP)),
        handset(PHONE_ALONE, None, None),
        handset(IPHONE_A, Some("ios"), Some(IOS_GROUP)),
        handset(IPHONE_B, Some("ios"), Some(IOS_GROUP)),
        handset(IPHONE_ALONE, Some("ios"), None),
    ])
}

#[test]
fn g1_t1_a_bind_shares_a_device_within_one_group_and_the_listing_names_every_alias() {
    let at = roots(&json!([]), &grouped());
    let state = at.candidate_state.clone();
    let key = fingerprint(SECRET, IDENTIFIER);

    // Android: the two of one group on the device, by its handle; the first of them binds both.
    for alias in [PHONE_A, PHONE_B] {
        let exit = bind(&at, Against::Candidate, alias, false);
        let mut expected = json!({
            "alias": alias,
            "handle": "usb:7",
            "model": "Neutral_Phone",
            "restart_required": true,
            "config": text(&at.candidate),
        });
        if alias == PHONE_A {
            expected["changed_aliases"] = json!([PHONE_A, PHONE_B]);
        }
        assert_eq!(answered(&exit), expected);
        nothing_private(&exit);
        assert_eq!(
            bound(&state),
            pairs(&[(PHONE_A, SERIAL), (PHONE_B, SERIAL)])
        );
    }
    // An alias of another group, or of none: refused, nothing written.
    let before = private_file(&state);
    for alias in [PHONE_OTHER, PHONE_ALONE] {
        let exit = bind(&at, Against::Candidate, alias, false);
        refused_outside_the_group(&exit, alias);
        nothing_private(&exit);
        assert_eq!(private_file(&state), before, "{alias}: nothing written");
    }

    // iOS: the two of one group on the phone, by its key; the first of them binds both.
    for alias in [IPHONE_A, IPHONE_B] {
        let exit = bind(&at, Against::Candidate, alias, true);
        let mut expected = json!({
            "alias": alias,
            "device_key": key,
            "system": "ios",
            "restart_required": true,
            "config": text(&at.candidate),
        });
        if alias == IPHONE_A {
            expected["changed_aliases"] = json!([IPHONE_A, IPHONE_B]);
        }
        assert_eq!(answered(&exit), expected);
        nothing_private(&exit);
    }
    let before = private_file(&state);
    let exit = bind(&at, Against::Candidate, IPHONE_ALONE, true);
    refused_outside_the_group(&exit, IPHONE_ALONE);
    nothing_private(&exit);
    assert_eq!(private_file(&state), before, "nothing written");

    // The file: each device bound to the two aliases of its group, in the order bound.
    assert_eq!(
        bound(&state),
        pairs(&[
            (PHONE_A, SERIAL),
            (PHONE_B, SERIAL),
            (IPHONE_A, key.as_str()),
            (IPHONE_B, key.as_str()),
        ])
    );
    let written = String::from_utf8(private_file(&state).expect("the file")).expect("UTF-8");
    assert!(!written.contains(IDENTIFIER) && !written.contains(SECRET));

    // The listing names every alias of each device, in the file's order.
    let exit = run(&at, Against::Candidate, &["devices", "list"]);
    let listed = answered(&exit);
    assert_eq!(
        listed["devices"],
        json!([
            {
                "handle": "usb:7",
                "device_key": fingerprint(SECRET, SERIAL),
                "transport": "usb",
                "state": "device",
                "model": "Neutral_Phone",
                "bound_aliases": [PHONE_A, PHONE_B],
            },
            {
                "device_key": key,
                "system": "ios",
                "transport": "usb",
                "bound_aliases": [IPHONE_A, IPHONE_B],
            },
        ]),
        "{listed}"
    );
    nothing_private(&exit);
}

#[test]
fn g1_t2_a_bind_checks_the_group_in_the_configuration_it_binds_against_alone() {
    // The selected configuration groups the two Android and the two iOS handsets; the candidate
    // does not. Neither holds anything else a group needs at check-config.
    let selected = json!([
        handset(PHONE_A, None, Some(GROUP)),
        handset(PHONE_B, None, Some(GROUP)),
        handset(IPHONE_A, Some("ios"), Some(IOS_GROUP)),
        handset(IPHONE_B, Some("ios"), Some(IOS_GROUP)),
    ]);
    let candidate = json!([
        handset(PHONE_A, None, Some(GROUP)),
        handset(PHONE_B, None, Some(OTHER_GROUP)),
        handset(IPHONE_A, Some("ios"), Some(IOS_GROUP)),
        handset(IPHONE_B, Some("ios"), None),
    ]);
    let at = roots(&selected, &candidate);
    let key = fingerprint(SECRET, IDENTIFIER);

    // Against the selected configuration: both of each group are bound.
    for (alias, ios) in [
        (PHONE_A, false),
        (PHONE_B, false),
        (IPHONE_A, true),
        (IPHONE_B, true),
    ] {
        let exit = bind(&at, Against::Selected, alias, ios);
        answered(&exit);
        nothing_private(&exit);
    }
    assert_eq!(
        bound(&at.selected_state),
        pairs(&[
            (PHONE_A, SERIAL),
            (PHONE_B, SERIAL),
            (IPHONE_A, key.as_str()),
            (IPHONE_B, key.as_str()),
        ])
    );
    assert!(
        private_file(&at.candidate_state).is_none(),
        "the candidate's state root is not written"
    );

    // Against the candidate: the second of each device is refused.
    for (first, second, ios) in [(PHONE_A, PHONE_B, false), (IPHONE_A, IPHONE_B, true)] {
        answered(&bind(&at, Against::Candidate, first, ios));
        let before = private_file(&at.candidate_state);
        let exit = bind(&at, Against::Candidate, second, ios);
        refused_outside_the_group(&exit, second);
        nothing_private(&exit);
        assert_eq!(
            private_file(&at.candidate_state),
            before,
            "{second}: nothing written"
        );
    }
    assert_eq!(
        bound(&at.candidate_state),
        pairs(&[(PHONE_A, SERIAL), (IPHONE_A, key.as_str())])
    );
}

#[test]
fn g1_t3_the_reader_takes_a_device_bound_twice_and_one_row_per_device_as_before() {
    let key = fingerprint(SECRET, IDENTIFIER);
    let other_key = fingerprint(SECRET, "TESTPHONEID4794");
    let android = |alias: &str, serial: &str| {
        json!({
            "alias": alias, "serial": serial,
            "bound_at_unix_ms": 1, "bound_via": "cli"
        })
    };
    let ios = |alias: &str, key: &str| {
        json!({
            "alias": alias, "system": "ios", "device_key": key,
            "bound_at_unix_ms": 1, "bound_via": "cli"
        })
    };
    let file = |schema: &str, rows: Vec<Value>| -> Vec<u8> {
        serde_json::to_vec(&json!({"schema": schema, "bindings": rows})).expect("the file")
    };
    let v1 = "actingcommand.device-bindings.v1";
    let v2 = "actingcommand.device-bindings.v2";

    // One row per device: read, and written back byte for byte, in either version.
    for before in [
        file(
            v1,
            vec![android(PHONE_A, SERIAL), android(PHONE_B, "TESTSERIAL4794")],
        ),
        file(
            v2,
            vec![
                android(PHONE_A, SERIAL),
                ios(IPHONE_A, &key),
                ios(IPHONE_B, &other_key),
            ],
        ),
    ] {
        let rows = parse_device_bindings(&before)
            .expect("a file of one row per device")
            .iter()
            .cloned()
            .collect::<Vec<_>>();
        let again = serde_json::to_vec(&DeviceBindingsFile {
            schema: device_bindings_schema(&rows).to_owned(),
            bindings: rows,
        })
        .expect("written again");
        assert_eq!(again, before, "{}", String::from_utf8_lossy(&before));
    }

    // One device bound to two aliases: taken by the reader, of either kind; the rows bind one
    // device, which their Debug does not show.
    for (bytes, first, second) in [
        (
            file(v1, vec![android(PHONE_A, SERIAL), android(PHONE_B, SERIAL)]),
            PHONE_A,
            PHONE_B,
        ),
        (
            file(v2, vec![ios(IPHONE_A, &key), ios(IPHONE_B, &key)]),
            IPHONE_A,
            IPHONE_B,
        ),
    ] {
        let read = parse_device_bindings(&bytes).expect("a device bound twice is read");
        let (first, second) = (
            read.get(first).expect("the first row"),
            read.get(second).expect("the second row"),
        );
        assert_eq!(first.bound_device(), second.bound_device());
        let shown = format!("{:?}", first.bound_device());
        assert!(
            !shown.contains(SERIAL) && !shown.contains("sha256:"),
            "{shown}"
        );
    }
    assert_ne!(
        DeviceBinding::new(PHONE_A, SERIAL, 1, DeviceBoundVia::Cli).bound_device(),
        DeviceBinding::new(PHONE_B, "TESTSERIAL4794", 1, DeviceBoundVia::Cli).bound_device()
    );

    // An alias twice is still the file's own rule.
    assert_eq!(
        parse_device_bindings(&file(
            v1,
            vec![android(PHONE_A, SERIAL), android(PHONE_A, "TESTSERIAL4794")]
        ))
        .err(),
        Some(DeviceBindingProblem::DuplicateAlias)
    );
}
