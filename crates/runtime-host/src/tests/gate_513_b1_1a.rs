// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #513 B1-1a (the coordinator's shape for changing instances while the Runtime runs):
// `ApplyInstanceChange`, its dry run (`instance_change.rs`). The host is started with a scripted
// reader of the daemon's configuration (the daemon's own reader is actingd's, tested on real files
// there, and with a running host there too), which answers each request as the test sets it and
// notes what it was asked. Two instances, A and B, on default fake devices; the manifest has each
// one's stuck-recovery rows at their defaults and `bind_port` (and, for the subsystems' test, two
// subsystems); before each request B's cool-down is set by an instruction, so that
// `host.config_overrides` holds a row of B. After every request, answered or refused, the instance
// state summary and the ledger's head are what they were before it: nothing is recorded and nothing
// changes. No test reads a clock.

use super::gate_369_s6c::head;
use super::*;
use crate::codes::InstanceChangeProblem;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    ConfigParameter, ConfigParameterSource, ConfigSettingChange, ConfigSubsystem, FactScalar,
    InstanceChange, InstanceChangeKind, RuntimeConfigManifest, RuntimeOperationKind,
};
use actingcommand_runtime_config::{STUCK_RECOVERY, STUCK_RECOVERY_COOLDOWN_SECS, instance_key};
use std::sync::Mutex;

const A: &str = "b1_1a.a";
const B: &str = "b1_1a.b";
const C: &str = "b1_1a.c";
/// The candidate's name and hash every request names.
const PART: &str = "actingd.config.json.new-1.part";
const SHA256: &str = "sha256:0000000000000000000000000000000000000000000000000000000000000000";

/// `id` as the configuration keys spell it.
fn id_text(id: InstanceId) -> String {
    match serde_json::to_value(id).expect("an instance id encodes") {
        serde_json::Value::String(text) => text,
        other => panic!("an instance id is text: {other}"),
    }
}

/// The stuck-recovery rows of `id`: enabled at its default, and the cool-down as `cooldown`
/// gives it.
fn instance_rows(id: InstanceId, cooldown: (i64, ConfigParameterSource)) -> Vec<ConfigParameter> {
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
            value: FactScalar::Integer(cooldown.0),
            source: cooldown.1,
            settable: false,
        },
    ]
}

/// The default cool-down.
const DEFAULT: (i64, ConfigParameterSource) = (600, ConfigParameterSource::Default);

/// A manifest of `rows` and `bind_port` (`settable` from the key table).
fn manifest(
    rows: Vec<ConfigParameter>,
    bind_port: (i64, ConfigParameterSource),
) -> RuntimeConfigManifest {
    let mut parameters = rows;
    parameters.push(ConfigParameter {
        key: "bind_port".to_owned(),
        value: FactScalar::Integer(bind_port.0),
        source: bind_port.1,
        settable: false,
    });
    actingcommand_runtime_config::annotate_settable(&mut parameters)
        .expect("every key is in the key table");
    RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters,
    }
}

/// The manifest of A and B at their defaults, the one the host starts with.
fn in_use(ids: [InstanceId; 2]) -> RuntimeConfigManifest {
    let mut rows = instance_rows(ids[0], DEFAULT);
    rows.extend(instance_rows(ids[1], DEFAULT));
    manifest(rows, (0, ConfigParameterSource::Default))
}

/// A reader that answers as the test sets it and notes each `(part, config_sha256)` it was asked.
struct Scripted {
    answer: Mutex<Result<ReassembledCandidate, InstanceChangeRefusal>>,
    asked: Mutex<Vec<(String, String)>>,
}

impl Scripted {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            answer: Mutex::new(Err(InstanceChangeRefusal::new(
                InstanceChangeProblem::CandidateUnreadable,
            ))),
            asked: Mutex::new(Vec::new()),
        })
    }

    fn answer(&self, answer: Result<ReassembledCandidate, InstanceChangeRefusal>) {
        *self.answer.lock().expect("the answer") = answer;
    }

    fn asked(&self) -> Vec<(String, String)> {
        std::mem::take(&mut *self.asked.lock().expect("the questions"))
    }
}

