// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #515 INSTANCE-FACTS (contracts/runtime-config.md, "Records"): each instance's rows are
// a fact of their own, `config.parameters.instance.<instance id>`. A `ConfigureSettings` still
// checks whole every section its keys touch (`AppliedSettings::sections`), and records again only
// the facts whose rows it changes (`AppliedSettings::fact_sections`): one instance's own fact for a
// key of that instance, every instance's for a section key that is the default of a per-instance
// key (with the section's own), the section's alone for any other key. Over the shipped defaults
// file, twelve instances whose rows together pass one record's bound; made-up registry ids. Pure:
// no Runtime, no clock.
// - c1: the twelve instances' configuration passes its checks and its manifest's; together their
//   rows pass a record's bound, and each instance's fact holds its own rows alone, within it.
// - c2: a key of one instance is checked with the `instance` section whole and records that
//   instance's fact alone, which is exactly the one fact whose rows changed.
// - c3: a section key that is the default of a per-instance key records the section's fact and
//   every instance's, exactly the facts whose rows changed; another key of the same section
//   records the section's alone.

use super::*;
use crate::scheduling::{DAY_BOUNDARY_QUIET, REMEDY_ENABLED};
use actingcommand_contract::{
    ConfigSettingChange, FactScalar, FactValue, MAX_RUNTIME_FACT_RECORD_ROWS, OriginModule,
    RuntimeConfigManifest, config_parameter_section,
};
use serde_json::{Value, json};
use std::collections::BTreeSet;

const INSTANCES: usize = 12;
const DEVICE: DeviceBounds = DeviceBounds {
    application_stop_ms: 60_000,
    emulator_stop_ms: 200_000,
    emulator_start_ms: 190_000,
};

/// The registry id of instance `index`, as its configuration keys name it.
fn instance_id(index: usize) -> String {
    format!("instance_{index:032x}")
}

/// The fact section of the instance `index`'s rows.
fn instance_fact(index: usize) -> String {
    format!("{INSTANCE_SECTION}.{}", instance_id(index))
}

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

fn change(key: &str, value: Value) -> ConfigSettingChange {
    ConfigSettingChange {
        key: key.to_owned(),
        value: Some(value),
    }
}

/// The configuration of twelve instances over the shipped defaults file, each naming its own
/// template allowance (a key whose default is none), as actingd renders it; it passes its checks.
fn twelve() -> EffectiveConfig {
    let ids = (0..INSTANCES).map(instance_id).collect::<Vec<_>>();
    let entries = ids
        .iter()
        .enumerate()
        .map(|(index, id)| {
            json!({
                "instance_id": id,
                "alias": format!("node.{index}"),
                "execution": {"template_allowance_milli": 30},
            })
        })
        .collect::<Vec<_>>();
    let (_, defaults) = DefaultsFile::shipped().expect("the shipped defaults file parses");
    let mut parameters = render_parameters(
        &mechanism_rows(),
        &ids,
        &defaults,
        &json!({ "instances": entries }),
        &|_| None,
    )
    .expect("every key resolves");
    annotate_settable(&mut parameters).expect("every key is in the key table");
    let config = EffectiveConfig::from_manifest(&RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters,
    })
    .expect("every key is in the key table");
    config.check(&context()).expect("the file passes");
    config
}

/// The fact sections whose fact differs between the configurations `before` and `after`.
fn changed_facts(before: &EffectiveConfig, after: &EffectiveConfig) -> BTreeSet<String> {
    let (before, after) = (before.manifest(), after.manifest());
    let sections = before
        .parameter_sections()
        .into_iter()
        .chain(after.parameter_sections())
        .collect::<BTreeSet<_>>();
    sections
        .into_iter()
        .filter(|section| {
            before.parameter_section_fact_record(section, 0, OriginModule::Runtime)
                != after.parameter_section_fact_record(section, 0, OriginModule::Runtime)
        })
        .map(str::to_owned)
        .collect()
}

#[test]
fn instance_facts_c1_twelve_rendered_instances_are_twelve_facts_each_within_the_bound() {
    let manifest = twelve().manifest();
    assert_eq!(manifest.validate(), Ok(()));
    let together = manifest
        .parameters
        .iter()
        .filter(|parameter| config_parameter_section(&parameter.key) == INSTANCE_SECTION)
        .count();
    assert!(together > MAX_RUNTIME_FACT_RECORD_ROWS, "{together}");
    let sections = manifest.parameter_sections();
    assert!(!sections.contains(&INSTANCE_SECTION), "{sections:?}");
    let mut rows_seen = 0;
    for index in 0..INSTANCES {
        let section = instance_fact(index);
        assert!(sections.contains(&section.as_str()), "{section}");
        let record = manifest.parameter_section_fact_record(&section, 1, OriginModule::Runtime);
        assert_eq!(record.validate(), Ok(()), "{section}");
        let FactValue::RecordList(rows) = &record.value else {
            panic!("{section} is a record list");
        };
        assert!(!rows.is_empty(), "{section}");
        assert!(rows.len() <= MAX_RUNTIME_FACT_RECORD_ROWS, "{section}");
        let own = format!("{section}.");
        assert!(
            rows.iter().all(|row| matches!(
                row.get("key"),
                Some(FactScalar::String(key)) if key.starts_with(&own)
            )),
            "{section}: {rows:?}"
        );
        rows_seen += rows.len();
    }
    assert_eq!(rows_seen, together);
}

#[test]
fn instance_facts_c2_a_key_of_one_instance_records_that_instance_s_fact_alone() {
    let config = twelve();
    let key = instance_key(&instance_id(4), DAY_BOUNDARY_QUIET);
    let applied = config
        .apply(&[change(&key, json!(false))], &stamp(), &context())
        .expect("the instance's key is settable");
    // Checked with the whole `instance` section, as before the split.
    assert!(
        applied.sections.contains(INSTANCE_SECTION),
        "{:?}",
        applied.sections
    );
    // Recorded again: the instance's own fact alone, the one fact whose rows changed.
    assert_eq!(applied.fact_sections, BTreeSet::from([instance_fact(4)]));
    assert_eq!(
        changed_facts(&config, &applied.config),
        applied.fact_sections
    );
}

#[test]
fn instance_facts_c3_a_section_default_of_every_instance_records_every_instance_s_fact() {
    let config = twelve();
    // `scheduling.day_boundary.quiet` is the default of each instance's own key.
    let applied = config
        .apply(
            &[change(DAY_BOUNDARY_QUIET, json!(false))],
            &stamp(),
            &context(),
        )
        .expect("the section key is settable");
    assert!(
        applied.sections.contains("scheduling"),
        "{:?}",
        applied.sections
    );
    assert!(
        applied.sections.contains(INSTANCE_SECTION),
        "{:?}",
        applied.sections
    );
    let mut every = (0..INSTANCES).map(instance_fact).collect::<BTreeSet<_>>();
    every.insert("scheduling".to_owned());
    assert_eq!(applied.fact_sections, every);
    assert_eq!(changed_facts(&config, &applied.config), every);

    // Another key of the section, the default of no instance's key: the section's fact alone.
    let applied = config
        .apply(
            &[change(REMEDY_ENABLED, json!(false))],
            &stamp(),
            &context(),
        )
        .expect("the section key is settable");
    let section = BTreeSet::from(["scheduling".to_owned()]);
    assert_eq!(applied.fact_sections, section);
    assert_eq!(changed_facts(&config, &applied.config), section);
}
