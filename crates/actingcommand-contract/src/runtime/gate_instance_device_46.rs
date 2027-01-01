// SPDX-License-Identifier: AGPL-3.0-only

// The device of a change of one instance's entry (since 0.12.200, `runtime-client` 46;
// contracts/component-interfaces.md, the row of revision 46), on the wire: the request member
// `ApplyInstanceChange.with_device` and the answer member `InstanceChange.device`.
// - k1: a request that does not ask is byte for byte the one of revision 45; one that asks carries its
//   member and reads back.
// - k2: an answer to a request that did not ask is read by a reader of revision 45, which refuses
//   unknown members; one with the device is not, so it goes only to a client that asked.
// - k3: which answers with a device hold together: an apply of a change, each side's members those of
//   its kind, `same_name` what the two kinds and names say.
// - k4: which members of an entry need the instance quiet, and that no handset's do for the emulator's.
// - k5: the name a self-check takes (`SelfCheckInstance.accept_name`, the same revision): without it the
//   request is byte for byte revision 45's; a name no emulator can have is refused.
// - k5 (swap, since 0.12.201): which members a change between an emulator and a phone takes.
// Every value is made up; no Runtime, no clock.

use super::*;
use crate::{DeviceSystem, InstanceDeviceKind};
use serde_json::{Value, json};

const HASH: &str = "sha256:00";
const ALIAS: &str = "neutral.instance";

/// `ApplyInstanceChange`'s answer as revision 45 declared it.
#[derive(Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct ChangeOf45 {
    dry_run: bool,
    config_sha256: String,
    kind: String,
    #[serde(default)]
    instance_alias: Option<String>,
    #[serde(default)]
    instance_id: Option<Value>,
    #[serde(default)]
    changed_members: Vec<String>,
    #[serde(default)]
    paused_tasks: Vec<Value>,
}

fn request(with_device: bool) -> RuntimeOperation {
    RuntimeOperation::ApplyInstanceChange {
        config_sha256: HASH.to_owned(),
        part: None,
        dry_run: false,
        with_paused_tasks: false,
        with_device,
        expected_binding: None,
    }
}

fn instance_id() -> InstanceId {
    *crate::IdentifierIssuer::new()
        .expect("an issuer")
        .mint_instance_id()
        .expect("an instance id")
        .transport()
}

/// An emulator the discovery found at `index` under `name`.
fn emulator(index: u16, name: &str, running: bool) -> InstanceDeviceView {
    InstanceDeviceView {
        kind: InstanceDeviceKind::Emulator,
        system: None,
        instance_index: Some(index),
        instance_name: Some(name.to_owned()),
        running: Some(running),
    }
}

/// An emulator the discovery did not name or read: addressed directly, or not found at startup.
fn addressed() -> InstanceDeviceView {
    InstanceDeviceView {
        instance_index: None,
        instance_name: None,
        running: None,
        ..emulator(0, "", false)
    }
}

fn handset(system: DeviceSystem) -> InstanceDeviceView {
    InstanceDeviceView {
        kind: InstanceDeviceKind::Handset,
        system: Some(system),
        ..addressed()
    }
}

/// The answer of an apply that changed the emulator's index, with `device`.
fn answer(device: Option<InstanceDeviceChange>) -> InstanceChange {
    InstanceChange {
        dry_run: false,
        config_sha256: HASH.to_owned(),
        kind: InstanceChangeKind::Change,
        instance_alias: Some(ALIAS.to_owned()),
        instance_id: Some(instance_id()),
        changed_members: vec!["instance_index".to_owned()],
        paused_tasks: Vec::new(),
        device: device.map(Box::new),
    }
}

