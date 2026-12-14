// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #479 G1 (contracts/device-binding.md, "The private binding file";
// contracts/device-group.md, "The configuration form"): one handset device may be bound to several
// aliases, the members of one device group. The assembly takes a private file that binds one
// device twice when every alias of it is a handset of the configuration, and the group rules
// compare the handsets by the device each is bound to:
// - g1_t1: a group whose handsets are all bound to one device, or all unbound, meets the rules and
//   is refused as every group of several still is, `several_members_unsupported`; the file is
//   taken. Workflow #479 G7: but iOS handsets all bound to one device, which are accepted (g7_t1);
//   Workflow #437 AG-1: and Android handsets so (ag1_t1).
// - g1_t2: a group bound to two devices, bound in part, or of an Android and an iOS handset is
//   `device_mismatch` on `device`.
// - g1_t3: two handsets outside one group bound to one device are `undeclared_shared_device` on
//   `device`, with no group, in two groups of one, and in a group of one beside none; a device
//   bound to an alias no entry of the configuration has is refused as before,
//   `device_binding_file_invalid` `duplicate_serial`. No refusal names a serial.
// - g1_t4: a file of one row per device binds each handset to its own device, as before.
// Each case for an Android and an iOS handset. The ids, aliases, serials, keys and paths are made
// up.
//
// Workflow #479 G7 (0.12.116; brief rd-1123/brief-479-ios-group-g3g7.md; contracts/device-group.md,
// "The configuration form"): the assembly accepts a group of several only when its members are all
// handsets bound to one iOS device:
// - g7_t1: two, and three, iOS handsets of one group bound to one device assemble, as one group of
//   several keyed by its smallest instance id, each handset registered bound to that device.
// - g7_t2: every other group of several stays refused: Android and iOS handsets none of which is
//   bound (`several_members_unsupported`; Workflow #437 AG-1: Android handsets bound to one device
//   are accepted since, ag1_t1), an iOS handset beside an
//   Android handset or beside an emulator (`device_mismatch` on `device`), and an iOS handset bound
//   beside one unbound (`device_mismatch` on `device`).

use super::device_binding::write_private_file_for_test;
use super::*;
use crate::codes::DeviceGroupProblem;
use actingcommand_contract::outcome::Detail;
use actingcommand_contract::{DeviceBindingProblem, IdentifierIssuer};
use actingcommand_runtime_host::{ResolvedAdbEndpoint, ResolvedInstanceEndpoint};
use serde_json::{Value, json};
use tempfile::TempDir;

const FIRST: &str = "neutral.g1-a";
const SECOND: &str = "neutral.g1-b";
const FIRST_APPLICATION: &str = "com.example.fixture.a";
const SECOND_APPLICATION: &str = "com.example.fixture.b";
/// Workflow #479 G7: a group's third member and its application.
const THIRD: &str = "neutral.g1-c";
const THIRD_APPLICATION: &str = "com.example.fixture.c";
const GROUP: &str = "device.g1";
const OTHER_GROUP: &str = "device.g1-other";
/// An alias the private file binds that no entry of the configuration has.
const STRANGER: &str = "neutral.g1-elsewhere";
/// The two Android devices, distinct from the other actingd tests' serials so that the
/// process-wide label of each stays its own.
const SERIALS: [&str; 2] = ["TESTSERIAL4791", "TESTSERIAL4792"];
const BOUND_AT_UNIX_MS: u64 = 1_700_000_004_791;

fn instance_id() -> InstanceId {
    *IdentifierIssuer::new()
        .expect("issuer")
        .mint_instance_id()
        .expect("instance id")
        .transport()
}

/// The key of the iOS phone `device` (0 or 1), as the private file holds it.
fn key(device: usize) -> String {
    format!("sha256:{}", ["a1", "b2"][device].repeat(32))
}

/// The two kinds of handset every case runs for.
#[derive(Debug, Clone, Copy)]
enum Phone {
    Android,
    Ios,
}

const PHONES: [Phone; 2] = [Phone::Android, Phone::Ios];

