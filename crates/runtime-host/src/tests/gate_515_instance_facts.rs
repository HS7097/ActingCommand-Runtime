// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #515 INSTANCE-FACTS (contracts/runtime-config.md, "Records"; contracts/runtime-fact-
// store.md, "Configuration manifest"): the host records each instance's parameter rows as a fact
// of its own, `config.parameters.instance.<instance id>`, so a start of many instances no longer
// passes one record's bound. Eleven fixture instances (no device endpoint, so none is prepared)
// over the shipped defaults file, each naming two keys whose default is none (its template
// allowance and its template variants), and one instruction per instance on a third such key (its
// own blackout list): their rows together pass one record's bound. A manual Runtime clock; nothing
// sleeps; no device. Made-up aliases.
// - h1: a start over a ledger whose earlier build recorded the one `config.parameters.instance`
//   fact (recorded here through the host's one writer, as that build did) restores the eleven
//   instructions, ends its configuration stage, records each instance's own fact (its own rows
//   alone, the instruction's row among them, within the bound) and records the old fact empty:
//   the stale-section rule compares fact sections whole, so a key that is the start of every new
//   key is no new key's.
// - h2: an instruction on one instance's key records, between its command's receipt and its
//   validation, that instance's fact alone; one on the section key that is the default of every
//   instance's key records the section's fact and every instance's.
// - h3: a record list past its bound, through the host's one writer, is refused
//   `runtime_fact_record_list_too_large` (operation `record_runtime_fact`), its values naming the
//   record (`fact_key`) and its rows (`count`) against the bound (`limit_count`); the fact in the
//   store stays as it was.

use super::*;
use actingcommand_contract::{
    CONFIG_OVERRIDES_FACT_KEY, CONFIG_PARAMETERS_FACT_PREFIX, ConfigSettingChange, FactScalar,
    MAX_RUNTIME_FACT_RECORD_ROWS, RuntimeConfigManifest, RuntimeFactRecord, RuntimeFactScope,
    RuntimePayload, config_instance_parameters_fact_key, config_parameters_fact_key,
};
use actingcommand_runtime_config::scheduling::{DAY_BOUNDARY_QUIET, INSTANCE_BLACKOUT};
use actingcommand_runtime_config::{
    DefaultsFile, annotate_settable, canonical_json, instance_key, mechanism_rows,
    render_parameters,
};
use serde_json::{Value, json};

const INSTANCES: usize = 11;
/// The first start's clock; each later start is a minute on.
const START_MS: u64 = 1_700_000_000_000;
const MINUTE_MS: u64 = 60_000;

fn id_text(instance: InstanceId) -> String {
    match serde_json::to_value(instance).expect("an instance id encodes") {
        Value::String(text) => text,
        other => panic!("an instance id is a string: {other}"),
    }
}

/// The eleven instances' registry ids.
fn fleet() -> Vec<InstanceId> {
    (0..INSTANCES).map(|_| instance_id()).collect()
}

/// The configuration actingd assembles over the defaults file for `ids`: stuck recovery off, so no
/// ladder acts, and each instance's template allowance and template variants.
fn manifest(ids: &[InstanceId]) -> RuntimeConfigManifest {
    let texts = ids.iter().copied().map(id_text).collect::<Vec<_>>();
    let entries = texts
        .iter()
        .map(|id| {
            json!({
                "instance_id": id,
                "stuck_recovery": false,
                "execution": {"template_allowance_milli": 30, "template_variants": ["tablet"]},
            })
        })
        .collect::<Vec<_>>();
    let (_, defaults) = DefaultsFile::shipped().expect("the defaults file parses");
    let mut parameters = render_parameters(
        &mechanism_rows(),
        &texts,
        &defaults,
        &json!({ "instances": entries }),
        &|_| None,
    )
    .expect("the sections resolve");
    annotate_settable(&mut parameters).expect("every key is in the key table");
    RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters,
    }
}

/// A host of `ids` on the manual clock at `at_unix_ms`.
fn start(root: &TempDir, ids: &[InstanceId], at_unix_ms: u64) -> RuntimeHost {
    RuntimeHost::start(
        config(root)
            .with_config_manifest(manifest(ids))
            .with_runtime_clock(Arc::new(ManualRuntimeClock::new(at_unix_ms, 0))),
        Arc::new(FakeProvider::from_entries(ids.iter().enumerate().map(
            |(index, id)| (format!("node.{index}"), *id, Arc::new(FakeState::default())),
        ))),
    )
    .expect("the runtime host starts")
}

