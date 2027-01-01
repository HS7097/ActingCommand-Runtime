// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #515 CONFIG-PREFLIGHT (contracts/runtime-config.md, "`ConfigureSettings`";
// contracts/runtime-interface.md, "Changing one instance while the Runtime runs"): every record a
// change of the configuration in effect writes is checked as the ledger takes it before the first
// of them is written, so a record the ledger would refuse refuses the change and leaves nothing
// behind. A manual Runtime clock; nothing sleeps; no device. Made-up aliases.
// - p1: instructions on the settable per-instance keys of many fixture instances, each set to the
//   value it has, 64 to a request: the request that makes `host.config_overrides` 256 rows
//   completes; the next one, a 257th row, is Denied `runtime_fact_record_list_too_large`
//   (operation `configure_settings`) naming the record (`fact_key`) and its rows (`count`) against
//   the bound (`limit_count`); `host.config_overrides` keeps its 256 rows and has no row of the
//   refused key, the Runtime is not stopped and answers the next request.
// - p2: the dry run of a candidate that adds an instance, whose `config.subsystems` row a start
//   would write past the bound of a row's fields, is Denied `instance_change_refused`
//   (`candidate_invalid`, the added instance's alias) caused by `runtime_fact_record_list_too_large`
//   naming `config.subsystems` and the fields of its widest row against that bound; the same
//   candidate with the row as in use is answered; neither records or changes anything.
// - p3 (External runners E0): a record no snapshot part could carry is never written, so no seal
//   stops the Runtime over it. A configuration whose `external_runners` makes
//   `config.parameters.top_level` exactly one part's bytes starts and is sealed; one byte more
//   refuses the start `runtime_fact_snapshot_payload_too_large` naming the record (`fact_key`) and
//   its bytes (`actual_bytes`) against the bound (`limit_bytes`). Before E0 that start went through
//   and its first seal, a minute on, stopped the Runtime.
// - p4 (External runners E0): the dry run of a candidate whose `config.subsystems` no snapshot part
//   could carry is Denied `instance_change_refused` caused by the same refusal, naming that record;
//   nothing is recorded or changed.

use super::gate_369_s6c::head;
use super::*;
use crate::codes::InstanceChangeProblem;
use actingcommand_contract::outcome::{KeyKind, Outcome, key_table};
use actingcommand_contract::{
    CONFIG_OVERRIDES_FACT_KEY, CONFIG_SUBSYSTEMS_FACT_KEY, CONFIG_TOP_LEVEL_SECTION,
    ConfigParameter, ConfigParameterSource, ConfigSettingChange, ConfigSubsystem, FactScalar,
    InstanceChangeKind, MAX_CONFIG_SETTING_CHANGES, MAX_RUNTIME_FACT_RECORD_FIELDS,
    MAX_RUNTIME_FACT_RECORD_ROWS, MAX_RUNTIME_FACT_SNAPSHOT_BYTES, RuntimeConfigManifest,
    RuntimeFactScope, config_parameters_fact_key,
};
use actingcommand_runtime_config::{
    DefaultsFile, EXTERNAL_RUNNERS, STUCK_RECOVERY, STUCK_RECOVERY_COOLDOWN_SECS, ValueType,
    annotate_settable, canonical_json, find_row, instance_key, mechanism_rows, render_parameters,
    scalar_json,
};
use serde_json::{Value, json};
use std::sync::Mutex;

/// The start's clock.
const START_MS: u64 = 1_700_000_000_000;
/// p1: fixture instances enough that their settable boolean and integer rows pass one record's
/// bound (asserted).
const FLEET: usize = 24;
/// p2: the candidate's name and hash every dry run names.
const PART: &str = "actingd.config.json.new-1.part";
const SHA256: &str = "sha256:0000000000000000000000000000000000000000000000000000000000000000";
/// p2: the instance the candidate adds, and the two the host runs.
const ADDED: &str = "preflight.c";
const RUNNING: [&str; 2] = ["preflight.a", "preflight.b"];
/// p2: the subsystem both manifests name.
const SUBSYSTEM: &str = "preflight_subsystem";
const SUBSYSTEM_CODE: &str = "config_subsystem_configured";

