// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #515 INSTANCE-FACTS (contracts/runtime-fact-store.md, "Configuration manifest";
// contracts/runtime-config.md, "Records"): each instance's parameter rows are a fact of their own,
// `config.parameters.instance.<instance id>`, so the number of instances no longer adds to one
// record. Pure: no Runtime, no clock; made-up registry ids and member names.
// - i1: the fact section of a key: one instance's `instance.<instance id>` for a per-instance key,
//   a member with dots too; the key's section for every other key, `instance` for a key that names
//   no instance and member.
// - i2: a manifest of 12 instances of 25 rows each beside two sections passes its check, though the
//   instances' rows together (300) pass one record's bound; its fact sections are the 12
//   instances' and the two sections, none `instance`, and it yields 12 instance facts of 25 rows,
//   each passing the record check and holding its own instance's rows alone, in manifest order.
// - i3: a row is the same whichever fact carries it: the members of a row of an instance's fact
//   are, field by field, the members the one `instance` fact's row had before the split
//   (`{key, value, source, settable}`, `key` the whole key), as a section's row's are.
// - i4: the bound of a fact section still holds per instance: 256 rows of one instance pass, 257
//   are refused by the manifest check (`config_manifest_parameters_too_many`) and their fact by the
//   record check (`runtime_fact_record_list_too_large`).
// - i5: a record list past its row bound is refused `runtime_fact_record_list_too_large`, and the
//   refusal's values name the record (`fact_key`) and its rows (`count`) against the bound
//   (`limit_count`); a row past the field bound names its fields against that bound; a record
//   within both bounds adds nothing, and another refusal is left as it is.
// - i6 (External runners E0): the bytes a record is measured by are those of a sealed snapshot part
//   holding it alone with every number at its widest: at exactly one part's bound that part is
//   sealed and the record passes the check before a write; one byte more passes the read check, as
//   before, but no part is sealed with it and the check before a write refuses it
//   `runtime_fact_snapshot_payload_too_large`, its values the record's key and its bytes against the
//   bound. An observation time does not change the bytes.

use super::*;
use crate::outcome::Outcome;
use serde_json::json;

const INSTANCES: usize = 12;
const ROWS_PER_INSTANCE: usize = 25;

/// The registry id of instance `index`, as its configuration keys name it.
fn instance_id(index: usize) -> String {
    format!("instance_{index:032x}")
}

/// `rows` per-instance parameters of the instance `id`, some of their members with dots, each
/// source and settable in turn.
fn instance_parameters(id: &str, rows: usize) -> Vec<ConfigParameter> {
    (0..rows)
        .map(|row| ConfigParameter {
            key: format!("instance.{id}.group_{}.member_{row}", row % 3),
            value: FactScalar::Integer(i64::try_from(row).expect("a small row")),
            source: if row % 2 == 0 {
                ConfigParameterSource::Default
            } else {
                ConfigParameterSource::Explicit
            },
            settable: row % 2 == 0,
        })
        .collect()
}

/// A parameter of a section.
fn section_parameter(key: &str) -> ConfigParameter {
    ConfigParameter {
        key: key.to_owned(),
        value: FactScalar::Boolean(true),
        source: ConfigParameterSource::Default,
        settable: true,
    }
}

/// The manifest of `instances` instances of `rows` rows each, after two section keys.
fn manifest(instances: usize, rows: usize) -> RuntimeConfigManifest {
    let mut parameters = vec![
        section_parameter("scheduling.remedy.enabled"),
        section_parameter("bind_port"),
    ];
    for index in 0..instances {
        parameters.extend(instance_parameters(&instance_id(index), rows));
    }
    RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters,
    }
}

/// The rows of a record list.
fn rows_of(record: &RuntimeFactRecord) -> &[BTreeMap<String, FactScalar>] {
    match &record.value {
        FactValue::RecordList(rows) => rows,
        other => panic!("{} is a record list: {other:?}", record.key),
    }
}

/// The row the one `instance` fact carried for `parameter` before the split, as every section's
/// fact carries its rows: exactly `{key, value, source, settable}`.
fn row_before_the_split(parameter: &ConfigParameter) -> BTreeMap<String, FactScalar> {
    BTreeMap::from([
        ("key".to_owned(), FactScalar::String(parameter.key.clone())),
        ("value".to_owned(), parameter.value.clone()),
        (
            "source".to_owned(),
            FactScalar::String(parameter.source.as_str().to_owned()),
        ),
        (
            "settable".to_owned(),
            FactScalar::Boolean(parameter.settable),
        ),
    ])
}