impl Phone {
    /// A handset entry of `application`, in `group` when one is given, as a member of a group of
    /// several is written: a startup package and `idle.action` `none` (a handset's own ladder
    /// profile holds no `emulator_restart`).
    fn entry(self, root: &Path, alias: &str, application: &str, group: Option<&str>) -> Value {
        let mut entry = json!({
            "alias": alias,
            "instance_id": instance_id(),
            "application_id": application,
            "startup_package": {"package": root.join(format!("{alias}-startup.zip"))},
            "idle": {"action": "none"},
        });
        let fields = entry.as_object_mut().expect("an entry");
        match self {
            Self::Android => {
                fields.insert("adb_path".to_owned(), json!("neutral-adb"));
                fields.insert("touch_backend".to_owned(), json!("adb_shell_input"));
                fields.insert("capture_backend".to_owned(), json!("adb"));
                fields.insert("device".to_owned(), json!({"kind": "handset"}));
            }
            Self::Ios => {
                fields.insert(
                    "device".to_owned(),
                    json!({"kind": "handset", "system": "ios"}),
                );
            }
        }
        if let Some(group) = group {
            fields.insert("device_group".to_owned(), json!(group));
        }
        entry
    }

    /// The private row that binds `alias` to this kind's device `device` (0 or 1).
    fn row(self, alias: &str, device: usize) -> Value {
        match self {
            Self::Android => json!({
                "alias": alias,
                "serial": SERIALS[device],
                "bound_at_unix_ms": BOUND_AT_UNIX_MS,
                "bound_via": "cli"
            }),
            Self::Ios => json!({
                "alias": alias,
                "system": "ios",
                "device_key": key(device),
                "bound_at_unix_ms": BOUND_AT_UNIX_MS,
                "bound_via": "cli"
            }),
        }
    }
}

/// The private binding file of the state root `root` holding `rows`: version 2 when one of them is
/// an iOS row, version 1 otherwise.
fn bind(root: &Path, rows: Vec<Value>) {
    let schema = if rows.iter().any(|row| row.get("system").is_some()) {
        "actingcommand.device-bindings.v2"
    } else {
        "actingcommand.device-bindings.v1"
    };
    write_private_file_for_test(
        root,
        &serde_json::to_vec(&json!({"schema": schema, "bindings": rows})).expect("the file"),
    );
}

/// An actingd configuration of `instances` whose state root is `root`.
fn config(root: &Path, instances: Vec<Value>) -> ActingdConfigFile {
    serde_json::from_value(json!({
        "schema_version": CONFIG_SCHEMA_VERSION,
        "state_root": root,
        "bind_host": "127.0.0.1",
        "bind_port": 0,
        "secret_fingerprint_salt": "0123456789abcdef",
        "instances": instances
    }))
    .expect("typed config")
}

/// The refusal of the assembly of `file`.
fn refusal(file: ActingdConfigFile, case: &str) -> (Code, Outcome) {
    let Err(refused) = file.assemble_or_refusal() else {
        panic!("{case}: the configuration is refused");
    };
    refused
}

/// `refused` is `device_group_config_invalid` with exactly these values, and names no serial.
fn assert_group_refusal(
    (code, outcome): &(Code, Outcome),
    aliases: &[&str],
    config_key: &str,
    problem: DeviceGroupProblem,
    case: &str,
) {
    assert_eq!(
        *code,
        ActingdCode::DeviceGroupConfigInvalid.code(),
        "{case}: {outcome:?}"
    );
    assert_eq!(
        outcome.values(),
        json!({
            "aliases": aliases,
            "config_key": config_key,
            "device_group_problem": problem.as_str(),
        })
        .as_object()
        .expect("values"),
        "{case}: {outcome:?}"
    );
    nothing_private(outcome, case);
}

/// Neither serial in the envelope of `outcome`.
fn nothing_private(outcome: &Outcome, case: &str) {
    let shown = serde_json::to_string(&outcome.envelope(Detail::Full)).expect("an envelope");
    for serial in SERIALS {
        assert!(!shown.contains(serial), "{case}: {shown}");
    }
}

// g1_t1: the handsets of one group none of which is bound meet every rule of a group; the group is
// refused as every group of several still is (`several_members_unsupported`, after the rules).
// Handsets bound to one device are a group the assembly accepts: iOS ones since Workflow #479 G7
// (g7_t1), Android ones since Workflow #437 AG-1 (ag1_t1), so this case is no longer theirs.
#[test]
fn g1_t1_a_groups_handsets_on_one_device_meet_the_rules_and_wait_for_several_members() {
    for phone in PHONES {
        let case = format!("{phone:?}, none bound");
        let root = TempDir::new().expect("tempdir");
        let file = config(
            root.path(),
            vec![
                phone.entry(root.path(), FIRST, FIRST_APPLICATION, Some(GROUP)),
                phone.entry(root.path(), SECOND, SECOND_APPLICATION, Some(GROUP)),
            ],
        );
        assert!(
            file.device_refusal().is_none(),
            "{case}: the configuration is taken"
        );
        assert_group_refusal(
            &refusal(file, &case),
            &[FIRST, SECOND],
            "device_group",
            DeviceGroupProblem::SeveralMembersUnsupported,
            &case,
        );
    }
}

