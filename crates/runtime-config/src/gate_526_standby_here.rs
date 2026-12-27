// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #526 rest here (`actingd-config` revision 69; `contracts/device-group.md`, "The member the
// device rests on"): `idle.rest_device_here`, in an instance's entry alone. d8: at most one member of
// a device group of several has it `true`, in the file and through an instruction, and one request
// moves it from one member to another; without it nothing is rendered of it; a start whose file rests
// the device on another member drops the restored values of this key alone. Neutral fixtures only.

use super::*;
use crate::idle::{REST_DEVICE_HERE, RETURN_HOME_MIN_GAP_MS};
use actingcommand_contract::{ConfigSettingChange, FactScalar, RuntimeConfigManifest};
use serde_json::{Value, json};

/// Two members of the group `device.one` and an instance alone on its device.
const FIRST: &str = "instance_6123456789abcdef0123456789abcdef";
const SECOND: &str = "instance_7123456789abcdef0123456789abcdef";
const LONE: &str = "instance_8123456789abcdef0123456789abcdef";
/// The defaults file's ladder profile without `emulator_restart` (MAPP-1).
const PROFILE: &str = "without_emulator_restart";
const DEVICE: DeviceBounds = DeviceBounds {
    application_stop_ms: 60_000,
    emulator_stop_ms: 200_000,
    emulator_start_ms: 190_000,
};

fn context() -> CheckContext {
    CheckContext::new(5_000, DEVICE)
}

fn stamp() -> InstructionStamp {
    InstructionStamp {
        set_unix_ms: 1,
        set_in_owner_epoch: "epoch".to_owned(),
        request_id: "request".to_owned(),
        channel: None,
    }
}

fn change(key: &str, value: Option<Value>) -> ConfigSettingChange {
    ConfigSettingChange {
        key: key.to_owned(),
        value,
    }
}

fn here(instance_id: &str) -> String {
    instance_key(instance_id, REST_DEVICE_HERE)
}

/// The two members under `none` and the lone instance under `return_home`, each with its entry's
/// `rest_device_here` (none: its entry does not name it), over the shipped defaults.
fn configured(rests: [Option<bool>; 3]) -> EffectiveConfig {
    let entries = [
        (FIRST, "neutral.a", Some("device.one")),
        (SECOND, "neutral.b", Some("device.one")),
        (LONE, "neutral.c", None),
    ]
    .into_iter()
    .zip(rests)
    .map(|((instance_id, alias, group), rest)| {
        let mut entry = json!({"instance_id": instance_id, "alias": alias});
        entry["idle"] = json!({"action": if group.is_some() { "none" } else { "return_home" }});
        if let Some(group) = group {
            entry["device_group"] = json!(group);
            entry["recovery_ladder_profile"] = json!(PROFILE);
        }
        if let Some(rest) = rest {
            entry["idle"]["rest_device_here"] = json!(rest);
        }
        entry
    })
    .collect::<Vec<_>>();
    let parameters = render_parameters(
        &mechanism_rows(),
        &[FIRST.to_owned(), SECOND.to_owned(), LONE.to_owned()],
        &DefaultsFile::shipped()
            .expect("the shipped defaults file parses")
            .1,
        &json!({"instances": entries}),
        &|_| None,
    )
    .expect("every key resolves");
    EffectiveConfig::from_manifest(&RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters,
    })
    .expect("every key is in the key table")
}

/// The refusal of a group rested on two members, on the second one's key.
fn assert_refused(failure: &ConfigFailure, second: &str) {
    assert_eq!(
        (
            failure.failure_code(),
            failure.config_key(),
            failure.problem()
        ),
        (
            ConfigCode::ConfigValueInvalid,
            here(second).as_str(),
            Some(ConfigValueProblem::SectionCheck)
        )
    );
}