/// One `ConfigureSettings` of `changes`, completed: its request.
fn configure(
    host: &RuntimeHost,
    changes: Vec<ConfigSettingChange>,
    connection: u64,
) -> RuntimeRequest {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let request = runtime_request(
        &ids,
        RuntimeOperation::ConfigureSettings {
            changes,
            expected_version: None,
        },
    );
    let receipt = host
        .process_request_for_test(&request, ConnectionId::new(connection).expect("connection"))
        .expect("the request's receipt");
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    request
}

fn set(key: &str, value: Value) -> ConfigSettingChange {
    ConfigSettingChange {
        key: key.to_owned(),
        value: Some(value),
    }
}

/// An own blackout list of one `once` entry (`scheduling-blackout.md`).
fn away() -> Value {
    json!([{"kind": "once", "id": "away", "from_unix_ms": 1_800_000_000_000_u64,
            "until_unix_ms": 1_800_003_600_000_u64}])
}

/// The Runtime-scoped record of `key` the host holds.
fn record_of(host: &RuntimeHost, key: &str) -> Option<RuntimeFactRecord> {
    host.runtime_fact_for_test(&RuntimeFactScope::Runtime, key)
        .expect("the runtime facts")
}

/// The rows of the Runtime-scoped record list `key`.
fn rows_of(host: &RuntimeHost, key: &str) -> Vec<BTreeMap<String, FactScalar>> {
    match record_of(host, key).map(|record| record.value) {
        Some(ContractFactValue::RecordList(rows)) => rows,
        other => panic!("{key} is a record list: {other:?}"),
    }
}

/// The text of a row's member.
fn text<'r>(row: &'r BTreeMap<String, FactScalar>, member: &str) -> &'r str {
    match row.get(member) {
        Some(FactScalar::String(text)) => text,
        other => panic!("{member} is text: {other:?}"),
    }
}