// g1_t2: the handsets of one group bound to two devices, one bound and the other not (either
// way round), and an Android and an iOS handset of one group are `device_mismatch` on `device`.
#[test]
fn g1_t2_a_groups_handsets_on_two_devices_or_bound_in_part_are_device_mismatch() {
    for phone in PHONES {
        for (case, rows) in [
            (
                "two devices",
                vec![phone.row(FIRST, 0), phone.row(SECOND, 1)],
            ),
            ("the first bound alone", vec![phone.row(FIRST, 0)]),
            ("the second bound alone", vec![phone.row(SECOND, 0)]),
        ] {
            let case = format!("{phone:?}, {case}");
            let root = TempDir::new().expect("tempdir");
            bind(root.path(), rows);
            let file = config(
                root.path(),
                vec![
                    phone.entry(root.path(), FIRST, FIRST_APPLICATION, Some(GROUP)),
                    phone.entry(root.path(), SECOND, SECOND_APPLICATION, Some(GROUP)),
                ],
            );
            assert_group_refusal(
                &refusal(file, &case),
                &[FIRST, SECOND],
                "device",
                DeviceGroupProblem::DeviceMismatch,
                &case,
            );
        }
    }
    let root = TempDir::new().expect("tempdir");
    bind(
        root.path(),
        vec![Phone::Android.row(FIRST, 0), Phone::Ios.row(SECOND, 0)],
    );
    let file = config(
        root.path(),
        vec![
            Phone::Android.entry(root.path(), FIRST, FIRST_APPLICATION, Some(GROUP)),
            Phone::Ios.entry(root.path(), SECOND, SECOND_APPLICATION, Some(GROUP)),
        ],
    );
    assert_group_refusal(
        &refusal(file, "an Android and an iOS handset"),
        &[FIRST, SECOND],
        "device",
        DeviceGroupProblem::DeviceMismatch,
        "an Android and an iOS handset",
    );
}

// g1_t3: two handsets outside one group bound to one device share it undeclared, on `device`: with
// no group, in two groups of one, and in a group of one beside none; the file itself is taken. A
// device the file binds to an alias no entry of the configuration has is refused as before this
// slice, `device_binding_file_invalid` `duplicate_serial`, the handset in a group of one or not.
#[test]
fn g1_t3_two_aliases_of_one_device_outside_one_group_are_refused() {
    for phone in PHONES {
        for (case, groups) in [
            ("no group", [None, None]),
            ("two groups of one", [Some(GROUP), Some(OTHER_GROUP)]),
            ("a group of one beside none", [Some(GROUP), None]),
        ] {
            let case = format!("{phone:?}, {case}");
            let root = TempDir::new().expect("tempdir");
            bind(root.path(), vec![phone.row(FIRST, 0), phone.row(SECOND, 0)]);
            let file = config(
                root.path(),
                vec![
                    phone.entry(root.path(), FIRST, FIRST_APPLICATION, groups[0]),
                    phone.entry(root.path(), SECOND, SECOND_APPLICATION, groups[1]),
                ],
            );
            assert!(
                file.device_refusal().is_none(),
                "{case}: the private file is taken"
            );
            assert_group_refusal(
                &refusal(file, &case),
                &[FIRST, SECOND],
                "device",
                DeviceGroupProblem::UndeclaredSharedDevice,
                &case,
            );
        }
        for group in [None, Some(GROUP)] {
            let case = format!("{phone:?}, a stranger beside the handset in {group:?}");
            let root = TempDir::new().expect("tempdir");
            bind(
                root.path(),
                vec![phone.row(FIRST, 0), phone.row(STRANGER, 0)],
            );
            let file = config(
                root.path(),
                vec![phone.entry(root.path(), FIRST, FIRST_APPLICATION, group)],
            );
            let refused = file.device_refusal().expect("a device refusal");
            assert_eq!(
                refused.code(),
                ActingdCode::DeviceBindingFileInvalid.code(),
                "{case}"
            );
            assert_eq!(
                refused.outcome().values()["device_binding_problem"],
                json!(DeviceBindingProblem::DuplicateSerial.as_str()),
                "{case}"
            );
            nothing_private(&refused.outcome(), &case);
            let shown = refused.to_string();
            for serial in SERIALS {
                assert!(!shown.contains(serial), "{case}: {shown}");
            }
            assert_eq!(
                refusal(file, &case).0,
                ActingdCode::DeviceBindingFileInvalid.code(),
                "{case}"
            );
        }
    }
}

