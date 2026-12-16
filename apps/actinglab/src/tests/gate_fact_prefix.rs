// SPDX-License-Identifier: AGPL-3.0-only

// FACT-PREFIX (`runtime-client` 27; contracts/runtime-fact-store.md, "Read operation"): the Lab's
// readers of the Runtime's own facts ask only their keys of a Runtime whose program root's manifest
// declares `runtime-client` 27 or later, over a scripted Runtime whose whole store passes one frame
// (its whole read refused `runtime_fact_snapshot_too_large_for_frame`). No clock is read here: the
// overview's deadline is the fixture's `unreached_deadline`, which the reads never come near.
// - l1: the overview's catalog block against a root declaring [18, 27]: its one fact read carries
//   the keys its blocks read as prefixes, of the Runtime's scope and of the instances', and the
//   overview answers the block with no warning.
// - l2: against a root declaring [18, 26]: the read is the whole one, without the member, and its
//   refusal past the frame is the overview's warning, as before, the block left out.
// - l3: the manifest's reading (`runtime_facts::by_prefixes`): no root, no manifest, a manifest of
//   another schema, one declaring 26 and one that is no JSON (its failure answered by
//   `runtime_client_max`) keep no prefixes; 27 and 28 do.
// Fix round 1 (the independent review's B1, B2 and B6), on actinglab's own reads, the program read as
// the `runtime\actinglab.exe` of a made-up installation (`cli_module::authoring::test_place`):
// - l4: from a root declaring [18, 27] whose configuration file is not there (the root is found by
//   the program's place alone), the instance settings the live forms (`do`, `ensure`, `wait`,
//   `session recover --capture`) read come from one read by the prefix `config.parameters.`, the
//   template allowance in effect among them, and so does the instance listing's backend column with
//   the settings' version.
// - l5: from a program outside any installed root, and from a root whose manifest is no JSON, the
//   read is whole and its refusal past the frame names why it was whole
//   (`install_root_unresolved`, `install_build_manifest_unreadable`) beside the refusal.

use super::gate_463_s17::{INSTANCE, Place as LabPlace, instance, status};
use super::{env_lock, unreached_deadline};
use crate::cli_module::authoring::test_place;
use crate::session_backend::{self, RuntimeBackendRead};
use actingcommand_contract::outcome::{Code, Outcome};
use actingcommand_contract::{
    CONFIG_PARAMETERS_FACT_PREFIX, ConfigParameterSource, EventActor, EventSource, FactScalar,
    FactValue, OriginModule, RUNTIME_FACT_SCHEMA_VERSION, RuntimeErrorCode, RuntimeErrorProjection,
    RuntimeFactRecord, RuntimeFactScope, RuntimeFactSnapshot, RuntimeInstanceStatus,
    RuntimeOperation, RuntimeReceiptState, RuntimeRequest, RuntimeResult,
    config_instance_parameters_fact_key,
};
use actingcommand_lab_ops::overview::{self, OverviewRequest, Place, Sections, Warning};
use actingcommand_lab_ops::runtime_facts;
use actingcommand_runtime_client::test_support::{
    ScriptedAnswer, ScriptedConnection, ScriptedRuntime,
};
use actingcommand_runtime_client::{RuntimeChannel, RuntimeClient, RuntimeClientConfig};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// The refusal of a whole read past the frame, as the Runtime's receipt carries it.
const TOO_LARGE: &str = "runtime_fact_snapshot_too_large_for_frame";
/// The keys the overview's blocks read, among the prefixes it asks (Workflow #515 INSTANCE-FACTS:
/// every instance's own `config.parameters.instance.<instance id>`, by their one prefix).
const OVERVIEW_KEYS: [&str; 7] = [
    "config.selection",
    "config.catalog",
    "config.parameters.instance.",
    "application.foreground",
    "device.system",
    "device.bound",
    "backend.selfcheck.",
];

fn connect(state_root: &Path) -> RuntimeClient {
    RuntimeClient::connect(RuntimeClientConfig::new(
        state_root,
        RuntimeChannel::Cli,
        EventActor::Cli,
        EventSource::Cli,
    ))
    .expect("runtime client")
}