impl InstanceReassembler for Scripted {
    fn reassemble_candidate(
        &self,
        part: &str,
        config_sha256: &str,
    ) -> Result<ReassembledCandidate, InstanceChangeRefusal> {
        self.asked
            .lock()
            .expect("the questions")
            .push((part.to_owned(), config_sha256.to_owned()));
        self.answer.lock().expect("the answer").clone()
    }
}

/// A candidate of `kind` of `instance` with `manifest`, whose hash is the requests'.
fn candidate(
    kind: InstanceChangeKind,
    instance: Option<(&str, InstanceId)>,
    changed_members: &[&str],
    manifest: RuntimeConfigManifest,
) -> ReassembledCandidate {
    ReassembledCandidate {
        config_sha256: SHA256.to_owned(),
        kind,
        instance: instance.map(|(alias, id)| (alias.to_owned(), id)),
        changed_members: changed_members
            .iter()
            .map(|member| (*member).to_owned())
            .collect(),
        manifest,
        discovery_bound: BTreeSet::new(),
        added_binding: None,
    }
}

/// A host of A and B (`ids`) on `root` with `reader` (none without), B's cool-down set to 120 by
/// an instruction.
fn start(root: &TempDir, ids: [InstanceId; 2], reader: Option<Arc<Scripted>>) -> RuntimeHost {
    start_with(root, ids, in_use(ids), reader)
}

/// [`start`] with the manifest `in_use`.
fn start_with(
    root: &TempDir,
    ids: [InstanceId; 2],
    in_use: RuntimeConfigManifest,
    reader: Option<Arc<Scripted>>,
) -> RuntimeHost {
    let config = config(root).with_config_manifest(in_use);
    let config = match reader {
        Some(reader) => config.with_instance_reassembler(reader),
        None => config,
    };
    let host = RuntimeHost::start(
        config,
        Arc::new(FakeProvider::from_entries(
            [A, B]
                .into_iter()
                .zip(ids)
                .map(|(alias, id)| (alias.to_owned(), id, Arc::new(FakeState::default())))
                .collect::<Vec<_>>(),
        )),
    )
    .expect("the host starts");
    let (receipt, _) = ask(
        &host,
        RuntimeOperation::ConfigureSettings {
            changes: vec![ConfigSettingChange {
                key: instance_key(&id_text(ids[1]), STUCK_RECOVERY_COOLDOWN_SECS),
                value: Some(serde_json::json!(120)),
            }],
            expected_version: None,
        },
    );
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    host
}

/// `operation` sent once: its receipt, and the outcome of its refusal with every value.
fn ask(host: &RuntimeHost, operation: RuntimeOperation) -> (RuntimeReceipt, Option<Outcome>) {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let request = runtime_request(&ids, operation);
    let receipt = host
        .process_request_for_test(&request, ConnectionId::new(5131).expect("connection"))
        .expect("receipt");
    let outcome = host
        .failure_outcome_for_test(request.request_id())
        .expect("the refusals");
    (receipt, outcome)
}

/// A dry run (`dry_run`) of the candidate `part`, its receipt and its refusal, with the instance
/// state summary and the ledger's head unchanged by it.
fn dry_run(
    host: &RuntimeHost,
    part: Option<&str>,
    dry_run: bool,
) -> (RuntimeReceipt, Option<Outcome>) {
    dry_run_of(host, SHA256, part, dry_run)
}

/// [`dry_run`] with the hash `config_sha256`.
fn dry_run_of(
    host: &RuntimeHost,
    config_sha256: &str,
    part: Option<&str>,
    dry_run: bool,
) -> (RuntimeReceipt, Option<Outcome>) {
    let before = host
        .instance_state_summary_for_test()
        .expect("the summary before");
    let head_before = head(host);
    let answered = ask(
        host,
        RuntimeOperation::ApplyInstanceChange {
            config_sha256: config_sha256.to_owned(),
            part: part.map(str::to_owned),
            dry_run,
            with_paused_tasks: false,
            with_device: false,
            expected_binding: None,
            expected_group_binding: None,
        },
    );
    assert_eq!(
        head(host),
        head_before,
        "nothing is recorded: {:?}",
        answered.0
    );
    assert_eq!(
        host.instance_state_summary_for_test()
            .expect("the summary after"),
        before,
        "nothing changes"
    );
    answered
}