// g1_t4: a file of one row per device (version 1 of Android rows, version 2 of iOS rows), the
// handsets without a group or each in a group of its own, assembles and binds each handset to its
// own device, as before this slice: nothing unbound, unused or mismatched, no group of several.
#[test]
fn g1_t4_a_file_of_one_row_per_device_binds_each_handset_as_before() {
    for phone in PHONES {
        for groups in [[None, None], [Some(GROUP), Some(OTHER_GROUP)]] {
            let case = format!("{phone:?}, groups {groups:?}");
            let root = TempDir::new().expect("tempdir");
            bind(root.path(), vec![phone.row(FIRST, 0), phone.row(SECOND, 1)]);
            let file = config(
                root.path(),
                vec![
                    phone.entry(root.path(), FIRST, FIRST_APPLICATION, groups[0]),
                    phone.entry(root.path(), SECOND, SECOND_APPLICATION, groups[1]),
                ],
            );
            assert!(file.device_refusal().is_none(), "{case}");
            let assembly = file
                .assemble()
                .unwrap_or_else(|code| panic!("{case}: assembles: {code:?}"));
            assert!(assembly.unbound_handsets.is_empty(), "{case}");
            assert!(assembly.unused_device_bindings.is_empty(), "{case}");
            assert!(assembly.mismatched_handsets.is_empty(), "{case}");
            assert!(assembly.device_groups.several().is_empty(), "{case}");
            let registry = assembly
                .provider
                .into_registry()
                .expect("configured registry");
            for (alias, device) in [(FIRST, 0), (SECOND, 1)] {
                let handset = registry
                    .resolve(alias)
                    .expect("the registered handset")
                    .adb_endpoint()
                    .and_then(ResolvedInstanceEndpoint::bound)
                    .and_then(ResolvedAdbEndpoint::handset)
                    .cloned()
                    .expect("a handset endpoint");
                match (phone, handset) {
                    (Phone::Android, HandsetEndpoint::Bound(bound)) => {
                        assert_eq!(bound.serial().adb_arg(), SERIALS[device], "{case}");
                        assert_eq!(bound.serial().label(), format!("handset:{alias}"));
                    }
                    (Phone::Ios, HandsetEndpoint::Ios(Some(bound))) => {
                        assert_eq!(bound.device_key().as_str(), key(device), "{case}");
                    }
                    (phone, other) => panic!("{case}: {phone:?} registered as {other:?}"),
                }
            }
        }
    }
}

// ---- Workflow #479 G7 ----

/// An emulator entry of `application` on the daemon's endpoint, in `GROUP`, as a member of a group
/// of several is written: a startup package, `idle.action` `none` and the profile without
/// `emulator_restart`.
fn emulator(root: &Path, alias: &str, application: &str) -> Value {
    json!({
        "alias": alias,
        "instance_id": instance_id(),
        "application_id": application,
        "adb_path": "neutral-adb",
        "connect": false,
        "host": "127.0.0.1",
        "port": 16384,
        "touch_backend": "adb_shell_input",
        "capture_backend": "adb",
        "startup_package": {"package": root.join(format!("{alias}-startup.zip"))},
        "idle": {"action": "none"},
        "recovery_ladder_profile": "without_emulator_restart",
        "device_group": GROUP,
    })
}