#[test]
fn instance_facts_i1_a_per_instance_key_belongs_to_its_instance_s_own_fact() {
    let id = instance_id(7);
    for (key, section) in [
        (
            format!("instance.{id}.touch_backend"),
            format!("instance.{id}"),
        ),
        (
            format!("instance.{id}.scheduling.day_boundary.quiet"),
            format!("instance.{id}"),
        ),
        (
            "scheduling.remedy.enabled".to_owned(),
            "scheduling".to_owned(),
        ),
        ("bind_port".to_owned(), CONFIG_TOP_LEVEL_SECTION.to_owned()),
        (
            "instance.member".to_owned(),
            CONFIG_INSTANCE_SECTION.to_owned(),
        ),
        (
            "instance..member".to_owned(),
            CONFIG_INSTANCE_SECTION.to_owned(),
        ),
    ] {
        assert_eq!(config_parameter_fact_section(&key), section, "{key}");
    }
    // The key of the instance's fact, under the one prefix of the instances' facts.
    let key = config_instance_parameters_fact_key(&id);
    assert_eq!(key, format!("config.parameters.instance.{id}"));
    assert_eq!(key, config_parameters_fact_key(&format!("instance.{id}")));
    assert!(key.starts_with(CONFIG_INSTANCE_PARAMETERS_FACT_PREFIX));
    assert!(key.starts_with(CONFIG_PARAMETERS_FACT_PREFIX));
    assert_eq!(validate_runtime_fact_key(&key), Ok(()));
}

#[test]
fn instance_facts_i2_twelve_instances_of_twenty_five_rows_are_twelve_facts_that_each_pass() {
    let manifest = manifest(INSTANCES, ROWS_PER_INSTANCE);
    assert_eq!(manifest.validate(), Ok(()));
    // Together the instances' rows pass one record's bound: the one `instance` fact could not
    // carry them.
    let together = manifest
        .parameters
        .iter()
        .filter(|parameter| config_parameter_section(&parameter.key) == CONFIG_INSTANCE_SECTION)
        .count();
    assert_eq!(together, INSTANCES * ROWS_PER_INSTANCE);
    assert!(together > MAX_RUNTIME_FACT_RECORD_ROWS, "{together}");

    let ids = (0..INSTANCES).map(instance_id).collect::<Vec<_>>();
    let mut expected_sections = ids
        .iter()
        .map(|id| format!("instance.{id}"))
        .chain(["scheduling".to_owned(), CONFIG_TOP_LEVEL_SECTION.to_owned()])
        .collect::<Vec<_>>();
    expected_sections.sort();
    assert_eq!(manifest.parameter_sections(), expected_sections);

    let records = manifest.parameter_fact_records(1, OriginModule::Runtime);
    assert_eq!(records.len(), INSTANCES + 2);
    let instance_facts = records
        .iter()
        .filter(|record| {
            record
                .key
                .starts_with(CONFIG_INSTANCE_PARAMETERS_FACT_PREFIX)
        })
        .count();
    assert_eq!(instance_facts, INSTANCES);
    assert!(
        records
            .iter()
            .all(|record| record.key != config_parameters_fact_key(CONFIG_INSTANCE_SECTION)),
        "no fact of the whole `instance` section"
    );
    for id in &ids {
        let key = config_instance_parameters_fact_key(id);
        let record = records
            .iter()
            .find(|record| record.key == key)
            .unwrap_or_else(|| panic!("{key}"));
        assert_eq!(record.validate(), Ok(()), "{key}");
        assert_eq!(record.record_list_excess(), None, "{key}");
        assert_eq!(record.scope, RuntimeFactScope::Runtime, "{key}");
        assert_eq!(record.ttl_ms, None, "{key}");
        // Its own instance's rows alone, in manifest order.
        let expected = instance_parameters(id, ROWS_PER_INSTANCE)
            .iter()
            .map(row_before_the_split)
            .collect::<Vec<_>>();
        assert_eq!(rows_of(record), expected.as_slice(), "{key}");
    }
    // The sections' facts are as they were.
    for (section, key) in [
        ("scheduling", "scheduling.remedy.enabled"),
        (CONFIG_TOP_LEVEL_SECTION, "bind_port"),
    ] {
        let record = manifest.parameter_section_fact_record(section, 1, OriginModule::Runtime);
        assert_eq!(record.key, config_parameters_fact_key(section));
        assert_eq!(
            rows_of(&record),
            [row_before_the_split(&section_parameter(key))].as_slice()
        );
    }
}