/// The refusal's problem and the strings of its list `key`.
fn refusal(outcome: Option<Outcome>, key: &str) -> (String, Vec<String>) {
    let outcome = outcome.expect("the refusal's outcome");
    assert_eq!(
        outcome.code().as_str(),
        HostCode::InstanceChangeRefused.as_str(),
        "{outcome:?}"
    );
    let problem = outcome
        .value("instance_change_problem")
        .and_then(serde_json::Value::as_str)
        .expect("the problem")
        .to_owned();
    let items = outcome
        .value(key)
        .and_then(serde_json::Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(serde_json::Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    (problem, items)
}

// (1) A change the reader names alone (an instance added, removed or changed, or none) is answered
// completed with its kind's success code and no terminal: `InstanceChangeApplied`, `dry_run`, the
// request's hash, the kind, the instance's alias and id and the members the reader named. The
// reader was asked once with the request's part and hash. B's instruction row is kept over the
// candidate (it is B's own row when B is removed).
#[test]
fn b1_1a_1_a_change_of_one_instance_is_answered_and_nothing_is_recorded_or_changed() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id()];
    let added = instance_id();
    let reader = Scripted::new();
    let host = start(&root, ids, Some(Arc::clone(&reader)));
    let with_c = {
        let mut rows = in_use(ids).parameters;
        rows.retain(|row| row.key != "bind_port");
        rows.extend(instance_rows(added, DEFAULT));
        manifest(rows, (0, ConfigParameterSource::Default))
    };
    let without_b = manifest(
        instance_rows(ids[0], DEFAULT),
        (0, ConfigParameterSource::Default),
    );
    let a_changed = {
        let mut rows = instance_rows(ids[0], (900, ConfigParameterSource::Explicit));
        rows.extend(instance_rows(ids[1], DEFAULT));
        manifest(rows, (0, ConfigParameterSource::Default))
    };
    for (kind, instance, members, manifest) in [
        (InstanceChangeKind::Add, Some((C, added)), vec![], with_c),
        (
            InstanceChangeKind::Remove,
            Some((B, ids[1])),
            vec![],
            without_b,
        ),
        (
            InstanceChangeKind::Change,
            Some((A, ids[0])),
            vec![STUCK_RECOVERY_COOLDOWN_SECS],
            a_changed,
        ),
        (InstanceChangeKind::Unchanged, None, vec![], in_use(ids)),
    ] {
        reader.answer(Ok(candidate(kind, instance, &members, manifest)));
        let (receipt, outcome) = dry_run(&host, Some(PART), true);
        assert_eq!(
            receipt.state(),
            RuntimeReceiptState::Completed,
            "{kind:?}: {outcome:?}"
        );
        assert_eq!(
            Some(receipt.outcome().code().as_str()),
            RuntimeOperationKind::ApplyInstanceChange
                .success_code()
                .map(|code| code.as_str())
        );
        assert_eq!(receipt.terminal(), None);
        assert_eq!(
            receipt.result(),
            Some(&RuntimeResult::InstanceChangeApplied {
                change: InstanceChange {
                    dry_run: true,
                    config_sha256: SHA256.to_owned(),
                    kind,
                    instance_alias: instance.map(|(alias, _)| alias.to_owned()),
                    instance_id: instance.map(|(_, id)| id),
                    changed_members: members.iter().map(|member| (*member).to_owned()).collect(),
                    paused_tasks: Vec::new(),
                    device: None,
                },
            })
        );
        assert_eq!(reader.asked(), [(PART.to_owned(), SHA256.to_owned())]);
    }
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

// (2) The reader's refusals pass as they are, Denied with no record: two instances differ
// (`not_single_instance` with their key paths), a top-level key differs (its path), the candidate's
// hash is not the request's (`config_changed`), its name is no candidate's
// (`candidate_name_invalid`).
#[test]
fn b1_1a_2_the_readers_refusals_are_denied_with_their_key_paths_and_record_nothing() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id()];
    let reader = Scripted::new();
    let host = start(&root, ids, Some(Arc::clone(&reader)));
    let both = vec![
        format!("instances[{A}].stuck_recovery"),
        format!("instances[{B}].stuck_recovery"),
    ];
    for (problem, keys) in [
        (InstanceChangeProblem::NotSingleInstance, both),
        (
            InstanceChangeProblem::NotSingleInstance,
            vec!["frame_retention_dedup_lab".to_owned()],
        ),
        (InstanceChangeProblem::ConfigChanged, Vec::new()),
        (InstanceChangeProblem::CandidateNameInvalid, Vec::new()),
    ] {
        reader.answer(Err(
            InstanceChangeRefusal::new(problem).with_keys(keys.clone())
        ));
        let (receipt, outcome) = dry_run(&host, Some(PART), true);
        assert_eq!(receipt.state(), RuntimeReceiptState::Denied, "{receipt:?}");
        assert_eq!(receipt.terminal(), None);
        assert_eq!(
            refusal(outcome, "keys"),
            (problem.as_str().to_owned(), keys)
        );
        assert_eq!(reader.asked().len(), 1);
    }
    host.close().expect("close the host");
}