// g7_t1: the iOS handsets of one group, two and then three, all bound to one device, assemble: the
// file is taken, the group is the one group of several, every member keys the device by the
// group's smallest instance id, and each handset is registered bound to that device.
#[test]
fn g7_t1_a_group_of_ios_handsets_bound_to_one_device_assembles() {
    let members = [
        (FIRST, FIRST_APPLICATION),
        (SECOND, SECOND_APPLICATION),
        (THIRD, THIRD_APPLICATION),
    ];
    for count in [2, 3] {
        let case = format!("{count} members");
        let members = &members[..count];
        let root = TempDir::new().expect("tempdir");
        bind(
            root.path(),
            members
                .iter()
                .map(|(alias, _)| Phone::Ios.row(alias, 0))
                .collect(),
        );
        let file = config(
            root.path(),
            members
                .iter()
                .map(|(alias, application)| {
                    Phone::Ios.entry(root.path(), alias, application, Some(GROUP))
                })
                .collect(),
        );
        assert!(
            file.device_refusal().is_none(),
            "{case}: the private file is taken"
        );
        let assembly = file
            .assemble()
            .unwrap_or_else(|code| panic!("{case}: assembles: {code:?}"));
        assert_eq!(
            assembly.device_groups.several(),
            vec![
                members
                    .iter()
                    .map(|(alias, _)| (*alias).to_owned())
                    .collect::<Vec<_>>()
            ],
            "{case}"
        );
        let keys = assembly.device_groups.device_keys();
        assert_eq!(keys.len(), count, "{case}");
        let smallest = keys.keys().min().copied().expect("a member");
        assert!(
            keys.values().all(|device| *device == smallest),
            "{case}: one device key, the smallest id"
        );
        assert!(assembly.unbound_handsets.is_empty(), "{case}");
        assert!(assembly.mismatched_handsets.is_empty(), "{case}");
        let registry = assembly
            .provider
            .into_registry()
            .expect("configured registry");
        for (alias, _) in members {
            let handset = registry
                .resolve(alias)
                .expect("the registered handset")
                .adb_endpoint()
                .and_then(ResolvedInstanceEndpoint::bound)
                .and_then(ResolvedAdbEndpoint::handset)
                .cloned()
                .expect("a handset endpoint");
            match handset {
                HandsetEndpoint::Ios(Some(bound)) => {
                    assert_eq!(bound.device_key().as_str(), key(0), "{case}");
                }
                other => panic!("{case}: {alias} registered as {other:?}"),
            }
        }
    }
}

// g7_t2: every other group of several stays refused. Android and iOS handsets none of which is
// bound, and two emulators on one endpoint meet every rule and are refused
// `several_members_unsupported` (Workflow #437 AG-1: Android handsets bound to one device are
// accepted since, ag1_t1); an iOS handset bound beside an Android handset, beside an
// emulator, or beside an iOS handset that is not bound is `device_mismatch` on `device`.
#[test]
fn g7_t2_every_other_group_of_several_stays_refused() {
    for phone in PHONES {
        let case = format!("{phone:?}, none bound");
        let root = TempDir::new().expect("tempdir");
        let file = config(
            root.path(),
            vec![
                phone.entry(root.path(), FIRST, FIRST_APPLICATION, Some(GROUP)),
                phone.entry(root.path(), SECOND, SECOND_APPLICATION, Some(GROUP)),
            ],
        );
        assert_group_refusal(
            &refusal(file, &case),
            &[FIRST, SECOND],
            "device_group",
            DeviceGroupProblem::SeveralMembersUnsupported,
            &case,
        );
    }
    let root = TempDir::new().expect("tempdir");
    let file = config(
        root.path(),
        vec![
            emulator(root.path(), FIRST, FIRST_APPLICATION),
            emulator(root.path(), SECOND, SECOND_APPLICATION),
        ],
    );
    assert_group_refusal(
        &refusal(file, "two emulators"),
        &[FIRST, SECOND],
        "device_group",
        DeviceGroupProblem::SeveralMembersUnsupported,
        "two emulators",
    );
    for case in [
        "beside an Android handset",
        "beside an emulator",
        "beside an unbound iOS handset",
    ] {
        let root = TempDir::new().expect("tempdir");
        let (second, rows) = match case {
            "beside an Android handset" => (
                Phone::Android.entry(root.path(), SECOND, SECOND_APPLICATION, Some(GROUP)),
                vec![Phone::Ios.row(FIRST, 0), Phone::Android.row(SECOND, 0)],
            ),
            "beside an emulator" => (
                emulator(root.path(), SECOND, SECOND_APPLICATION),
                vec![Phone::Ios.row(FIRST, 0)],
            ),
            _ => (
                Phone::Ios.entry(root.path(), SECOND, SECOND_APPLICATION, Some(GROUP)),
                vec![Phone::Ios.row(FIRST, 0)],
            ),
        };
        bind(root.path(), rows);
        let file = config(
            root.path(),
            vec![
                Phone::Ios.entry(root.path(), FIRST, FIRST_APPLICATION, Some(GROUP)),
                second,
            ],
        );
        assert_group_refusal(
            &refusal(file, case),
            &[FIRST, SECOND],
            "device",
            DeviceGroupProblem::DeviceMismatch,
            case,
        );
    }
}