#[test]
fn instance_device_k1_a_request_that_does_not_ask_is_revision_45s_and_one_that_does_reads_back() {
    let before =
        r#"{"operation":"apply_instance_change","config_sha256":"sha256:00","dry_run":false}"#;
    let text = |operation: &RuntimeOperation| {
        serde_json::to_string(operation).expect("the request's text")
    };
    assert_eq!(text(&request(false)), before);
    let asked = before.replace('}', r#","with_device":true}"#);
    assert_eq!(text(&request(true)), asked);
    let spelled = before.replace('}', r#","with_device":false}"#);
    for (written, asks) in [
        (before, false),
        (spelled.as_str(), false),
        (asked.as_str(), true),
    ] {
        let read: RuntimeOperation = serde_json::from_str(written).expect("it reads back");
        assert!(read == request(asks), "{written}");
        read.validate().expect("a request of either form");
    }

    // Revision 51: only an explicit, complete condition selects the binding-only operation.
    // An explicit null must not turn a guarded write into an ordinary apply.
    let ids = crate::IdentifierIssuer::new().expect("issuer");
    let source = RuntimeHandsetBinding {
        instance_id: instance_id(),
        instance_alias: ALIAS.to_owned(),
        system: DeviceSystem::Android,
        device_group: None,
        device_key: None,
    };
    let key = format!("sha256:{}", "3".repeat(64));
    let expected = HandsetBindingExpectation {
        owner_epoch: *ids.mint_owner_epoch().expect("owner").transport(),
        selection_observed_at_unix_ms: 100,
        config_version: i64::MAX as u64,
        overrides_observed_at_unix_ms: None,
        registry_sha256: handset_registry_sha256(std::slice::from_ref(&source)),
        source: source.clone(),
        target: HandsetBindingTarget::Bind {
            device_key: key.clone(),
        },
        previous_file: HandsetBindingFile::Absent,
        candidate_sha256: "2".repeat(64),
        stage_ms: None,
    };
    let config_sha256 = format!("sha256:{}", "1".repeat(64));
    let guarded = RuntimeOperation::ApplyInstanceChange {
        config_sha256: config_sha256.clone(),
        part: None,
        dry_run: false,
        with_paused_tasks: false,
        with_device: false,
        expected_binding: Some(Box::new(expected.clone())),
    };
    assert!(!format!("{expected:?} {guarded:?}").contains(&key));
    let wire = serde_json::to_value(&guarded).expect("guarded apply");
    assert_eq!(
        serde_json::from_value::<RuntimeOperation>(wire.clone()).unwrap(),
        guarded
    );
    guarded.validate().expect("an initial binding");
    for (path, value) in [
        ("part", json!("arbitrary.part")),
        ("with_paused_tasks", json!(true)),
        ("with_device", json!(true)),
        ("dry_run", json!(true)),
        ("expected_binding", Value::Null),
    ] {
        let mut bad = wire.clone();
        bad[path] = value;
        assert!(
            !serde_json::from_value::<RuntimeOperation>(bad)
                .is_ok_and(|request| request.validate().is_ok()),
            "{path}"
        );
    }
    for (field, value) in [
        (
            "previous_file",
            json!({"kind": "absent", "sha256": "1".repeat(64)}),
        ),
        ("target", json!({"kind": "unbind", "device_key": key})),
        ("target", json!({"kind": "bind", "device_key": "not a key"})),
        ("stage_ms", Value::Null),
        ("candidate_sha256", json!("short")),
    ] {
        let mut bad = wire.clone();
        bad["expected_binding"][field] = value;
        assert!(
            !serde_json::from_value::<RuntimeOperation>(bad)
                .is_ok_and(|request| request.validate().is_ok()),
            "{field}"
        );
    }
    let mut missing = wire;
    missing["expected_binding"]
        .as_object_mut()
        .unwrap()
        .remove("overrides_observed_at_unix_ms");
    assert!(serde_json::from_value::<RuntimeOperation>(missing).is_err());

    let mut replace = expected;
    replace.previous_file = HandsetBindingFile::Present {
        sha256: "4".repeat(64),
    };
    replace.source.device_key = Some(key);
    assert!(!replace.is_well_formed(false), "same key");
    replace.target = HandsetBindingTarget::Unbind;
    replace.stage_ms = Some(100);
    assert!(replace.is_well_formed(true));
    assert!(!replace.is_well_formed(false));
    replace.source.device_group = Some("alone".to_owned());
    assert!(!replace.is_well_formed(true), "even a group of one");

    let request = RuntimeRequest::new(
        ids.mint_request_id().unwrap(),
        ids.mint_correlation_id().unwrap(),
        None,
        EventActor::Cli,
        EventSource::Cli,
        1,
        guarded,
    )
    .unwrap();
    let terminal = TerminalEvent {
        sequence: 10,
        event_id: *ids.mint_event_id().unwrap().transport(),
    };
    let change = InstanceChange {
        config_sha256,
        instance_id: Some(source.instance_id),
        changed_members: vec![DEVICE_BINDING_MEMBER.to_owned()],
        ..answer(None)
    };
    let receipt = |change, terminal| {
        RuntimeReceipt::success(
            &request,
            RuntimeReceiptState::Completed,
            terminal,
            RuntimeResult::InstanceChangeApplied { change },
        )
    };
    receipt(change.clone(), Some(terminal)).expect("one exact binding changed");
    assert!(receipt(change.clone(), None).is_err());
    assert!(
        receipt(
            InstanceChange {
                instance_id: Some(instance_id()),
                ..change.clone()
            },
            Some(terminal)
        )
        .is_err()
    );
    assert!(
        receipt(
            InstanceChange {
                changed_members: vec!["device".to_owned()],
                ..change
            },
            Some(terminal)
        )
        .is_err()
    );
}

#[test]
fn instance_device_k2_a_reader_of_45_takes_the_answer_it_did_not_ask_more_of() {
    let unasked = answer(None);
    assert!(unasked.is_well_formed());
    let wire = serde_json::to_value(&unasked).expect("JSON");
    assert!(wire.get("device").is_none(), "{wire}");
    let read: ChangeOf45 = serde_json::from_value(wire).expect("revision 45 reads it");
    assert_eq!(read.changed_members, ["instance_index"]);

    let asked = answer(Some(InstanceDeviceChange::between(
        emulator(3, "neutral-one", true),
        emulator(7, "neutral-one", false),
    )));
    assert!(asked.is_well_formed());
    let wire = serde_json::to_value(&asked).expect("JSON");
    assert_eq!(
        wire["device"],
        json!({
            "from": {
                "kind": "emulator",
                "instance_index": 3,
                "instance_name": "neutral-one",
                "running": true
            },
            "to": {
                "kind": "emulator",
                "instance_index": 7,
                "instance_name": "neutral-one",
                "running": false
            },
            "same_name": true
        })
    );
    assert!(serde_json::from_value::<ChangeOf45>(wire.clone()).is_err());
    let read: InstanceChange = serde_json::from_value(wire).expect("it reads back");
    assert_eq!(read, asked);

    let phone = InstanceDeviceChange::between(
        emulator(3, "neutral-one", true),
        handset(DeviceSystem::Android),
    );
    assert_eq!(
        serde_json::to_value(&phone.to).expect("JSON"),
        json!({"kind": "handset", "system": "android"}),
        "a handset has its system and no emulator's members"
    );
    assert!(!phone.same_name);
}

#[test]
fn instance_device_k3_only_an_apply_of_a_change_names_a_device_whose_sides_hold_together() {
    let one = || emulator(3, "neutral-one", true);
    let between = InstanceDeviceChange::between;
    assert!(between(addressed(), addressed()).same_name);
    for (case, device, holds) in [
        (
            "one name",
            between(one(), emulator(7, "neutral-one", true)),
            true,
        ),
        (
            "two names",
            between(one(), emulator(7, "neutral-two", true)),
            true,
        ),
        (
            "no name on either side",
            between(addressed(), addressed()),
            true,
        ),
        (
            "an address, then an index",
            between(addressed(), one()),
            true,
        ),
        (
            "to a phone",
            between(one(), handset(DeviceSystem::Ios)),
            true,
        ),
        (
            "names that are said to be one",
            InstanceDeviceChange {
                same_name: true,
                ..between(one(), emulator(7, "neutral-two", true))
            },
            false,
        ),
        (
            "a phone without its system",
            between(
                one(),
                InstanceDeviceView {
                    system: None,
                    ..handset(DeviceSystem::Ios)
                },
            ),
            false,
        ),
        (
            "an index without a name",
            between(
                one(),
                InstanceDeviceView {
                    instance_name: None,
                    ..one()
                },
            ),
            false,
        ),
    ] {
        assert_eq!(
            answer(Some(device.clone())).is_well_formed(),
            holds,
            "{case}"
        );
        let judged = InstanceChange {
            dry_run: true,
            ..answer(Some(device.clone()))
        };
        assert!(!judged.is_well_formed(), "{case}: a dry run names none");
        let added = InstanceChange {
            kind: InstanceChangeKind::Add,
            changed_members: Vec::new(),
            ..answer(Some(device))
        };
        assert!(!added.is_well_formed(), "{case}: nor does an addition");
    }
}

#[test]
fn instance_device_k4_the_members_that_say_which_emulator_it_is_need_the_instance_quiet() {
    for member in EMULATOR_MEMBERS {
        assert_eq!(
            instance_member_change(member),
            Some(InstanceMemberChange::Quiet),
            "{member}"
        );
        assert_eq!(handset_member_change(member), None, "{member}");
        let change = InstanceChange {
            changed_members: vec![member.to_owned()],
            ..answer(None)
        };
        assert!(change.needs_quiet(), "{member}");
    }
    for member in ["instance_id", "device", "device_group", "host", "port"] {
        assert_eq!(instance_member_change(member), None, "{member}");
    }
}

// Since 0.12.201 (Workflow #513, an application moved between an emulator and a phone): what of its entry
// such a change takes, and that it always needs the instance quiet: the emulator's number or name comes or
// goes with it. Goes red when a phone's members take the restart, or when an id or a group does not.
#[test]
fn instance_device_k5_a_swap_takes_every_member_but_the_id_and_the_group() {
    for member in [
        DEVICE_MEMBER,
        APPLICATION_ID_MEMBER,
        EMULATOR_MEMBERS[0],
        BACKEND_MEMBERS[0],
        "adb_path",
        "android_user_id",
        "launch_component",
        "startup_package",
    ] {
        assert_eq!(
            swap_member_change(member),
            Some(InstanceMemberChange::Quiet),
            "{member}"
        );
    }
    for member in ["idle", "start_emulator", "scheduling"] {
        assert_eq!(
            swap_member_change(member),
            Some(InstanceMemberChange::InPlace),
            "{member}"
        );
    }
    for member in ["instance_id", "device_group", "policy.facts.instances"] {
        assert_eq!(swap_member_change(member), None, "{member}");
    }
    let change = InstanceChange {
        changed_members: vec![DEVICE_MEMBER.to_owned(), EMULATOR_MEMBERS[0].to_owned()],
        ..answer(Some(InstanceDeviceChange::between(
            emulator(3, "neutral-one", false),
            handset(DeviceSystem::Android),
        )))
    };
    assert!(change.is_well_formed());
    assert!(change.needs_quiet());

    // An emulator not found at startup has no name either. A swap still leaves a pause to check.
    let swap = InstanceDeviceChange::between(addressed(), handset(DeviceSystem::Android));
    assert!(!swap.same_name);
    let mut unnamed = InstanceChange {
        device: Some(Box::new(swap)),
        ..change
    };
    assert!(unnamed.is_well_formed());
    unnamed.device.as_mut().expect("a swap").same_name = true;
    assert!(!unnamed.is_well_formed());
}

#[test]
fn instance_device_k5_a_self_check_without_a_name_is_revision_45s() {
    let check = |accept_name: Option<&str>| RuntimeOperation::SelfCheckInstance {
        instance_alias: ALIAS.to_owned(),
        accept_name: accept_name.map(str::to_owned),
    };
    let before = r#"{"operation":"self_check_instance","instance_alias":"neutral.instance"}"#;
    let asked = before.replace('}', r#","accept_name":"neutral one"}"#);
    for (written, name) in [(before, None), (asked.as_str(), Some("neutral one"))] {
        assert_eq!(
            serde_json::to_string(&check(name)).expect("the request's text"),
            written
        );
        let read: RuntimeOperation = serde_json::from_str(written).expect("it reads back");
        assert!(read == check(name), "{written}");
        read.validate().expect("a request of either form");
    }
    let longest = "n".repeat(crate::MAX_DISCOVERED_INSTANCE_NAME_BYTES);
    check(Some(&longest))
        .validate()
        .expect("the longest name a binding records");
    for name in ["", "neutral\u{7}one", &format!("{longest}n")] {
        let refused = check(Some(name)).validate().expect_err("no such name");
        assert_eq!(
            refused.code().as_str(),
            RuntimeContractCode::InvalidAcceptedEmulatorName.as_str()
        );
    }
}