// (3) The host's own refusals of a dry run, each Denied with no record and before the reader is
// asked: a host started without a reader is `unsupported_change`; a dry run that names no part is
// `candidate_name_invalid`; one whose hash is not `sha256:` and 64 lowercase hexadecimal digits is
// `config_changed`, no file read. Workflow #513 B1-1b: an apply (`dry_run` false) is served and
// recorded as its class records it (`gate_513_b1_1b`), so it left this test.
#[test]
fn b1_1a_3_no_part_a_hash_out_of_form_and_no_reader_are_refused_before_any_read() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id()];
    let reader = Scripted::new();
    reader.answer(Ok(candidate(
        InstanceChangeKind::Unchanged,
        None,
        &[],
        in_use(ids),
    )));
    let host = start(&root, ids, Some(Arc::clone(&reader)));
    let (receipt, outcome) = dry_run(&host, None, true);
    assert_eq!(receipt.state(), RuntimeReceiptState::Denied, "{receipt:?}");
    assert_eq!(
        refusal(outcome, "keys").0,
        InstanceChangeProblem::CandidateNameInvalid.as_str()
    );
    let upper = SHA256.replace('0', "A");
    for out_of_form in [
        "",
        "sha256:00",
        SHA256.trim_start_matches("sha256:"),
        upper.as_str(),
    ] {
        let (receipt, outcome) = dry_run_of(&host, out_of_form, Some(PART), true);
        assert_eq!(receipt.state(), RuntimeReceiptState::Denied, "{receipt:?}");
        assert_eq!(
            refusal(outcome, "keys").0,
            InstanceChangeProblem::ConfigChanged.as_str(),
            "{out_of_form}"
        );
    }
    assert!(reader.asked().is_empty(), "the reader was not asked");
    host.close().expect("close the host");

    let other = TempDir::new().expect("tempdir");
    let host = start(&other, ids, None);
    let (receipt, outcome) = dry_run(&host, Some(PART), true);
    assert_eq!(receipt.state(), RuntimeReceiptState::Denied, "{receipt:?}");
    assert_eq!(
        refusal(outcome, "keys").0,
        InstanceChangeProblem::UnsupportedChange.as_str()
    );
    host.close().expect("close the host");
}