// The key itself: the entry takes it, the section refuses it; a configuration without it renders the
// rows it rendered before and rests on no member; a value that is no boolean is refused; it is daily.
// On an instance alone on its device it passes beside a member's. The gaps read are the member's own
// or the section's, under `none` too.
#[test]
fn here_c1_an_instance_names_it_and_the_section_does_not() {
    let member = json!({"rest_device_here": true});
    serde_json::from_value::<InstanceIdleFile>(member.clone()).expect("the entry's member");
    serde_json::from_value::<IdleFile>(member).expect_err("the section has none");
    assert!(
        find_row(REST_DEVICE_HERE).is_none(),
        "no section key of the name"
    );
    assert_eq!(ui_tier(&here(FIRST)), UiTier::Daily);

    let without = configured([None, None, None]);
    without.check(&context()).expect("the file passes");
    assert!(
        without
            .manifest()
            .parameters
            .iter()
            .all(|parameter| !parameter.key.ends_with(REST_DEVICE_HERE)),
        "a configuration without the key renders nothing of it"
    );
    assert_eq!(without.rest_device_here(FIRST), Ok(None));
    let failure = without
        .apply(
            &[change(&here(FIRST), Some(json!("yes")))],
            &stamp(),
            &context(),
        )
        .expect_err("no boolean");
    assert_eq!(failure.problem(), Some(ConfigValueProblem::WrongType));

    let named = configured([None, Some(true), Some(true)]);
    named
        .check(&context())
        .expect("one member, and an instance alone on its device");
    assert_eq!(named.rest_device_here(FIRST), Ok(None));
    let gaps = |home: u64| {
        Ok(Some(RestDeviceHere {
            return_home_min_gap_ms: home,
            min_gap_ms: 1_800_000,
        }))
    };
    assert_eq!(named.rest_device_here(SECOND), gaps(600_000));
    assert_eq!(
        named.idle(SECOND),
        without.idle(SECOND),
        "no other idle key moves with it"
    );
    let own = named
        .apply(
            &[change(
                &instance_key(SECOND, RETURN_HOME_MIN_GAP_MS),
                Some(json!(120_000)),
            )],
            &stamp(),
            &context(),
        )
        .expect("the member's own gap")
        .config;
    assert_eq!(own.rest_device_here(SECOND), gaps(120_000));
}

// d8: two members `true` are refused on the second one's key, in the file and through an instruction,
// which changes nothing; one request that takes it from one member (`false`, or cleared) and gives it
// to the other passes.
#[test]
fn here_d8_a_group_rests_on_one_member_and_one_request_moves_it() {
    let failure = configured([Some(true), Some(true), None])
        .check(&context())
        .expect_err("two members in the file");
    assert_refused(&failure, SECOND);

    let first = configured([None, None, None])
        .apply(
            &[change(&here(FIRST), Some(json!(true)))],
            &stamp(),
            &context(),
        )
        .expect("one member")
        .config;
    let failure = first
        .apply(
            &[change(&here(SECOND), Some(json!(true)))],
            &stamp(),
            &context(),
        )
        .map(|_| ())
        .expect_err("a second member");
    assert_refused(&failure, SECOND);
    assert!(first.rest_device_here(FIRST).is_ok_and(|on| on.is_some()));

    for given_up in [Some(json!(false)), None] {
        let moved = first
            .apply(
                &[
                    change(&here(FIRST), given_up.clone()),
                    change(&here(SECOND), Some(json!(true))),
                ],
                &stamp(),
                &context(),
            )
            .expect("moved in one request")
            .config;
        assert_eq!(moved.rest_device_here(FIRST), Ok(None), "{given_up:?}");
        assert!(
            moved.rest_device_here(SECOND).is_ok_and(|on| on.is_some()),
            "{given_up:?}"
        );
    }
}

// A start: an instruction that rested the device on the second member is kept while the file rests it
// on none. Once the file rests it on the first, the restored value of this key is dropped, noted, and
// every other restored value of the instances is kept.
#[test]
fn here_c2_a_start_keeps_the_files_word_over_a_second_member() {
    let gap = instance_key(FIRST, RETURN_HOME_MIN_GAP_MS);
    let set = configured([None, None, None])
        .apply(
            &[
                change(&here(SECOND), Some(json!(true))),
                change(&gap, Some(json!(120_000))),
            ],
            &stamp(),
            &context(),
        )
        .expect("the instruction")
        .config;

    let mut same = configured([None, None, None]);
    let notes = same
        .restore(&set.override_rows(), &context())
        .expect("the rows are this build's");
    assert!(notes.is_empty(), "{notes:?}");
    assert!(same.rest_device_here(SECOND).is_ok_and(|on| on.is_some()));

    let mut changed = configured([Some(true), None, None]);
    let notes = changed
        .restore(&set.override_rows(), &context())
        .expect("the rows are this build's");
    assert_eq!(
        notes
            .iter()
            .map(|note| (note.note, note.config_key.as_str()))
            .collect::<Vec<_>>(),
        [(ConfigCode::ConfigOverrideDropped, here(SECOND).as_str())]
    );
    assert_eq!(changed.rest_device_here(SECOND), Ok(None));
    assert!(changed.rest_device_here(FIRST).is_ok_and(|on| on.is_some()));
    assert_eq!(changed.value(&gap), Some(&FactScalar::DurationMs(120_000)));
    changed.check(&context()).expect("what is in effect passes");
}