/// A program root below `base` whose `runtime\BUILD-MANIFEST.json` is `manifest` (none when
/// `None`).
fn program_root(base: &Path, name: &str, manifest: Option<&[u8]>) -> PathBuf {
    let root = base.join(name);
    fs::create_dir_all(root.join("runtime")).expect("the runtime folder");
    if let Some(bytes) = manifest {
        fs::write(root.join("runtime").join("BUILD-MANIFEST.json"), bytes).expect("a manifest");
    }
    root
}

/// A manifest that declares `runtime-client` [18, `max`] under `schema`.
fn declaring(schema: &str, max: u64) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "interfaces": {
            "schema_version": schema,
            "speaks": {"runtime-client": [18, max]},
        },
    }))
    .expect("a manifest")
}

const SCHEMA: &str = "actingcommand.component-interfaces.v1";

/// The Runtime's answer to a read by prefixes: no record kept, of a store of 5000.
fn kept(request: &RuntimeRequest) -> ScriptedAnswer {
    ScriptedAnswer::completed(
        request,
        RuntimeResult::RuntimeFactSnapshot {
            snapshot: RuntimeFactSnapshot {
                schema_version: RUNTIME_FACT_SCHEMA_VERSION.to_owned(),
                ledger_position: 9,
                taken_at_unix_ms: 1,
                snapshot_id: 9,
                part: 1,
                parts: 1,
                records: Vec::new(),
            },
            config_version: Some(4),
            records_total: Some(5_000),
        },
    )
}

/// The Runtime's refusal of a whole read past the frame.
fn too_large(request: &RuntimeRequest) -> ScriptedAnswer {
    ScriptedAnswer::failed(
        request,
        RuntimeReceiptState::Denied,
        RuntimeErrorProjection::new(RuntimeErrorCode::InvalidRequest, false).receipt_outcome(
            Some(Code::relayed(TOO_LARGE).expect("a registered code")),
            None,
        ),
    )
}

/// The overview's catalog block of the Runtime of `state_root`, the program root `root`.
fn catalog_overview(state_root: &Path, root: &Path) -> overview::Overview {
    let client = connect(state_root);
    let request = OverviewRequest {
        instance: None,
        sections: Sections::parse(["catalog"]).expect("the catalog block"),
    };
    let place = Place {
        root: Some(root),
        install_root: None,
        state_root: None,
    };
    let envelope = |outcome: &Outcome| json!({"code": outcome.code().as_str()});
    let answered = overview::read(
        Ok(&client),
        &request,
        &place,
        unreached_deadline(),
        &envelope,
    );
    drop(client);
    answered.unwrap_or_else(|_| panic!("the overview"))
}