// (4) The host's checks of a change the reader names as A's alone. Over a candidate whose file
// names B's cool-down, B's instruction would be superseded, and over one without B's rows it would
// be dropped: each `other_instances_affected` with B's key. Over a candidate whose `bind_port`
// differs, a row outside A's differs although the files differ in A alone: `checks_disagree` with
// that row. Each Denied with no record.
#[test]
fn b1_1a_4_another_instances_instruction_superseded_or_dropped_or_a_row_outside_refuses() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id()];
    let reader = Scripted::new();
    let host = start(&root, ids, Some(Arc::clone(&reader)));
    let b_cooldown = instance_key(&id_text(ids[1]), STUCK_RECOVERY_COOLDOWN_SECS);

    let mut superseding = instance_rows(ids[0], (900, ConfigParameterSource::Explicit));
    superseding.extend(instance_rows(
        ids[1],
        (300, ConfigParameterSource::Explicit),
    ));
    let dropping = instance_rows(ids[0], (900, ConfigParameterSource::Explicit));
    for rows in [superseding, dropping] {
        reader.answer(Ok(candidate(
            InstanceChangeKind::Change,
            Some((A, ids[0])),
            &[STUCK_RECOVERY_COOLDOWN_SECS],
            manifest(rows, (0, ConfigParameterSource::Default)),
        )));
        let (receipt, outcome) = dry_run(&host, Some(PART), true);
        assert_eq!(receipt.state(), RuntimeReceiptState::Denied, "{receipt:?}");
        assert_eq!(
            refusal(outcome, "keys"),
            (
                InstanceChangeProblem::OtherInstancesAffected
                    .as_str()
                    .to_owned(),
                vec![b_cooldown.clone()]
            )
        );
    }

    let mut rows = instance_rows(ids[0], (900, ConfigParameterSource::Explicit));
    rows.extend(instance_rows(ids[1], DEFAULT));
    reader.answer(Ok(candidate(
        InstanceChangeKind::Change,
        Some((A, ids[0])),
        &[STUCK_RECOVERY_COOLDOWN_SECS],
        manifest(rows, (1, ConfigParameterSource::Explicit)),
    )));
    let (receipt, outcome) = dry_run(&host, Some(PART), true);
    assert_eq!(receipt.state(), RuntimeReceiptState::Denied, "{receipt:?}");
    assert_eq!(
        refusal(outcome, "keys"),
        (
            InstanceChangeProblem::ChecksDisagree.as_str().to_owned(),
            vec!["bind_port".to_owned()]
        )
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

/// The subsystem `name`, on when `enabled`, for the reason `outcome`.
fn subsystem(name: &str, enabled: bool, outcome: Outcome) -> ConfigSubsystem {
    ConfigSubsystem {
        name: name.to_owned(),
        enabled,
        outcome,
    }
}

/// The two subsystems of the instances bound by discovery as the daemon's manifest names them:
/// on, for `count` such instances; off for none.
fn discovery_subsystems(count: usize) -> Vec<ConfigSubsystem> {
    ["mumu_discovery", "emulator_control"]
        .into_iter()
        .map(|name| {
            if count > 0 {
                subsystem(
                    name,
                    true,
                    Outcome::relayed("config_subsystem_discovery_bound").count(count),
                )
            } else {
                subsystem(
                    name,
                    false,
                    Outcome::relayed("config_subsystem_discovery_unbound"),
                )
            }
        })
        .collect()
}

// (5) The candidate's subsystems against those in use, on a host whose manifest names the two
// subsystems of the instances bound by discovery, on for one such instance. A change the reader
// names as A's whose subsystems are on for two (their count alone differs) is answered; one whose
// subsystems are off is `subsystems_changed` naming both, and one that names a third subsystem is
// `subsystems_changed` naming it. Each refusal Denied with no record.
#[test]
fn b1_1a_5_a_subsystem_turned_on_off_or_added_refuses_and_its_count_alone_does_not() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id()];
    let reader = Scripted::new();
    let mut in_use_manifest = in_use(ids);
    in_use_manifest.subsystems = discovery_subsystems(1);
    let host = start_with(&root, ids, in_use_manifest, Some(Arc::clone(&reader)));
    let a_changed = |subsystems: Vec<ConfigSubsystem>| {
        let mut rows = instance_rows(ids[0], (900, ConfigParameterSource::Explicit));
        rows.extend(instance_rows(ids[1], DEFAULT));
        let mut candidate_manifest = manifest(rows, (0, ConfigParameterSource::Default));
        candidate_manifest.subsystems = subsystems;
        candidate(
            InstanceChangeKind::Change,
            Some((A, ids[0])),
            &[STUCK_RECOVERY_COOLDOWN_SECS],
            candidate_manifest,
        )
    };

    reader.answer(Ok(a_changed(discovery_subsystems(2))));
    let (receipt, outcome) = dry_run(&host, Some(PART), true);
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{outcome:?}"
    );

    let mut third = discovery_subsystems(1);
    third.push(subsystem(
        "recognition_packages",
        true,
        Outcome::relayed("config_subsystem_configured"),
    ));
    for (subsystems, named) in [
        (
            discovery_subsystems(0),
            vec!["emulator_control".to_owned(), "mumu_discovery".to_owned()],
        ),
        (third, vec!["recognition_packages".to_owned()]),
    ] {
        reader.answer(Ok(a_changed(subsystems)));
        let (receipt, outcome) = dry_run(&host, Some(PART), true);
        assert_eq!(receipt.state(), RuntimeReceiptState::Denied, "{receipt:?}");
        assert_eq!(
            refusal(outcome, "keys"),
            (
                InstanceChangeProblem::SubsystemsChanged.as_str().to_owned(),
                named
            )
        );
    }
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}
