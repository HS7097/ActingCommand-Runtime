// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #515 INSTANCE-FACTS (contracts/runtime-config.md, "Records"): the Lab's readers of an
// instance's configuration in effect read that instance's own fact,
// `config.parameters.instance.<instance id>`, never another instance's nor the one
// `config.parameters.instance` of a build before the split (the first start of a build of the
// split records it empty; here it still holds rows, so a reader of it would answer them). Over a
// scripted Runtime (loopback, a temporary state root) whose program root declares
// `runtime-client` 29, and over snapshots. No device, no clock read; made-up aliases.
// - r1: the instance listing's backend column (`session_backend`): two registered instances, each
//   with the touch and capture backends of its own fact; the old fact, naming other backends of
//   both, is not read, and an instance without a fact of its own reports none.
// - r2: the live forms' reading (`actingcommand_lab`): an instance's template allowance and
//   template variants from its own fact, beside another instance's fact with other values and the
//   old fact with others again; an instance whose fact holds no such row has none.

use super::env_lock;
use super::gate_463_s17::{Place as LabPlace, instance, status};
use crate::cli_module::authoring::test_place;
use crate::session_backend::RuntimeBackendRead;
use actingcommand_contract::{
    ConfigParameterSource, FactScalar, FactValue, OriginModule, RUNTIME_FACT_SCHEMA_VERSION,
    RuntimeFactRecord, RuntimeFactScope, RuntimeFactSnapshot, RuntimeInstanceStatus,
    RuntimeOperation, RuntimeRequest, RuntimeResult, config_instance_parameters_fact_key,
    config_parameters_fact_key,
};
use actingcommand_runtime_client::test_support::{
    ScriptedAnswer, ScriptedConnection, ScriptedRuntime,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use tempfile::TempDir;

const FIRST: &str = "neutral.first";
const SECOND: &str = "neutral.second";
const ALONE: &str = "neutral.alone";

/// The registry id of `registered`, as its configuration keys name it.
fn id_text(registered: &RuntimeInstanceStatus) -> String {
    match serde_json::to_value(registered.instance_id()).expect("an instance id encodes") {
        Value::String(text) => text,
        other => panic!("an instance id is a string: {other}"),
    }
}

/// One parameter row: `key` explicit and settable at `value`.
fn row(key: &str, value: FactScalar) -> BTreeMap<String, FactScalar> {
    BTreeMap::from([
        ("key".to_owned(), FactScalar::String(key.to_owned())),
        ("value".to_owned(), value),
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

/// The two backend rows of the instance `id`.
fn backends(id: &str, touch: &str, capture: &str) -> Vec<BTreeMap<String, FactScalar>> {
    vec![
        row(
            &format!("instance.{id}.touch_backend"),
            FactScalar::String(touch.to_owned()),
        ),
        row(
            &format!("instance.{id}.capture_backend"),
            FactScalar::String(capture.to_owned()),
        ),
    ]
}

fn snapshot(records: Vec<RuntimeFactRecord>) -> RuntimeFactSnapshot {
    RuntimeFactSnapshot {
        schema_version: RUNTIME_FACT_SCHEMA_VERSION.to_owned(),
        ledger_position: 9,
        taken_at_unix_ms: 1,
        snapshot_id: 9,
        part: 1,
        parts: 1,
        records,
    }
}

/// A program root below `base` whose manifest declares `runtime-client` [18, 29].
fn program_root(base: &Path) -> std::path::PathBuf {
    let root = base.join("program");
    fs::create_dir_all(root.join("runtime")).expect("the runtime folder");
    let manifest = json!({
        "interfaces": {
            "schema_version": "actingcommand.component-interfaces.v1",
            "speaks": {"runtime-client": [18, 29]},
        },
    });
    fs::write(
        root.join("runtime").join("BUILD-MANIFEST.json"),
        serde_json::to_vec(&manifest).expect("a manifest"),
    )
    .expect("the manifest");
    root
}

#[test]
fn instance_facts_r1_the_listing_reads_each_instance_s_backends_from_its_own_fact() {
    let _guard = env_lock();
    let lab = LabPlace::new();
    let temp = TempDir::new().expect("tempdir");
    let root = program_root(temp.path());
    let _program = test_place::set(root.join("runtime").join("actinglab.exe"));
    let (first, second, alone) = (
        instance(FIRST, None),
        instance(SECOND, None),
        instance(ALONE, None),
    );
    let (first_id, second_id) = (id_text(&first), id_text(&second));
    let records = vec![
        fact(
            config_instance_parameters_fact_key(&first_id),
            backends(&first_id, "adb_shell_input", "adb"),
        ),
        fact(
            config_instance_parameters_fact_key(&second_id),
            backends(&second_id, "maatouch", "droidcast_raw"),
        ),
        // The old one fact, naming other backends of both: never read.
        fact(
            config_parameters_fact_key("instance"),
            [
                backends(&first_id, "minitouch", "nemu_ipc"),
                backends(&second_id, "minitouch", "nemu_ipc"),
            ]
            .concat(),
        ),
    ];
    let registered = vec![first, second, alone];
    let runtime = ScriptedRuntime::start(&lab.runtime(), move |owner_epoch| {
        vec![
            ScriptedConnection::new()
                .request(status(owner_epoch, registered))
                .request(move |request: &RuntimeRequest| {
                    let RuntimeOperation::RuntimeFactSnapshot { key_prefixes } =
                        request.operation()
                    else {
                        panic!("a read of the Runtime's facts: {:?}", request.operation());
                    };
                    let total = key_prefixes.as_ref().map(|_| 3);
                    ScriptedAnswer::completed(
                        request,
                        RuntimeResult::RuntimeFactSnapshot {
                            snapshot: snapshot(records),
                            config_version: Some(4),
                            records_total: total,
                        },
                    )
                }),
        ]
    });

    let listing = RuntimeBackendRead::now();
    assert_eq!(
        listing.summary(),
        json!({"read": true, "config_version": 4})
    );
    for (alias, id, touch, capture) in [
        (FIRST, &first_id, "adb_shell_input", "adb"),
        (SECOND, &second_id, "maatouch", "droidcast_raw"),
    ] {
        let column = listing.column(alias);
        assert_eq!(column["registered"], json!(true), "{alias}: {column}");
        assert_eq!(column["instance_id"], json!(id), "{alias}: {column}");
        assert_eq!(
            column["touch_backend"]["value"],
            json!(touch),
            "{alias}: {column}"
        );
        assert_eq!(
            column["capture_backend"]["value"],
            json!(capture),
            "{alias}: {column}"
        );
    }
    // No fact of its own: no backend in effect, whatever the old fact holds.
    let column = listing.column(ALONE);
    assert_eq!(column["touch_backend"], Value::Null, "{column}");
    assert_eq!(column["capture_backend"], Value::Null, "{column}");
    let record = runtime.finish();
    assert!(
        record.unscripted.is_empty(),
        "a connection beyond the script"
    );
}

#[test]
fn instance_facts_r2_the_live_forms_read_the_instance_s_own_fact() {
    const OWN: &str = "instance_0123456789abcdef0123456789abcdef";
    const OTHER: &str = "instance_fedcba9876543210fedcba9876543210";
    let allowance = |id: &str| format!("instance.{id}.execution.template_allowance_milli");
    let variants = |id: &str| format!("instance.{id}.execution.template_variants");
    let records = vec![
        fact(
            config_instance_parameters_fact_key(OWN),
            vec![
                row(&allowance(OWN), FactScalar::Integer(30)),
                row(
                    &variants(OWN),
                    FactScalar::String(r#"["tablet"]"#.to_owned()),
                ),
            ],
        ),
        fact(
            config_instance_parameters_fact_key(OTHER),
            vec![row(&allowance(OTHER), FactScalar::Integer(20))],
        ),
        // The old one fact, holding other values of both: never read.
        fact(
            config_parameters_fact_key("instance"),
            vec![
                row(&allowance(OWN), FactScalar::Integer(70)),
                row(
                    &variants(OTHER),
                    FactScalar::String(r#"["phone"]"#.to_owned()),
                ),
            ],
        ),
    ];
    let facts = snapshot(records);
    let read_allowance = |id: &str| {
        actingcommand_lab::instance_template_allowance(&facts, id)
            .map(|allowance| allowance.milli())
            .unwrap_or_else(|refused| panic!("{id}: {}", refused.code()))
    };
    let read_variants = |id: &str| {
        actingcommand_lab::instance_template_variants(&facts, id)
            .unwrap_or_else(|refused| panic!("{id}: {}", refused.code()))
    };
    assert_eq!(read_allowance(OWN), 30);
    assert_eq!(read_variants(OWN), ["tablet".to_owned()]);
    assert_eq!(read_allowance(OTHER), 20);
    assert_eq!(read_variants(OTHER), Vec::<String>::new());
}