#[test]
fn instance_facts_i3_a_row_keeps_every_member_of_the_row_before_the_split() {
    let manifest = manifest(INSTANCES, ROWS_PER_INSTANCE);
    let id = instance_id(3);
    let section = format!("instance.{id}");
    let record = manifest.parameter_section_fact_record(&section, 1, OriginModule::Runtime);
    assert_eq!(record.key, config_instance_parameters_fact_key(&id));
    for parameter in instance_parameters(&id, ROWS_PER_INSTANCE) {
        let row = rows_of(&record)
            .iter()
            .find(|row| row.get("key") == Some(&FactScalar::String(parameter.key.clone())))
            .unwrap_or_else(|| panic!("no row of {}", parameter.key));
        // The same members, field by field: the whole key (not the member alone), the value, the
        // source and whether it is settable, and nothing else.
        assert_eq!(
            row.keys().map(String::as_str).collect::<Vec<_>>(),
            ["key", "settable", "source", "value"],
            "{}",
            parameter.key
        );
        let before = row_before_the_split(&parameter);
        for field in ["key", "value", "source", "settable"] {
            assert_eq!(
                row.get(field),
                before.get(field),
                "{}: {field}",
                parameter.key
            );
        }
        assert_eq!(row, &before, "{}", parameter.key);
    }
    // The first row of the fact, as a reader that takes the instance from the row's own key reads
    // it.
    let FactScalar::String(first) = &rows_of(&record)[0]["key"] else {
        panic!("a row's key is text");
    };
    assert_eq!(
        first
            .strip_prefix("instance.")
            .and_then(|rest| rest.split_once('.'))
            .map(|(instance, _)| instance),
        Some(id.as_str())
    );
}

#[test]
fn instance_facts_i4_the_bound_of_a_fact_section_holds_per_instance() {
    assert_eq!(
        manifest(2, MAX_CONFIG_MANIFEST_PARAMETERS).validate(),
        Ok(())
    );
    let over = manifest(2, MAX_CONFIG_MANIFEST_PARAMETERS + 1);
    let refused = over.validate().expect_err("one instance past the bound");
    assert_eq!(
        refused.code(),
        SanitizationCode::ConfigManifestParametersTooMany.code()
    );
    let section = format!("instance.{}", instance_id(0));
    let record = over.parameter_section_fact_record(&section, 1, OriginModule::Runtime);
    let refused = record
        .validate()
        .expect_err("its fact past the record bound");
    assert_eq!(
        refused.code(),
        SanitizationCode::RuntimeFactRecordListTooLarge.code()
    );
}

#[test]
fn instance_facts_i5_a_record_list_past_its_bound_is_refused_naming_its_key_and_rows() {
    let key = config_instance_parameters_fact_key(&instance_id(0));
    let rows = instance_parameters(&instance_id(0), MAX_RUNTIME_FACT_RECORD_ROWS + 1)
        .iter()
        .map(row_before_the_split)
        .collect::<Vec<_>>();
    let record = RuntimeFactRecord {
        scope: RuntimeFactScope::Runtime,
        key: key.clone(),
        value: FactValue::RecordList(rows),
        observed_at_unix_ms: 1,
        source: OriginModule::Runtime,
        ttl_ms: None,
    };
    let refused = record.validate().expect_err("past the row bound");
    assert_eq!(
        refused.code(),
        SanitizationCode::RuntimeFactRecordListTooLarge.code()
    );
    assert_eq!(
        record.record_list_excess(),
        Some((
            MAX_RUNTIME_FACT_RECORD_ROWS + 1,
            MAX_RUNTIME_FACT_RECORD_ROWS
        ))
    );
    let outcome = record.with_refusal_values(Outcome::new(refused.code()));
    assert_eq!(
        outcome.code().as_str(),
        "runtime_fact_record_list_too_large"
    );
    assert_eq!(outcome.value("fact_key"), Some(&json!(key)));
    assert_eq!(outcome.value("count"), Some(&json!(257)));
    assert_eq!(outcome.value("limit_count"), Some(&json!(256)));

    // A row past the field bound: its fields against that bound.
    let wide = (0..=MAX_RUNTIME_FACT_RECORD_FIELDS)
        .map(|field| (format!("field_{field}"), FactScalar::Integer(1)))
        .collect::<BTreeMap<_, _>>();
    let widest = RuntimeFactRecord {
        value: FactValue::RecordList(vec![wide]),
        ..record.clone()
    };
    let refused = widest.validate().expect_err("past the field bound");
    assert_eq!(
        refused.code(),
        SanitizationCode::RuntimeFactRecordListTooLarge.code()
    );
    let outcome = widest.with_refusal_values(Outcome::new(refused.code()));
    assert_eq!(outcome.value("fact_key"), Some(&json!(key)));
    assert_eq!(outcome.value("count"), Some(&json!(65)));
    assert_eq!(outcome.value("limit_count"), Some(&json!(64)));

    // Within both bounds nothing is added; another refusal is left as it is.
    let within = RuntimeFactRecord {
        value: FactValue::RecordList(Vec::new()),
        ..record.clone()
    };
    assert_eq!(within.record_list_excess(), None);
    let bare = Outcome::new(SanitizationCode::RuntimeFactRecordListTooLarge);
    assert_eq!(within.with_refusal_values(bare.clone()), bare);
    let other = Outcome::new(SanitizationCode::InvalidRuntimeFactKey);
    assert_eq!(record.with_refusal_values(other.clone()), other);
}