/// The `key_prefixes` of every fact read the script received.
fn fact_reads(runtime: ScriptedRuntime) -> Vec<Option<Vec<String>>> {
    let record = runtime.finish();
    assert!(
        record.unscripted.is_empty(),
        "a connection beyond the script"
    );
    record
        .connections
        .iter()
        .flat_map(|connection| connection.requests.iter())
        .filter_map(|request| match request.operation() {
            RuntimeOperation::RuntimeFactSnapshot { key_prefixes } => Some(key_prefixes.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn fact_prefix_l1_the_overview_asks_its_keys_of_a_runtime_that_declares_27() {
    let temp = TempDir::new().expect("tempdir");
    let root = program_root(temp.path(), "program", Some(&declaring(SCHEMA, 27)));
    let state_root = temp.path().join("state");
    fs::create_dir_all(&state_root).expect("the state root");
    let runtime = ScriptedRuntime::start(&state_root, |owner_epoch| {
        vec![
            ScriptedConnection::new()
                .request(status(owner_epoch, vec![instance(INSTANCE, None)]))
                .request(kept),
        ]
    });
    let answered = catalog_overview(&state_root, &root);
    let reads = fact_reads(runtime);
    assert_eq!(reads.len(), 1, "one fact read: {reads:?}");
    let prefixes = reads[0].clone().expect("the read carries its prefixes");
    for key in OVERVIEW_KEYS {
        assert!(
            prefixes.iter().any(|prefix| prefix == key),
            "{key}: {prefixes:?}"
        );
    }
    assert!(
        answered.warnings.is_empty(),
        "no warning: {}",
        answered.warnings.len()
    );
    assert!(
        answered.result.contains_key("catalog"),
        "{:?}",
        answered.result
    );
}

#[test]
fn fact_prefix_l2_a_runtime_below_27_is_read_whole_and_its_refusal_is_the_overviews_warning() {
    let temp = TempDir::new().expect("tempdir");
    let root = program_root(temp.path(), "program", Some(&declaring(SCHEMA, 26)));
    let state_root = temp.path().join("state");
    fs::create_dir_all(&state_root).expect("the state root");
    let runtime = ScriptedRuntime::start(&state_root, |owner_epoch| {
        vec![
            ScriptedConnection::new()
                .request(status(owner_epoch, vec![instance(INSTANCE, None)]))
                .request(too_large),
        ]
    });
    let answered = catalog_overview(&state_root, &root);
    assert_eq!(
        fact_reads(runtime),
        [None::<Vec<String>>],
        "the whole read, without the member"
    );
    let codes = answered
        .warnings
        .iter()
        .map(|warning| match warning {
            Warning::Runtime(error) => error.outcome().code().as_str().to_owned(),
            Warning::Outcome(outcome) => outcome.code().as_str().to_owned(),
        })
        .collect::<Vec<_>>();
    assert_eq!(codes, [TOO_LARGE], "the refusal as the overview's warning");
    assert!(
        !answered.result.contains_key("catalog"),
        "{:?}",
        answered.result
    );
}

#[test]
fn fact_prefix_l3_the_manifest_says_whether_the_runtime_keeps_prefixes() {
    let temp = TempDir::new().expect("tempdir");
    assert!(!runtime_facts::by_prefixes(None), "no program root");
    let cases: [(&str, Option<Vec<u8>>, bool); 6] = [
        ("none", None, false),
        (
            "other-schema",
            Some(declaring("another.schema.v1", 27)),
            false,
        ),
        ("declares-26", Some(declaring(SCHEMA, 26)), false),
        ("declares-27", Some(declaring(SCHEMA, 27)), true),
        ("declares-28", Some(declaring(SCHEMA, 28)), true),
        ("no-json", Some(b"{not json".to_vec()), false),
    ];
    for (name, manifest, keeps) in cases {
        let root = program_root(temp.path(), name, manifest.as_deref());
        assert_eq!(runtime_facts::by_prefixes(Some(&root)), keeps, "{name}");
    }
    let unreadable = temp.path().join("no-json");
    assert!(
        runtime_facts::runtime_client_max(&unreadable).is_err(),
        "a manifest that is no JSON is the reading's failure"
    );
    assert_eq!(
        runtime_facts::runtime_client_max(&temp.path().join("declares-27")).ok(),
        Some(Some(27))
    );
    assert_eq!(
        runtime_facts::runtime_client_max(&temp.path().join("none")).ok(),
        Some(None)
    );
}

/// The instance's template allowance in effect, in thousandths, and its touch backend, as the
/// scripted Runtime holds them.
const ALLOWANCE_MILLI: u32 = 30;
const TOUCH_BACKEND: &str = "adb_shell_input";

/// The registry id of `registered`, as its configuration keys name it.
fn id_text(registered: &RuntimeInstanceStatus) -> String {
    match serde_json::to_value(registered.instance_id()).expect("an instance id encodes") {
        Value::String(text) => text,
        other => panic!("an instance id is a string: {other}"),
    }
}

/// One row of an instance's `config.parameters.instance.<instance id>`: `key` explicit and
/// settable at `value`.
fn parameter_row(key: &str, value: FactScalar) -> BTreeMap<String, FactScalar> {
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

/// The Runtime's answer to a read of its configuration for the instance whose registry id is
/// `id`: to a read by prefixes, the instance's own `config.parameters.instance.<instance id>`
/// (Workflow #515 INSTANCE-FACTS) holding its template allowance and touch backend, of a store of
/// 5000 records, with the settings' version 4; to the whole read, the refusal past the frame.
fn configuration(request: &RuntimeRequest, id: &str) -> ScriptedAnswer {
    if !matches!(
        request.operation(),
        RuntimeOperation::RuntimeFactSnapshot {
            key_prefixes: Some(_)
        }
    ) {
        return too_large(request);
    }
    let rows = vec![
        parameter_row(
            &format!("instance.{id}.execution.template_allowance_milli"),
            FactScalar::Integer(i64::from(ALLOWANCE_MILLI)),
        ),
        parameter_row(
            &format!("instance.{id}.touch_backend"),
            FactScalar::String(TOUCH_BACKEND.to_owned()),
        ),
    ];
    ScriptedAnswer::completed(
        request,
        RuntimeResult::RuntimeFactSnapshot {
            snapshot: RuntimeFactSnapshot {
                schema_version: RUNTIME_FACT_SCHEMA_VERSION.to_owned(),
                ledger_position: 9,
                taken_at_unix_ms: 1,
                snapshot_id: 9,
                part: 1,
                parts: 1,
                records: vec![RuntimeFactRecord {
                    scope: RuntimeFactScope::Runtime,
                    key: config_instance_parameters_fact_key(id),
                    value: FactValue::RecordList(rows),
                    observed_at_unix_ms: 1,
                    source: OriginModule::Runtime,
                    ttl_ms: None,
                }],
            },
            config_version: Some(4),
            records_total: Some(5_000),
        },
    )
}

/// A scripted Runtime on `state_root` with two connections, each a `Status` naming `registered`
/// and then a read of its configuration ([`configuration`]).
fn two_configuration_reads(
    state_root: &Path,
    registered: RuntimeInstanceStatus,
) -> ScriptedRuntime {
    let id = id_text(&registered);
    let (first, second) = (id.clone(), id);
    ScriptedRuntime::start(state_root, move |owner_epoch| {
        vec![
            ScriptedConnection::new()
                .request(status(owner_epoch, vec![registered.clone()]))
                .request(move |request| configuration(request, &first)),
            ScriptedConnection::new()
                .request(status(owner_epoch, vec![registered]))
                .request(move |request| configuration(request, &second)),
        ]
    })
}

#[test]
fn fact_prefix_l4_the_live_forms_and_the_listing_read_the_configuration_past_the_frame() {
    let _guard = env_lock();
    let lab = LabPlace::new();
    let temp = TempDir::new().expect("tempdir");
    // A root declaring [18, 27] without its configuration file: found by the program's place.
    let root = program_root(temp.path(), "program", Some(&declaring(SCHEMA, 27)));
    let _program = test_place::set(root.join("runtime").join("actinglab.exe"));
    let registered = instance(INSTANCE, None);
    let id = id_text(&registered);
    let runtime = two_configuration_reads(&lab.runtime(), registered);

    // The instance's settings, by the entry `do`, `ensure` and `wait` share
    // (`under_instance_settings`).
    let settings = session_backend::instance_live_settings(INSTANCE).unwrap_or_else(|error| {
        panic!("the instance's settings: {} {}", error.code, error.message)
    });
    assert_eq!(settings.allowance.milli(), ALLOWANCE_MILLI);
    drop(settings);
    // The instance listing's backend column.
    let listing = RuntimeBackendRead::now();
    assert_eq!(
        listing.summary(),
        json!({"read": true, "config_version": 4})
    );
    let column = listing.column(INSTANCE);
    assert_eq!(column["instance_id"], json!(id), "{column}");
    assert_eq!(
        column["touch_backend"]["value"],
        json!(TOUCH_BACKEND),
        "{column}"
    );

    let prefix = Some(vec![CONFIG_PARAMETERS_FACT_PREFIX.to_owned()]);
    assert_eq!(
        fact_reads(runtime),
        [prefix.clone(), prefix],
        "each read by the prefix config.parameters. alone"
    );
}

#[test]
fn fact_prefix_l5_a_whole_read_refused_past_the_frame_names_why_it_was_whole() {
    let _guard = env_lock();
    let lab = LabPlace::new();
    let temp = TempDir::new().expect("tempdir");
    let runtime = two_configuration_reads(&lab.runtime(), instance(INSTANCE, None));
    let loose = temp.path().join("loose").join("actinglab.exe");
    let unreadable = program_root(temp.path(), "no-json", Some(b"{not json"));
    for (case, program, why) in [
        (
            "outside any installed root",
            loose,
            "install_root_unresolved",
        ),
        (
            "a manifest that is no JSON",
            unreadable.join("runtime").join("actinglab.exe"),
            "install_build_manifest_unreadable",
        ),
    ] {
        let _program = test_place::set(program);
        let Err(refused) = session_backend::instance_live_settings(INSTANCE) else {
            panic!("{case}: the settings were read from a whole read past the frame");
        };
        assert!(refused.message.contains(why), "{case}: {}", refused.message);
    }
    assert_eq!(
        fact_reads(runtime),
        [None::<Vec<String>>, None],
        "two whole reads, without the member"
    );
}
