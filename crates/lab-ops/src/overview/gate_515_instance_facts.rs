// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #515 INSTANCE-FACTS (contracts/runtime-config.md, "Records"): the overview reads an
// instance's template allowance from the instance's own configuration fact,
// `config.parameters.instance.<instance id>`, and its one fact read asks for every instance's by
// their one prefix. Over snapshots; no Runtime, no clock; made-up registry ids.
// - o1: each instance's allowance is its own fact's, beside another instance's fact and the one
//   `config.parameters.instance` of a build before the split (still holding rows here, which the
//   first start of a build of the split records empty), which is never read; an instance whose fact
//   holds no such row, or that has no fact of its own, has none.
// - o2: the prefixes of the overview's read keep every instance's own fact and not the old one.

use super::*;
use actingcommand_contract::{
    CONFIG_INSTANCE_PARAMETERS_FACT_PREFIX, ConfigParameterSource, IdentifierIssuer, OriginModule,
    RuntimeFactRecord, config_instance_parameters_fact_key, config_parameters_fact_key,
};
use std::collections::BTreeMap;

fn instance() -> InstanceId {
    *IdentifierIssuer::new()
        .expect("identifier issuer")
        .mint_instance_id()
        .expect("instance id")
        .transport()
}

/// The registry id of `instance` as its configuration keys name it.
fn id_text(instance: InstanceId) -> String {
    match json!(instance) {
        Value::String(text) => text,
        other => panic!("an instance id is a string: {other}"),
    }
}

/// The template allowance row of `instance` at `milli`.
fn allowance_row(instance: InstanceId, milli: i64) -> BTreeMap<String, FactScalar> {
    BTreeMap::from([
        (
            "key".to_owned(),
            FactScalar::String(format!(
                "instance.{}.execution.template_allowance_milli",
                id_text(instance)
            )),
        ),
        ("value".to_owned(), FactScalar::Integer(milli)),
        (
            "source".to_owned(),
            FactScalar::String(ConfigParameterSource::Explicit.as_str().to_owned()),
        ),
        ("settable".to_owned(), FactScalar::Boolean(true)),
    ])
}

/// The Runtime-scoped configuration fact `key` holding `rows`.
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

#[test]
fn instance_facts_o1_the_allowance_is_the_instance_s_own_fact_s() {
    let (first, second, without) = (instance(), instance(), instance());
    let own = |instance: InstanceId| config_instance_parameters_fact_key(&id_text(instance));
    let old = || {
        // The old one fact, holding another value of the first and one of the third.
        fact(
            config_parameters_fact_key("instance"),
            vec![allowance_row(first, 70), allowance_row(without, 70)],
        )
    };
    let facts = snapshot(vec![
        fact(own(first), vec![allowance_row(first, 30)]),
        fact(own(second), vec![allowance_row(second, 20)]),
        old(),
    ]);
    assert_eq!(template_allowance_milli(&facts, first), Some(30));
    assert_eq!(template_allowance_milli(&facts, second), Some(20));
    assert_eq!(template_allowance_milli(&facts, without), None);
    // Only the old fact: none.
    assert_eq!(
        template_allowance_milli(&snapshot(vec![old()]), first),
        None
    );
    // A fact of its own without the row: none, whatever another instance's fact holds.
    let facts = snapshot(vec![
        fact(own(first), Vec::new()),
        fact(own(second), vec![allowance_row(second, 20)]),
    ]);
    assert_eq!(template_allowance_milli(&facts, first), None);
}

#[test]
fn instance_facts_o2_the_overview_asks_every_instance_s_own_fact_and_not_the_old_one() {
    let prefixes = overview_fact_prefixes();
    assert!(
        prefixes
            .iter()
            .any(|prefix| prefix == CONFIG_INSTANCE_PARAMETERS_FACT_PREFIX),
        "{prefixes:?}"
    );
    let own = config_instance_parameters_fact_key(&id_text(instance()));
    assert!(
        prefixes
            .iter()
            .any(|prefix| own.starts_with(prefix.as_str())),
        "{own}: {prefixes:?}"
    );
    let old = config_parameters_fact_key("instance");
    assert!(
        !prefixes
            .iter()
            .any(|prefix| old.starts_with(prefix.as_str())),
        "{old}: {prefixes:?}"
    );
}