/// `id` as the configuration keys spell it.
fn id_text(id: InstanceId) -> String {
    match serde_json::to_value(id).expect("an instance id encodes") {
        Value::String(text) => text,
        other => panic!("an instance id is text: {other}"),
    }
}

/// `operation` sent once on a connection of its own: its receipt, and the outcome of its refusal.
fn ask(
    host: &RuntimeHost,
    operation: RuntimeOperation,
    connection: u64,
) -> (RuntimeReceipt, Option<Outcome>) {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let request = runtime_request(&ids, operation);
    let receipt = host
        .process_request_for_test(&request, ConnectionId::new(connection).expect("connection"))
        .expect("the request's receipt");
    let outcome = host
        .failure_outcome_for_test(request.request_id())
        .expect("the refusals");
    (receipt, outcome)
}

/// The rows of the Runtime-scoped record list `key`.
fn rows_of(host: &RuntimeHost, key: &str) -> Vec<BTreeMap<String, FactScalar>> {
    match host
        .runtime_fact_for_test(&RuntimeFactScope::Runtime, key)
        .expect("the runtime facts")
        .map(|record| record.value)
    {
        Some(ContractFactValue::RecordList(rows)) => rows,
        other => panic!("{key} is a record list: {other:?}"),
    }
}

/// The `config_key` of each `host.config_overrides` row.
fn instruction_keys(host: &RuntimeHost) -> Vec<String> {
    rows_of(host, CONFIG_OVERRIDES_FACT_KEY)
        .iter()
        .map(|row| match row.get("config_key") {
            Some(FactScalar::String(key)) => key.clone(),
            other => panic!("a config_key is text: {other:?}"),
        })
        .collect()
}