/// i6: the snapshot part that holds `record` alone, every number at its widest.
fn widest_part(record: &RuntimeFactRecord) -> RuntimeFactSnapshot {
    RuntimeFactSnapshot {
        schema_version: RUNTIME_FACT_SCHEMA_VERSION.to_owned(),
        ledger_position: u64::MAX,
        taken_at_unix_ms: u64::MAX,
        snapshot_id: u64::MAX,
        part: u16::MAX,
        parts: u16::MAX,
        records: vec![RuntimeFactRecord {
            observed_at_unix_ms: u64::MAX,
            ..record.clone()
        }],
    }
}

#[test]
fn instance_facts_i6_a_record_no_snapshot_part_carries_is_refused_before_it_is_written() {
    let record = |bytes: usize| RuntimeFactRecord {
        scope: RuntimeFactScope::Runtime,
        key: config_parameters_fact_key(CONFIG_TOP_LEVEL_SECTION),
        value: FactValue::String("x".repeat(bytes)),
        observed_at_unix_ms: 0,
        source: OriginModule::Runtime,
        ttl_ms: None,
    };
    let room = MAX_RUNTIME_FACT_SNAPSHOT_BYTES
        - record(0).snapshot_part_bytes().expect("the record's bytes");

    let at_the_bound = record(room);
    let part = widest_part(&at_the_bound);
    assert_eq!(
        serde_json::to_vec(&part).expect("the JSON").len(),
        MAX_RUNTIME_FACT_SNAPSHOT_BYTES
    );
    assert_eq!(part.validate_for_append(), Ok(()));
    assert_eq!(at_the_bound.validate_for_append(), Ok(()));
    assert_eq!(at_the_bound.refusal(), None);
    let later = RuntimeFactRecord {
        observed_at_unix_ms: 1_700_000_000_000,
        ..at_the_bound
    };
    assert_eq!(
        later.snapshot_part_bytes(),
        Ok(MAX_RUNTIME_FACT_SNAPSHOT_BYTES)
    );

    let past = record(room + 1);
    assert_eq!(past.validate(), Ok(()), "the read check, as before");
    let too_large = SharedCode::RuntimeFactSnapshotPayloadTooLarge.code();
    for refused in [
        widest_part(&past).validate_for_append(),
        past.validate_for_append(),
    ] {
        assert_eq!(refused.expect_err("past the bound").code(), too_large);
    }
    let outcome = past.refusal().expect("the refusal");
    assert_eq!(*outcome.code(), too_large);
    assert_eq!(
        outcome.value("fact_key"),
        Some(&json!("config.parameters.top_level"))
    );
    assert_eq!(
        outcome.value("actual_bytes"),
        Some(&json!(MAX_RUNTIME_FACT_SNAPSHOT_BYTES + 1))
    );
    assert_eq!(
        outcome.value("limit_bytes"),
        Some(&json!(MAX_RUNTIME_FACT_SNAPSHOT_BYTES))
    );
}
