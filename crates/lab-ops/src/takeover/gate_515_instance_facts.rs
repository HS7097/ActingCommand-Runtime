// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #515 INSTANCE-FACTS (contracts/lab-two-entries.md §9.3, "Taking an application over"):
// the members of an application's device are read from each application's own configuration fact,
// `config.parameters.instance.<instance id>` (its row `instance.<instance id>.device_group`), never
// from the one `config.parameters.instance` of a build before the split. Over snapshots; no
// Runtime, no clock; made-up aliases.
// - m1: two applications of one group and one of another, each with its own fact: the named one
//   and the other member of its group, in the status's order; the old one fact, which puts the
//   third application in the named group, is not read.
// - m2: an application whose own fact names no group is alone; a snapshot without the named
//   application's fact is `config_facts_missing`, and so is one without another application's
//   when the named one names a group (no application is left out of the device unread); a fact of
//   the named application that is no record list is `invalid_fact_snapshot_record`.

use super::*;
use actingcommand_contract::{
    ConfigParameterSource, IdentifierIssuer, InstanceId, OriginModule, RuntimeFactRecord,
    config_parameters_fact_key,
};
use std::collections::BTreeMap;

const A: &str = "neutral.a";
const B: &str = "neutral.b";
const C: &str = "neutral.c";
const GROUP: &str = "device.one";
const OTHER_GROUP: &str = "device.two";

fn instance() -> InstanceId {
    *IdentifierIssuer::new()
        .expect("identifier issuer")
        .mint_instance_id()
        .expect("instance id")
        .transport()
}

/// The status of `applications`, each an alias and a registry id.
fn status_of(applications: &[(&str, InstanceId)]) -> RuntimeControlPlaneStatus {
    let owner_epoch = *IdentifierIssuer::new()
        .expect("identifier issuer")
        .mint_owner_epoch()
        .expect("owner epoch")
        .transport();
    RuntimeControlPlaneStatus::new(
        owner_epoch,
        applications
            .iter()
            .map(|(alias, id)| {
                RuntimeInstanceStatus::new(*alias, *id, false, 0, false, false, false)
                    .expect("instance status")
            })
            .collect(),
    )
    .expect("status")
}

fn text_of(id: InstanceId) -> String {
    match json!(id) {
        Value::String(text) => text,
        other => panic!("an instance id is a string: {other}"),
    }
}

/// The device group row of the application `id`.
fn group_row(id: InstanceId, group: &str) -> BTreeMap<String, FactScalar> {
    BTreeMap::from([
        (
            "key".to_owned(),
            FactScalar::String(format!("instance.{}.device_group", text_of(id))),
        ),
        ("value".to_owned(), FactScalar::String(group.to_owned())),
        (
            "source".to_owned(),
            FactScalar::String(ConfigParameterSource::Explicit.as_str().to_owned()),
        ),
        ("settable".to_owned(), FactScalar::Boolean(false)),
    ])
}

/// The Runtime-scoped fact `key` holding `rows`.
fn fact(key: String, rows: Vec<BTreeMap<String, FactScalar>>) -> RuntimeFactRecord {
    RuntimeFactRecord {
        scope: RuntimeFactScope::Runtime,
        key,
        value: FactValue::RecordList(rows),
        observed_at_unix_ms: 1,
        source: OriginModule::Runtime,
        ttl_ms: None,
    }
}

/// The application `id`'s own fact holding `rows`.
fn own(id: InstanceId, rows: Vec<BTreeMap<String, FactScalar>>) -> RuntimeFactRecord {
    fact(config_instance_parameters_fact_key(&text_of(id)), rows)
}

fn snapshot(records: Vec<RuntimeFactRecord>) -> RuntimeFactSnapshot {
    RuntimeFactSnapshot {
        schema_version: "neutral".to_owned(),
        ledger_position: 1,
        taken_at_unix_ms: 1,
        snapshot_id: 1,
        part: 1,
        parts: 1,
        records,
    }
}

/// The aliases of the members of `named`'s device, or the refusal's code.
fn member_aliases(
    status: &RuntimeControlPlaneStatus,
    named: &str,
    facts: &RuntimeFactSnapshot,
) -> Result<Vec<String>, String> {
    let named = status
        .instances()
        .iter()
        .find(|instance| instance.instance_alias() == named)
        .expect("the named application");
    members(status, named, facts)
        .map(|members| {
            members
                .iter()
                .map(|member| member.instance_alias().to_owned())
                .collect()
        })
        .map_err(|refused| refused.code().as_str().to_owned())
}

#[test]
fn instance_facts_m1_the_members_are_read_from_each_application_s_own_fact() {
    let (a, b, c) = (instance(), instance(), instance());
    let status = status_of(&[(A, a), (B, b), (C, c)]);
    let facts = snapshot(vec![
        own(a, vec![group_row(a, GROUP)]),
        own(b, vec![group_row(b, GROUP)]),
        own(c, vec![group_row(c, OTHER_GROUP)]),
        // The old one fact puts C in A's group: never read.
        fact(
            config_parameters_fact_key("instance"),
            vec![group_row(a, GROUP), group_row(c, GROUP)],
        ),
    ]);
    assert_eq!(
        member_aliases(&status, A, &facts),
        Ok(vec![A.to_owned(), B.to_owned()])
    );
    assert_eq!(
        member_aliases(&status, B, &facts),
        Ok(vec![B.to_owned(), A.to_owned()])
    );
    assert_eq!(member_aliases(&status, C, &facts), Ok(vec![C.to_owned()]));
}

#[test]
fn instance_facts_m2_a_missing_or_unreadable_own_fact_is_refused_and_no_group_is_alone() {
    let (a, b) = (instance(), instance());
    let status = status_of(&[(A, a), (B, b)]);
    // No group row in its own fact: alone, whatever the old fact says.
    let alone = snapshot(vec![
        own(a, Vec::new()),
        own(b, vec![group_row(b, GROUP)]),
        fact(
            config_parameters_fact_key("instance"),
            vec![group_row(a, GROUP)],
        ),
    ]);
    assert_eq!(member_aliases(&status, A, &alone), Ok(vec![A.to_owned()]));
    // The named application's own fact missing, even with the old fact there.
    let without_named = snapshot(vec![
        own(b, vec![group_row(b, GROUP)]),
        fact(
            config_parameters_fact_key("instance"),
            vec![group_row(a, GROUP)],
        ),
    ]);
    assert_eq!(
        member_aliases(&status, A, &without_named),
        Err("config_facts_missing".to_owned())
    );
    // Another application's own fact missing while the named one names a group.
    let without_other = snapshot(vec![own(a, vec![group_row(a, GROUP)])]);
    assert_eq!(
        member_aliases(&status, A, &without_other),
        Err("config_facts_missing".to_owned())
    );
    // The named application's own fact is no record list.
    let mut unreadable = own(a, Vec::new());
    unreadable.value = FactValue::Integer(1);
    assert_eq!(
        member_aliases(&status, A, &snapshot(vec![unreadable])),
        Err("invalid_fact_snapshot_record".to_owned())
    );
}