/// p1: the configuration actingd assembles over the defaults file for `ids`, stuck recovery off
/// so no ladder acts.
fn fleet_manifest(ids: &[String]) -> RuntimeConfigManifest {
    let entries = ids
        .iter()
        .map(|id| json!({"instance_id": id, "stuck_recovery": false}))
        .collect::<Vec<_>>();
    let (_, defaults) = DefaultsFile::shipped().expect("the defaults file parses");
    let mut parameters = render_parameters(
        &mechanism_rows(),
        ids,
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

/// p1: each settable per-instance row of `manifest` whose key holds a boolean, an integer or
/// milliseconds, as a change that sets it to the value it has (its JSON as the key table reads it).
fn same_values(manifest: &RuntimeConfigManifest) -> Vec<ConfigSettingChange> {
    manifest
        .parameters
        .iter()
        .filter(|row| row.settable && row.key.starts_with("instance."))
        .filter_map(|row| {
            let (key_row, _) = find_row(&row.key)?;
            if !matches!(
                key_row.value_type,
                ValueType::Boolean | ValueType::Integer | ValueType::DurationMs
            ) {
                return None;
            }
            Some(ConfigSettingChange {
                key: row.key.clone(),
                value: Some(scalar_json(key_row.value_type, &row.value)?),
            })
        })
        .collect()
}

fn configure(changes: Vec<ConfigSettingChange>) -> RuntimeOperation {
    RuntimeOperation::ConfigureSettings {
        changes,
        expected_version: None,
    }
}

#[test]
fn preflight_p1_an_instruction_past_the_overrides_bound_is_denied_and_nothing_is_recorded() {
    let root = TempDir::new().expect("tempdir");
    let ids = (0..FLEET).map(|_| instance_id()).collect::<Vec<_>>();
    let texts = ids.iter().copied().map(id_text).collect::<Vec<_>>();
    let manifest = fleet_manifest(&texts);
    let changes = same_values(&manifest);
    assert!(
        changes.len() > MAX_RUNTIME_FACT_RECORD_ROWS,
        "the fleet's settable rows pass one record's bound: {}",
        changes.len()
    );
    let host = RuntimeHost::start(
        config(&root)
            .with_config_manifest(manifest)
            .with_runtime_clock(Arc::new(ManualRuntimeClock::new(START_MS, 0))),
        Arc::new(FakeProvider::from_entries(ids.iter().enumerate().map(
            |(index, id)| (format!("node.{index}"), *id, Arc::new(FakeState::default())),
        ))),
    )
    .expect("the runtime host starts");

    // Up to the bound: 256 rows of `host.config_overrides`, 64 to a request.
    let (within, past) = changes.split_at(MAX_RUNTIME_FACT_RECORD_ROWS);
    for (connection, chunk) in (5_150_u64..).zip(within.chunks(MAX_CONFIG_SETTING_CHANGES)) {
        let (receipt, outcome) = ask(&host, configure(chunk.to_vec()), connection);
        assert_eq!(
            receipt.state(),
            RuntimeReceiptState::Completed,
            "{outcome:?}"
        );
    }
    let before = instruction_keys(&host);
    assert_eq!(before.len(), MAX_RUNTIME_FACT_RECORD_ROWS);

    // One row past it: Denied with the record's key and rows, nothing recorded.
    let refused_key = past[0].key.clone();
    let (receipt, outcome) = ask(&host, configure(vec![past[0].clone()]), 5_160);
    assert_eq!(receipt.state(), RuntimeReceiptState::Denied, "{outcome:?}");
    let outcome = outcome.expect("the refusal's outcome");
    assert_eq!(
        outcome.code().as_str(),
        "runtime_fact_record_list_too_large",
        "{outcome:?}"
    );
    assert_eq!(
        outcome.value("operation"),
        Some(&json!("configure_settings"))
    );
    assert_eq!(
        outcome.value("fact_key"),
        Some(&json!(CONFIG_OVERRIDES_FACT_KEY))
    );
    assert_eq!(
        outcome.value("count"),
        Some(&json!(MAX_RUNTIME_FACT_RECORD_ROWS + 1))
    );
    assert_eq!(
        outcome.value("limit_count"),
        Some(&json!(MAX_RUNTIME_FACT_RECORD_ROWS))
    );
    let after = instruction_keys(&host);
    assert_eq!(after, before, "host.config_overrides as it was");
    assert!(!after.contains(&refused_key), "{refused_key}");
    assert!(host.fatal_error().expect("runtime health").is_none());

    // The Runtime still answers: clearing one instruction completes.
    let cleared = ConfigSettingChange {
        key: within[0].key.clone(),
        value: None,
    };
    let (receipt, outcome) = ask(&host, configure(vec![cleared]), 5_161);
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{outcome:?}"
    );
    assert_eq!(
        instruction_keys(&host).len(),
        MAX_RUNTIME_FACT_RECORD_ROWS - 1
    );
    host.close().expect("close the host");
}

/// p2: the stuck-recovery rows of `id` at their defaults.
fn instance_rows(id: InstanceId) -> Vec<ConfigParameter> {
    let id = id_text(id);
    vec![
        ConfigParameter {
            key: instance_key(&id, STUCK_RECOVERY),
            value: FactScalar::Boolean(true),
            source: ConfigParameterSource::Default,
            settable: false,
        },
        ConfigParameter {
            key: instance_key(&id, STUCK_RECOVERY_COOLDOWN_SECS),
            value: FactScalar::Integer(600),
            source: ConfigParameterSource::Default,
            settable: false,
        },
    ]
}

/// p2: a manifest of the instances `ids`, `bind_port` and the one subsystem with `outcome`
/// (`settable` from the key table).
fn manifest_of(ids: &[InstanceId], outcome: Outcome) -> RuntimeConfigManifest {
    let mut parameters = ids
        .iter()
        .flat_map(|id| instance_rows(*id))
        .collect::<Vec<_>>();
    parameters.push(ConfigParameter {
        key: "bind_port".to_owned(),
        value: FactScalar::Integer(0),
        source: ConfigParameterSource::Default,
        settable: false,
    });
    annotate_settable(&mut parameters).expect("every key is in the key table");
    RuntimeConfigManifest {
        subsystems: vec![ConfigSubsystem {
            name: SUBSYSTEM.to_owned(),
            enabled: true,
            outcome,
        }],
        parameters,
    }
}

/// p2: the subsystem's outcome as in use: its code alone.
fn narrow() -> Outcome {
    Outcome::relayed(SUBSYSTEM_CODE)
}

/// p2: the same code, carrying one integer value of the outcome key table more than a
/// `config.subsystems` row has room for beside its `name`, `enabled` and `code` (its counts are
/// not compared with the subsystem in use).
fn wide() -> Outcome {
    let values = key_table()
        .iter()
        .filter(|spec| matches!(spec.kind, KeyKind::Integer))
        .take(MAX_RUNTIME_FACT_RECORD_FIELDS - 2)
        .map(|spec| (spec.name.to_owned(), json!(1)))
        .collect::<serde_json::Map<_, _>>();
    assert_eq!(values.len(), MAX_RUNTIME_FACT_RECORD_FIELDS - 2);
    serde_json::from_value(json!({
        "code": SUBSYSTEM_CODE,
        "category": "info",
        "values": values,
    }))
    .expect("a received outcome")
}

/// p2: a reader that answers the candidate the test sets.
struct Scripted {
    answer: Mutex<Option<ReassembledCandidate>>,
}

impl InstanceReassembler for Scripted {
    fn reassemble_candidate(
        &self,
        _part: &str,
        _config_sha256: &str,
    ) -> Result<ReassembledCandidate, InstanceChangeRefusal> {
        self.answer
            .lock()
            .expect("the answer")
            .clone()
            .ok_or_else(|| InstanceChangeRefusal::new(InstanceChangeProblem::CandidateUnreadable))
    }
}

/// p2: the dry run of [`PART`]: its receipt and its refusal, with the instance state summary and
/// the ledger's head unchanged by it.
fn dry_run(host: &RuntimeHost, connection: u64) -> (RuntimeReceipt, Option<Outcome>) {
    let before = host
        .instance_state_summary_for_test()
        .expect("the summary before");
    let head_before = head(host);
    let answered = ask(
        host,
        RuntimeOperation::ApplyInstanceChange {
            config_sha256: SHA256.to_owned(),
            part: Some(PART.to_owned()),
            dry_run: true,
            with_paused_tasks: false,
            with_device: false,
            expected_binding: None,
            expected_group_binding: None,
        },
        connection,
    );
    assert_eq!(head(host), head_before, "nothing is recorded");
    assert_eq!(
        host.instance_state_summary_for_test()
            .expect("the summary after"),
        before,
        "nothing changes"
    );
    answered
}

#[test]
fn preflight_p2_a_dry_run_whose_records_a_start_could_not_write_is_refused() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id()];
    let added = instance_id();
    let reader = Arc::new(Scripted {
        answer: Mutex::new(None),
    });
    let host = RuntimeHost::start(
        config(&root)
            .with_config_manifest(manifest_of(&ids, narrow()))
            .with_runtime_clock(Arc::new(ManualRuntimeClock::new(START_MS, 0)))
            .with_instance_reassembler(Arc::clone(&reader) as Arc<dyn InstanceReassembler>),
        Arc::new(FakeProvider::from_entries(
            RUNNING
                .into_iter()
                .zip(ids)
                .map(|(alias, id)| (alias.to_owned(), id, Arc::new(FakeState::default())))
                .collect::<Vec<_>>(),
        )),
    )
    .expect("the host starts");
    let candidate = |outcome: Outcome| ReassembledCandidate {
        config_sha256: SHA256.to_owned(),
        kind: InstanceChangeKind::Add,
        instance: Some((ADDED.to_owned(), added)),
        changed_members: Vec::new(),
        manifest: manifest_of(&[ids[0], ids[1], added], outcome),
        discovery_bound: BTreeSet::new(),
        added_binding: None,
    };

    // The row as in use: answered.
    *reader.answer.lock().expect("the answer") = Some(candidate(narrow()));
    let (receipt, outcome) = dry_run(&host, 5_170);
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{outcome:?}"
    );

    // A row a start could not write: refused, the record and its bound named.
    *reader.answer.lock().expect("the answer") = Some(candidate(wide()));
    let (receipt, outcome) = dry_run(&host, 5_171);
    assert_eq!(receipt.state(), RuntimeReceiptState::Denied, "{outcome:?}");
    let outcome = outcome.expect("the refusal's outcome");
    assert_eq!(
        outcome.code().as_str(),
        HostCode::InstanceChangeRefused.as_str(),
        "{outcome:?}"
    );
    assert_eq!(
        outcome.value("instance_change_problem"),
        Some(&json!(InstanceChangeProblem::CandidateInvalid.as_str()))
    );
    assert_eq!(outcome.value("alias"), Some(&json!(ADDED)));
    let cause = outcome
        .causes()
        .iter()
        .map(|link| link.outcome())
        .find(|cause| cause.code().as_str() == "runtime_fact_record_list_too_large")
        .unwrap_or_else(|| panic!("the record's refusal: {outcome:?}"));
    assert_eq!(
        cause.value("fact_key"),
        Some(&json!(CONFIG_SUBSYSTEMS_FACT_KEY))
    );
    assert_eq!(
        cause.value("count"),
        Some(&json!(MAX_RUNTIME_FACT_RECORD_FIELDS + 1))
    );
    assert_eq!(
        cause.value("limit_count"),
        Some(&json!(MAX_RUNTIME_FACT_RECORD_FIELDS))
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

/// p3: a manifest of the instances `ids` whose `external_runners` holds one runner with one
/// argument of `argument` bytes.
fn runner_manifest(root: &TempDir, ids: &[InstanceId], argument: usize) -> RuntimeConfigManifest {
    let mut manifest = manifest_of(ids, narrow());
    let section = json!({"neutral_runner": {
        "program": root.path().join("neutral.exe"),
        "args": ["x".repeat(argument)],
        "max_ms": 1_000,
        "device_access": "lent",
    }});
    manifest.parameters.push(ConfigParameter {
        key: EXTERNAL_RUNNERS.to_owned(),
        value: FactScalar::String(canonical_json(&section)),
        source: ConfigParameterSource::Explicit,
        settable: false,
    });
    manifest
}

/// p3: a host of the instances `ids` over `manifest`, on the manual clock at `at_unix_ms`.
fn start_over(
    root: &TempDir,
    ids: &[InstanceId],
    manifest: RuntimeConfigManifest,
    at_unix_ms: u64,
) -> RuntimeHostResult<RuntimeHost> {
    RuntimeHost::start(
        config(root)
            .with_config_manifest(manifest)
            .with_runtime_clock(Arc::new(ManualRuntimeClock::new(at_unix_ms, 0))),
        Arc::new(FakeProvider::from_entries(
            RUNNING
                .into_iter()
                .zip(ids.iter().copied())
                .map(|(alias, id)| (alias.to_owned(), id, Arc::new(FakeState::default())))
                .collect::<Vec<_>>(),
        )),
    )
}

#[test]
fn preflight_p3_a_start_writes_no_record_past_a_snapshot_part_and_seals_one_at_its_bound() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id()];
    let bytes = runner_manifest(&root, &ids, 0)
        .parameter_section_fact_record(CONFIG_TOP_LEVEL_SECTION, 0, OriginModule::Runtime)
        .snapshot_part_bytes()
        .expect("the record's bytes");
    let room = MAX_RUNTIME_FACT_SNAPSHOT_BYTES - bytes;

    // At the bound: written and sealed.
    let host = start_over(&root, &ids, runner_manifest(&root, &ids, room), START_MS)
        .expect("a record at the bound is taken");
    assert!(
        host.append_runtime_fact_snapshot_for_test()
            .expect("the seal"),
        "the store had changed"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");

    // One byte past it: the start is refused, naming the record, its bytes and the bound.
    let past = runner_manifest(&root, &ids, room + 1);
    let Err(refused) = start_over(&root, &ids, past, START_MS + 60_000) else {
        panic!("a record past the bound is refused");
    };
    let outcome = refused.outcome();
    assert_eq!(
        outcome.code().as_str(),
        "runtime_fact_snapshot_payload_too_large",
        "{outcome:?}"
    );
    assert_eq!(
        outcome.value("fact_key"),
        Some(&json!(config_parameters_fact_key(CONFIG_TOP_LEVEL_SECTION)))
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

/// p4: the subsystems of both manifests, enough that their rows with [`long`] outcomes pass one
/// snapshot part's bytes together (the refusal says so).
const MANY: usize = 50;

/// p4: [`MANY`] subsystems, each with `outcome`.
fn many(outcome: &Outcome) -> Vec<ConfigSubsystem> {
    (0..MANY)
        .map(|index| ConfigSubsystem {
            name: format!("{SUBSYSTEM}_{index:02}"),
            enabled: true,
            outcome: outcome.clone(),
        })
        .collect()
}

/// p4: the subsystem's code carrying twelve path values of a thousand bytes each (its values are
/// not compared with the subsystem in use).
fn long() -> Outcome {
    let values = key_table()
        .iter()
        .filter(|spec| matches!(spec.kind, KeyKind::Path))
        .take(12)
        .map(|spec| (spec.name.to_owned(), json!("x".repeat(1_000))))
        .collect::<serde_json::Map<_, _>>();
    assert_eq!(values.len(), 12);
    serde_json::from_value(json!({
        "code": SUBSYSTEM_CODE,
        "category": "info",
        "values": values,
    }))
    .expect("a received outcome")
}

#[test]
fn preflight_p4_a_dry_run_refuses_a_record_no_snapshot_part_could_carry() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id()];
    let added = instance_id();
    let over = |ids: &[InstanceId], outcome: &Outcome| RuntimeConfigManifest {
        subsystems: many(outcome),
        ..manifest_of(ids, narrow())
    };
    let reader = Arc::new(Scripted {
        answer: Mutex::new(Some(ReassembledCandidate {
            config_sha256: SHA256.to_owned(),
            kind: InstanceChangeKind::Add,
            instance: Some((ADDED.to_owned(), added)),
            changed_members: Vec::new(),
            manifest: over(&[ids[0], ids[1], added], &long()),
            discovery_bound: BTreeSet::new(),
            added_binding: None,
        })),
    });
    let host = RuntimeHost::start(
        config(&root)
            .with_config_manifest(over(&ids, &narrow()))
            .with_runtime_clock(Arc::new(ManualRuntimeClock::new(START_MS, 0)))
            .with_instance_reassembler(reader),
        Arc::new(FakeProvider::from_entries(
            RUNNING
                .into_iter()
                .zip(ids)
                .map(|(alias, id)| (alias.to_owned(), id, Arc::new(FakeState::default())))
                .collect::<Vec<_>>(),
        )),
    )
    .expect("the host starts");
    let (receipt, outcome) = dry_run(&host, 5_172);
    assert_eq!(receipt.state(), RuntimeReceiptState::Denied, "{outcome:?}");
    let outcome = outcome.expect("the refusal's outcome");
    assert_eq!(
        outcome.value("instance_change_problem"),
        Some(&json!(InstanceChangeProblem::CandidateInvalid.as_str())),
        "{outcome:?}"
    );
    let cause = outcome
        .causes()
        .iter()
        .map(|link| link.outcome())
        .find(|cause| cause.code().as_str() == "runtime_fact_snapshot_payload_too_large")
        .unwrap_or_else(|| panic!("the record's refusal: {outcome:?}"));
    assert_eq!(
        cause.value("fact_key"),
        Some(&json!(CONFIG_SUBSYSTEMS_FACT_KEY))
    );
    assert_eq!(
        cause.value("limit_bytes"),
        Some(&json!(MAX_RUNTIME_FACT_SNAPSHOT_BYTES))
    );
    assert!(
        cause
            .value("actual_bytes")
            .and_then(Value::as_u64)
            .is_some_and(|bytes| bytes > MAX_RUNTIME_FACT_SNAPSHOT_BYTES as u64),
        "{cause:?}"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}