// ---- Workflow #437 AG-1 ----

// ag1_t1 (0.12.135; the coordinator's rulings of 12-05, 9, and the first acceptance scenario):
// Android handsets of one group, two and then three, bound to one device (one serial) assemble as
// one group of several keyed by its smallest instance id, each handset registered bound to that
// serial under its own label; the file is taken and no refusal or listing names the serial. Android
// handsets of one group none of which is bound stay refused (`several_members_unsupported`), and an
// Android handset beside an iOS handset in one group stays `device_mismatch` on `device`.
#[test]
fn ag1_t1_a_group_of_android_handsets_bound_to_one_device_assembles() {
    let members = [
        (FIRST, FIRST_APPLICATION),
        (SECOND, SECOND_APPLICATION),
        (THIRD, THIRD_APPLICATION),
    ];
    for count in [2, 3] {
        let case = format!("{count} members");
        let members = &members[..count];
        let root = TempDir::new().expect("tempdir");
        bind(
            root.path(),
            members
                .iter()
                .map(|(alias, _)| Phone::Android.row(alias, 0))
                .collect(),
        );
        let file = config(
            root.path(),
            members
                .iter()
                .map(|(alias, application)| {
                    Phone::Android.entry(root.path(), alias, application, Some(GROUP))
                })
                .collect(),
        );
        assert!(
            file.device_refusal().is_none(),
            "{case}: the private file is taken"
        );
        let assembly = file
            .assemble()
            .unwrap_or_else(|code| panic!("{case}: assembles: {code:?}"));
        assert_eq!(
            assembly.device_groups.several(),
            vec![
                members
                    .iter()
                    .map(|(alias, _)| (*alias).to_owned())
                    .collect::<Vec<_>>()
            ],
            "{case}"
        );
        let keys = assembly.device_groups.device_keys();
        assert_eq!(keys.len(), count, "{case}");
        let smallest = keys.keys().min().copied().expect("a member");
        assert!(
            keys.values().all(|device| *device == smallest),
            "{case}: one device key, the smallest id"
        );
        assert!(assembly.unbound_handsets.is_empty(), "{case}");
        assert!(assembly.mismatched_handsets.is_empty(), "{case}");
        let registry = assembly
            .provider
            .into_registry()
            .expect("configured registry");
        for (alias, _) in members {
            let handset = registry
                .resolve(alias)
                .expect("the registered handset")
                .adb_endpoint()
                .and_then(ResolvedInstanceEndpoint::bound)
                .and_then(ResolvedAdbEndpoint::handset)
                .cloned()
                .expect("a handset endpoint");
            match handset {
                HandsetEndpoint::Bound(bound) => {
                    assert_eq!(bound.serial().adb_arg(), SERIALS[0], "{case}");
                    assert_eq!(bound.serial().label(), format!("handset:{alias}"), "{case}");
                }
                other => panic!("{case}: {alias} registered as {other:?}"),
            }
        }
    }

    let root = TempDir::new().expect("tempdir");
    let file = config(
        root.path(),
        vec![
            Phone::Android.entry(root.path(), FIRST, FIRST_APPLICATION, Some(GROUP)),
            Phone::Android.entry(root.path(), SECOND, SECOND_APPLICATION, Some(GROUP)),
        ],
    );
    assert_group_refusal(
        &refusal(file, "none bound"),
        &[FIRST, SECOND],
        "device_group",
        DeviceGroupProblem::SeveralMembersUnsupported,
        "none bound",
    );
    let root = TempDir::new().expect("tempdir");
    bind(
        root.path(),
        vec![Phone::Android.row(FIRST, 0), Phone::Ios.row(SECOND, 0)],
    );
    let file = config(
        root.path(),
        vec![
            Phone::Android.entry(root.path(), FIRST, FIRST_APPLICATION, Some(GROUP)),
            Phone::Ios.entry(root.path(), SECOND, SECOND_APPLICATION, Some(GROUP)),
        ],
    );
    assert_group_refusal(
        &refusal(file, "beside an iOS handset"),
        &[FIRST, SECOND],
        "device",
        DeviceGroupProblem::DeviceMismatch,
        "beside an iOS handset",
    );
}