/// The keys of the configuration parameter facts recorded between the command records of
/// `request`'s `ConfigureSettings`, in key order.
fn parameter_facts_recorded(host: &RuntimeHost, request: &RuntimeRequest) -> Vec<String> {
    let commands = host
        .query_persisted_events_for_test(EventQuery {
            correlation_id: Some(request.correlation_id()),
            ..EventQuery::default()
        })
        .expect("the command's records");
    let sequence_of = |event_type: EventType| {
        commands
            .iter()
            .find(|event| event.event_type() == event_type)
            .map(PersistedEvent::sequence)
            .unwrap_or_else(|| panic!("{event_type:?}"))
    };
    let (received, validated) = (
        sequence_of(EventType::CommandReceived),
        sequence_of(EventType::CommandValidated),
    );
    let mut keys = host
        .query_persisted_events_for_test(EventQuery {
            event_type: Some(EventType::RuntimeFactRecorded),
            ..EventQuery::default()
        })
        .expect("the fact records")
        .into_iter()
        .filter(|event| received < event.sequence() && event.sequence() < validated)
        .filter_map(|event| match event.payload() {
            EventPayload::Runtime(RuntimePayload::FactRecorded(recorded))
                if recorded
                    .record()
                    .key
                    .starts_with(CONFIG_PARAMETERS_FACT_PREFIX) =>
            {
                Some(recorded.record().key.clone())
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    keys.sort();
    keys
}

#[test]
fn instance_facts_h1_a_start_of_eleven_instances_records_each_its_own_fact_and_empties_the_old() {
    let root = TempDir::new().expect("tempdir");
    let ids = fleet();
    let texts = ids.iter().copied().map(id_text).collect::<Vec<_>>();
    let old_key = config_parameters_fact_key("instance");

    // A first run sets each instance's own blackout list, a key whose default is none that the
    // file does not write, so each one adds a row at the next start's restore.
    let host = start(&root, &ids, START_MS);
    let blackouts = texts
        .iter()
        .map(|id| set(&instance_key(id, INSTANCE_BLACKOUT), away()))
        .collect::<Vec<_>>();
    configure(&host, blackouts, 5_151);
    // The one fact of every instance's rows that a build before the split recorded.
    let old_rows = rows_of(&host, &config_instance_parameters_fact_key(&texts[0]));
    host.record_runtime_fact_for_test(RuntimeFactRecord {
        scope: RuntimeFactScope::Runtime,
        key: old_key.clone(),
        value: ContractFactValue::RecordList(old_rows),
        observed_at_unix_ms: START_MS + 1,
        source: OriginModule::Runtime,
        ttl_ms: None,
    })
    .expect("the old fact, within its bound");
    assert!(!rows_of(&host, &old_key).is_empty());
    host.close().expect("close the first host");

    // The next start ends its configuration stage.
    let host = start(&root, &ids, START_MS + MINUTE_MS);
    assert!(host.fatal_error().expect("runtime health").is_none());
    // Every instruction restored.
    assert_eq!(
        rows_of(&host, CONFIG_OVERRIDES_FACT_KEY).len(),
        INSTANCES,
        "the restored instructions"
    );
    // The old fact is recorded empty: no stale row is read as in effect.
    assert_eq!(rows_of(&host, &old_key), Vec::new());
    // Each instance's own fact: its rows alone, its instruction's among them, within the bound.
    let mut together = 0;
    for id in &texts {
        let key = config_instance_parameters_fact_key(id);
        let record = record_of(&host, &key).unwrap_or_else(|| panic!("{key}"));
        assert_eq!(record.validate(), Ok(()), "{key}");
        let rows = rows_of(&host, &key);
        assert!(rows.len() <= MAX_RUNTIME_FACT_RECORD_ROWS, "{key}");
        let own = format!("instance.{id}.");
        assert!(
            rows.iter().all(|row| text(row, "key").starts_with(&own)),
            "{key}: {rows:?}"
        );
        let blackout = instance_key(id, INSTANCE_BLACKOUT);
        let row = rows
            .iter()
            .find(|row| text(row, "key") == blackout)
            .unwrap_or_else(|| panic!("no row {blackout}"));
        assert_eq!(text(row, "source"), "instruction");
        assert_eq!(text(row, "value"), canonical_json(&away()));
        together += rows.len();
    }
    // Together they would pass the one fact's bound.
    assert!(together > MAX_RUNTIME_FACT_RECORD_ROWS, "{together}");
    host.close().expect("close the second host");
}

#[test]
fn instance_facts_h2_an_instruction_records_only_the_facts_whose_rows_it_changes() {
    let root = TempDir::new().expect("tempdir");
    let ids = fleet();
    let texts = ids.iter().copied().map(id_text).collect::<Vec<_>>();
    let host = start(&root, &ids, START_MS);

    // One instance's key: that instance's fact alone.
    let request = configure(
        &host,
        vec![set(
            &instance_key(&texts[3], DAY_BOUNDARY_QUIET),
            json!(false),
        )],
        5_152,
    );
    assert_eq!(
        parameter_facts_recorded(&host, &request),
        [config_instance_parameters_fact_key(&texts[3])]
    );

    // The section key that is the default of every instance's key: the section's fact and every
    // instance's.
    let request = configure(&host, vec![set(DAY_BOUNDARY_QUIET, json!(false))], 5_153);
    let mut every = texts
        .iter()
        .map(String::as_str)
        .map(config_instance_parameters_fact_key)
        .collect::<Vec<_>>();
    every.push(config_parameters_fact_key("scheduling"));
    every.sort();
    assert_eq!(parameter_facts_recorded(&host, &request), every);
    // Each instance's row follows the section, the one set on its own keeps its own.
    for (index, id) in texts.iter().enumerate() {
        let key = instance_key(id, DAY_BOUNDARY_QUIET);
        let rows = rows_of(&host, &config_instance_parameters_fact_key(id));
        let row = rows
            .iter()
            .find(|row| text(row, "key") == key)
            .unwrap_or_else(|| panic!("no row {key}"));
        assert_eq!(row.get("value"), Some(&FactScalar::Boolean(false)), "{key}");
        let source = if index == 3 { "instruction" } else { "default" };
        assert_eq!(text(row, "source"), source, "{key}");
    }
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

#[test]
fn instance_facts_h3_a_record_list_past_its_bound_is_refused_naming_its_key_and_rows() {
    let root = TempDir::new().expect("tempdir");
    let ids = fleet();
    let host = start(&root, &ids, START_MS);
    let key = config_instance_parameters_fact_key(&id_text(ids[0]));
    let before = record_of(&host, &key).expect("the instance's fact");
    let rows = (0..=MAX_RUNTIME_FACT_RECORD_ROWS)
        .map(|row| {
            BTreeMap::from([(
                "key".to_owned(),
                FactScalar::Integer(i64::try_from(row).expect("a small row")),
            )])
        })
        .collect::<Vec<_>>();
    let refused = host
        .record_runtime_fact_for_test(RuntimeFactRecord {
            scope: RuntimeFactScope::Runtime,
            key: key.clone(),
            value: ContractFactValue::RecordList(rows),
            observed_at_unix_ms: START_MS + MINUTE_MS,
            source: OriginModule::Runtime,
            ttl_ms: None,
        })
        .expect_err("past the bound");
    let outcome = refused.outcome();
    assert_eq!(
        outcome.code().as_str(),
        "runtime_fact_record_list_too_large"
    );
    assert_eq!(
        outcome.value("operation"),
        Some(&json!("record_runtime_fact"))
    );
    assert_eq!(outcome.value("fact_key"), Some(&json!(key)));
    assert_eq!(outcome.value("count"), Some(&json!(257)));
    assert_eq!(outcome.value("limit_count"), Some(&json!(256)));
    // Nothing was recorded.
    assert_eq!(record_of(&host, &key), Some(before));
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}
