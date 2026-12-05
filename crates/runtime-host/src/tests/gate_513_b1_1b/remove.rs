// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #513 B1-3a (the coordinator's rulings 66 to 75 of 12-05): the apply of
// `ApplyInstanceChange` whose file removes one instance, on the bench of `gate_513_b1_1b`: the host
// runs A and B (the file in use) on default fake devices with the test's backend table. A scripted
// reader answers a dry run and an apply alike with the file that removes A or B (its manifest, its
// policy inputs and its order without that instance), written out on its own (`removes`), not by
// the settings a restart of that file starts with (`file_of`). A restart of the applied file is a
// start of the same root with that file's settings and the fake provider advertising the instance
// left. Pauses are compared without their revision (the coordinator's shape). Fix round 1 (the
// coordinator's rulings 76 to 79 of 12-05): the door a removal closes (77) and the task packages of
// a game no instance plays any more (78, on the composer bench of B1-1b's test 5).

use super::super::gate_369_s6c::pause;
use super::super::gate_386_sr3::{REFUSED_ID, refused_package, write_package};
use super::super::gate_398_rd1b::resolved_handset;
use super::*;
use crate::pack_admission::PackAdmissionHold;
use actingcommand_scheduler::{ClaimKind, SchedulerError};

/// The hash of the file without the removed instance, and of the file that then adds C.
const REMOVED: &str = "sha256:3333333333333333333333333333333333333333333333333333333333333333";
const READDED: &str = "sha256:4444444444444444444444444444444444444444444444444444444444444444";
/// The candidate a dry run names.
const PART: &str = "actingd.config.json.new-1.part";
/// The instances of the file in use, by their place in `ids`.
const IN_FILE: [&str; 2] = [A, B];

/// The instance the file of `at`'s removal keeps: its alias and id.
fn kept(ids: [InstanceId; 3], at: usize) -> (&'static str, InstanceId) {
    let other = 1 - at;
    (IN_FILE[other], ids[other])
}

/// What the reader hands the host for the file that removes `IN_FILE[at]`, read for `state_root`:
/// the kept instance's manifest, policy inputs and order, and the file's selection.
fn removes(state_root: &Path, ids: [InstanceId; 3], at: usize) -> AppliedConfiguration {
    let (alias, id) = kept(ids, at);
    AppliedConfiguration {
        candidate: ReassembledCandidate {
            config_sha256: REMOVED.to_owned(),
            kind: InstanceChangeKind::Remove,
            instance: Some((IN_FILE[at].to_owned(), ids[at])),
            changed_members: Vec::new(),
            manifest: manifest(&[id]),
            discovery_bound: BTreeSet::new(),
        },
        host: RuntimeHostConfig::new(state_root, SALT)
            .with_config_selection(selection(REMOVED))
            .with_instance_order(vec![alias.to_owned()])
            .with_policy_inputs(policy(&[alias]))
            .with_config_manifest(manifest(&[id])),
        added: None,
    }
}

/// The reader's answer for the file that removes `IN_FILE[at]`, changed by `change`.
fn removes_but(
    state_root: &Path,
    ids: [InstanceId; 3],
    at: usize,
    change: impl Fn(&mut AppliedConfiguration) + Send + Sync + 'static,
) -> Answer {
    let state_root = state_root.to_path_buf();
    Box::new(move || {
        let mut applied = removes(&state_root, ids, at);
        change(&mut applied);
        Ok(applied)
    })
}

/// What the reader hands the host for the file that then adds C after A, B removed: C's entry
/// declaring `start_paused`, its rows and policy row, the order A, C.
fn adds_c_after_a(state_root: &Path, ids: [InstanceId; 3]) -> AppliedConfiguration {
    AppliedConfiguration {
        candidate: ReassembledCandidate {
            config_sha256: READDED.to_owned(),
            kind: InstanceChangeKind::Add,
            instance: Some((C.to_owned(), ids[2])),
            changed_members: Vec::new(),
            manifest: manifest(&[ids[0], ids[2]]),
            discovery_bound: BTreeSet::new(),
        },
        host: RuntimeHostConfig::new(state_root, SALT)
            .with_config_selection(selection(READDED))
            .with_start_paused(BTreeSet::from([ids[2]]))
            .with_instance_order(vec![A.to_owned(), C.to_owned()])
            .with_policy_inputs(policy(&[A, C]))
            .with_config_manifest(manifest(&[ids[0], ids[2]])),
        added: Some(AddedInstance::Registered(spec_of(C, ids[2]))),
    }
}

/// A reader of the configuration that answers a dry run and an apply alike, as the test sets
/// it, and notes the hashes it adopted.
struct Remover {
    answer: Mutex<Answer>,
    adopted: Mutex<Vec<String>>,
}

impl Remover {
    fn answer(&self, answer: Answer) {
        *self.answer.lock().expect("the answer") = answer;
    }
}

impl InstanceReassembler for Remover {
    fn reassemble_candidate(
        &self,
        _part: &str,
        _config_sha256: &str,
    ) -> Result<ReassembledCandidate, InstanceChangeRefusal> {
        let answer = self.answer.lock().expect("the answer");
        answer.as_ref()().map(|applied| applied.candidate)
    }

    fn reassemble_configuration(
        &self,
        _config_sha256: &str,
        _discovered: &[DiscoveredPlace],
    ) -> Result<AppliedConfiguration, InstanceChangeRefusal> {
        let answer = self.answer.lock().expect("the answer");
        answer.as_ref()()
    }

    fn adopt(&self, config_sha256: &str) -> bool {
        self.adopted
            .lock()
            .expect("the adoptions")
            .push(config_sha256.to_owned());
        true
    }
}

/// One host of a removal test with its reader and its table.
struct RemovalBench {
    host: RuntimeHost,
    reader: Arc<Remover>,
    table: Arc<Table>,
}

/// The fake provider of A, B and C (`states`), advertising `advertised`.
fn provider_of(
    ids: [InstanceId; 3],
    states: &[Arc<FakeState>; 3],
    advertised: &[&str],
) -> FakeProvider {
    FakeProvider::from_entries(
        [A, B, C]
            .into_iter()
            .zip(ids)
            .zip(states.iter())
            .map(|((alias, id), state)| (alias.to_owned(), id, Arc::clone(state)))
            .collect::<Vec<_>>(),
    )
    .with_inventory(advertised.iter().map(|alias| (*alias).to_owned()))
}

/// A start of `root` running the file in use (A and B) on `provider`, its settings changed by
/// `settings`, with a reader answering the file that removes `IN_FILE[at]`.
fn start_removal(
    root: &TempDir,
    ids: [InstanceId; 3],
    provider: FakeProvider,
    at: usize,
    settings: impl FnOnce(RuntimeHostConfig) -> RuntimeHostConfig,
) -> RemovalBench {
    let provider = Arc::new(provider);
    let reader = Arc::new(Remover {
        answer: Mutex::new(removes_but(root.path(), ids, at, |_| {})),
        adopted: Mutex::new(Vec::new()),
    });
    let table = Arc::new(Table {
        provider: Arc::clone(&provider),
        registered: Mutex::new(Vec::new()),
        report: None,
    });
    let offered: Arc<dyn InstanceRegistry> = Arc::clone(&table) as Arc<dyn InstanceRegistry>;
    let provider: Arc<dyn ExecutionBackendProvider> = provider;
    let settings = settings(file_settings(config(root), root.path(), ids, false))
        .with_instance_reassembler(Arc::clone(&reader) as Arc<dyn InstanceReassembler>);
    let host = RuntimeHost::start_with_provider(settings, move |startup| {
        startup.offer_instance_registry(offered);
        Ok(provider)
    })
    .expect("the host starts");
    RemovalBench {
        host,
        reader,
        table,
    }
}

/// `config` with the settings a start of the file of the instances `aliases` (their ids `ids`)
/// whose hash is `sha256` takes: its manifest, selection, order and policy inputs.
fn file_of(
    config: RuntimeHostConfig,
    ids: &[InstanceId],
    aliases: &[&str],
    sha256: &str,
) -> RuntimeHostConfig {
    config
        .with_config_manifest(manifest(ids))
        .with_config_selection(selection(sha256))
        .with_instance_order(aliases.iter().map(|alias| (*alias).to_owned()).collect())
        .with_policy_inputs(policy(aliases))
}

/// A start of `root` running the file that removes `IN_FILE[at]`, as a restart after the apply.
fn restart_without(
    root: &TempDir,
    ids: [InstanceId; 3],
    states: &[Arc<FakeState>; 3],
    at: usize,
) -> RuntimeHost {
    let (alias, id) = kept(ids, at);
    RuntimeHost::start(
        file_of(config(root), &[id], &[alias], REMOVED),
        Arc::new(provider_of(ids, states, &[alias])),
    )
    .expect("the restart of the applied file")
}

/// `alias` paused by a person's pause, released before the request answers.
fn pause_released(host: &RuntimeHost, alias: &str, connection: u64) {
    let paused = pause(host, instance_scope(alias), connection);
    assert_eq!(paused.state(), RuntimeReceiptState::Completed, "{paused:?}");
}

/// The instruction value of `id`'s stuck-recovery cool-down set to 120.
fn set_cooldown(host: &RuntimeHost, id: InstanceId) {
    let (set, _, _) = ask(
        host,
        RuntimeOperation::ConfigureSettings {
            changes: vec![ConfigSettingChange {
                key: instance_key(&id_text(id), STUCK_RECOVERY_COOLDOWN_SECS),
                value: Some(json!(120)),
            }],
            expected_version: None,
        },
    );
    assert_eq!(set.state(), RuntimeReceiptState::Completed, "{set:?}");
}

/// A dry run of the file whose hash is `REMOVED`, naming the candidate `PART`.
fn dry_run(host: &RuntimeHost) -> (RuntimeReceipt, Option<Outcome>, RequestId) {
    ask(
        host,
        RuntimeOperation::ApplyInstanceChange {
            config_sha256: REMOVED.to_owned(),
            part: Some(PART.to_owned()),
            dry_run: true,
        },
    )
}

/// The completed answer of `IN_FILE[at]`'s removal: a dry run or not, the file's hash.
fn assert_removed(receipt: &RuntimeReceipt, ids: [InstanceId; 3], at: usize, dry_run: bool) {
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    assert_eq!(receipt.terminal().is_some(), !dry_run, "command.validated");
    assert_eq!(
        receipt.result(),
        Some(&RuntimeResult::InstanceChangeApplied {
            change: actingcommand_contract::InstanceChange {
                dry_run,
                config_sha256: REMOVED.to_owned(),
                kind: InstanceChangeKind::Remove,
                instance_alias: Some(IN_FILE[at].to_owned()),
                instance_id: Some(ids[at]),
                changed_members: Vec::new(),
            },
        })
    );
}

/// Nothing of `IN_FILE[at]` in `summary`: not registered, no pause, no record, no worker, no
/// monitor alias, no policy identity, no configured emulator start; the configuration's selection
/// the applied file's.
fn assert_gone(summary: &InstanceStateSummary, ids: [InstanceId; 3], at: usize) {
    let alias = IN_FILE[at];
    assert!(!summary.registered.contains_key(alias), "{summary:?}");
    assert!(!summary.instance_pauses.contains_key(alias), "{summary:?}");
    assert!(
        !summary.instance_table.contains_key(&ids[at]),
        "{summary:?}"
    );
    assert!(
        !summary
            .worker_names
            .contains(&format!("actingd-instance-{alias}")),
        "{summary:?}"
    );
    assert!(
        !summary.monitor_aliases.iter().any(|known| known == alias),
        "{summary:?}"
    );
    assert!(
        summary
            .policy_identities
            .iter()
            .all(|identity| identity[0] != alias),
        "{summary:?}"
    );
    assert!(
        !summary
            .emulator_autostart
            .iter()
            .any(|known| known == alias)
    );
    assert_eq!(
        summary
            .config_facts
            .get(actingcommand_contract::CONFIG_SELECTION_FACT_KEY),
        Some(
            &selection(REMOVED)
                .to_fact_record(0, OriginModule::Runtime)
                .value
        )
    );
}

/// The reader's answer that refuses every read with `refusal`.
fn refusing(refusal: InstanceChangeRefusal) -> Answer {
    Box::new(move || Err(refusal.clone()))
}

/// The `alias` value of the refusal `outcome` carries.
fn refused_alias(outcome: &Outcome) -> Option<String> {
    outcome
        .value("alias")
        .and_then(Value::as_str)
        .map(str::to_owned)
}

// (1) B paused, then removed while A's direct run is held at its device's open: a dry run answers
// the removal and records nothing; the apply completes (the change, `command.validated` its
// terminal), A's run then ends a success, A is never paused and nothing is paused globally; B is
// gone from every part of the summary, its backend entry retired once, the file adopted, and no
// store of the host keeps anything of B.
#[test]
fn b1_3a_1_an_instance_removed_while_another_runs_goes_and_the_run_ends() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = [(); 3].map(|()| Arc::new(FakeState::default()));
    let package = direct_run_package(&root, &states[0]);
    let bench = start_removal(&root, ids, provider_of(ids, &states, &IN_FILE), 1, |s| s);
    let host = &bench.host;
    pause_released(host, B, 5140);
    let (checked, _, _) = dry_run(host);
    assert_removed(&checked, ids, 1, true);
    assert!(bench.reader.adopted.lock().expect("the reader").is_empty());
    let (entered, opening) = mpsc::channel();
    let (release, released) = mpsc::channel();
    *states[0].open_hold.lock().expect("fake open hold") = Some((entered, released));
    let run_ids = IdentifierIssuer::new().expect("identifier issuer");
    let run = runtime_request(
        &run_ids,
        RuntimeOperation::run_contained_task(
            A,
            run_ids.mint_holder_id().expect("holder"),
            ContainedTaskRequest::new(package).expect("task request"),
        ),
    );
    let (ran, (applied, outcome, _)) = thread::scope(|scope| {
        let running = scope.spawn(|| {
            host.process_request_for_test(&run, ConnectionId::new(5141).expect("connection"))
                .expect("A's run")
        });
        opening
            .recv_timeout(GATE_WAIT)
            .expect("A's run is opening its device");
        let applied = apply(host, REMOVED, None);
        release.send(()).expect("let A's open go on");
        (running.join().expect("A's run thread"), applied)
    });
    assert!(outcome.is_none(), "{outcome:?}");
    assert_removed(&applied, ids, 1, false);
    assert_eq!(ran.state(), RuntimeReceiptState::Completed, "{ran:?}");
    assert!(matches!(
        ran.result(),
        Some(RuntimeResult::ContainedTaskCompleted {
            task_result: TaskOutcome::Success,
            ..
        })
    ));
    let after = summary(host);
    assert!(!after.instance_pauses.contains_key(A), "{after:?}");
    assert_eq!(after.global_pause, None);
    assert!(after.registered.contains_key(A));
    assert_gone(&after, ids, 1);
    assert_eq!(
        *bench.table.registered.lock().expect("the table"),
        [format!("-{B}")]
    );
    assert_eq!(*bench.reader.adopted.lock().expect("the reader"), [REMOVED]);
    assert_eq!(
        host.instance_leftovers_for_test(ids[1], B)
            .expect("what the stores keep of B"),
        Vec::<&str>::new()
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

/// The summary a removal of `IN_FILE[at]` left on a root of its own, the instance's cool-down set
/// by an instruction and the instance paused first, and the summary a restart of the applied file
/// then leaves. The kept instance's place is numbered again by the file's order (the first), and
/// the removed instance's instruction value left `host.config_overrides` with it.
fn removed_and_restarted(
    ids: [InstanceId; 3],
    at: usize,
) -> (InstanceStateSummary, InstanceStateSummary) {
    let root = TempDir::new().expect("tempdir");
    let states = [(); 3].map(|()| Arc::new(FakeState::default()));
    let bench = start_removal(&root, ids, provider_of(ids, &states, &IN_FILE), at, |s| s);
    set_cooldown(&bench.host, ids[at]);
    pause_released(&bench.host, IN_FILE[at], 5150);
    let (receipt, _, _) = apply(&bench.host, REMOVED, None);
    assert_removed(&receipt, ids, at, false);
    let removed = summary(&bench.host);
    assert_gone(&removed, ids, at);
    assert_eq!(removed.instance_table[&kept(ids, at).1].file_position, 0);
    let overrides = bench
        .host
        .runtime_fact_snapshot()
        .expect("the facts")
        .records
        .into_iter()
        .find(|record| record.key == actingcommand_contract::CONFIG_OVERRIDES_FACT_KEY)
        .expect("the instruction values");
    assert_eq!(
        overrides.value,
        ContractFactValue::RecordList(Vec::new()),
        "the removed instance's value left with it"
    );
    assert!(bench.host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
    let restarted = restart_without(&root, ids, &states, at);
    let again = summary(&restarted);
    assert!(restarted.fatal_error().expect("runtime health").is_none());
    restarted.close().expect("close the restarted host");
    (removed, again)
}

// (2) A, the first of the file, its cool-down set by an instruction, paused and removed: B's place
// is numbered again (0), A's instruction value is dropped from `host.config_overrides`; then the
// host closed and the same root started with the applied file's settings: its summary equals the
// removal's, pauses by scope, alias, reason and stage, the configuration's version token and facts,
// the instance table and the workers included.
#[test]
fn b1_3a_2_a_restart_of_the_file_without_the_instance_leaves_the_summary_the_removal_left() {
    let ids = [instance_id(), instance_id(), instance_id()];
    let (removed, restarted) = removed_and_restarted(ids, 0);
    assert_eq!(
        restarted.without_pause_revisions(),
        removed.without_pause_revisions()
    );
}

// (3) The coordinator's design, the table of a removal's ends (4.2): the file replaced and no apply
// (the Runtime stopped before it), and the apply stopped after each of its steps from its door on
// (fix round 1, ruling 77: the door; the close, the pause rows, the configuration facts, memory):
// the Runtime halts where an apply stopped, and a start of the same root with the applied file
// leaves the summary a restart after the completed removal leaves (ruling 76: whatever the stop,
// `host.start_pause_applied` as the completed removal left it).
#[test]
fn b1_3a_3_a_removal_stopped_at_any_point_restarts_to_the_completed_removals_state() {
    let ids = [instance_id(), instance_id(), instance_id()];
    let reference = rootless(removed_and_restarted(ids, 0).1.without_pause_revisions());
    for step in [
        None,
        Some(ApplyStep::DoorClosed),
        Some(ApplyStep::Closed),
        Some(ApplyStep::Paused),
        Some(ApplyStep::Configured),
        Some(ApplyStep::Retired),
    ] {
        let root = TempDir::new().expect("tempdir");
        let states = [(); 3].map(|()| Arc::new(FakeState::default()));
        let bench = start_removal(&root, ids, provider_of(ids, &states, &IN_FILE), 0, |s| s);
        set_cooldown(&bench.host, ids[0]);
        pause_released(&bench.host, A, 5160);
        match step {
            None => bench.host.close().expect("close the host"),
            Some(step) => {
                bench
                    .host
                    .stop_apply_after_for_test(Some(step))
                    .expect("arm the stop");
                let (receipt, _, _) = apply(&bench.host, REMOVED, None);
                assert_eq!(
                    receipt.state(),
                    RuntimeReceiptState::Failed,
                    "{step:?}: {receipt:?}"
                );
                assert!(
                    bench.host.fatal_error().expect("runtime health").is_some(),
                    "{step:?}"
                );
                assert!(bench.host.close().is_err(), "{step:?}: the Runtime halted");
            }
        }
        let restarted = restart_without(&root, ids, &states, 0);
        let again = summary(&restarted);
        assert!(
            restarted.fatal_error().expect("runtime health").is_none(),
            "{step:?}"
        );
        restarted.close().expect("close the restarted host");
        assert_eq!(
            rootless(again.without_pause_revisions()),
            reference,
            "{step:?}"
        );
    }
}

// (4) An instance that is not quiet is refused `instance_not_quiet` naming it, its request recorded
// as its client command, `command.received` and `command.rejected` alone, with the summary, the
// Runtime's facts and its device's closes as they were: A not paused (a dry run still answers the
// removal: only an apply judges quiet); A paused while a direct run on it is held at its device's
// open (its lease and its guard taken), which then ends a success.
#[test]
fn b1_3a_4_an_instance_not_quiet_is_refused_and_nothing_is_written_or_closed() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = [(); 3].map(|()| Arc::new(FakeState::default()));
    let package = direct_run_package(&root, &states[0]);
    let bench = start_removal(&root, ids, provider_of(ids, &states, &IN_FILE), 0, |s| s);
    let host = &bench.host;
    let refused = |label: &str| {
        let closes = states[0].close_count.load(Ordering::SeqCst);
        let before = summary(host);
        let facts = host.runtime_fact_snapshot().expect("the facts").records;
        let (receipt, outcome, request_id) = apply(host, REMOVED, None);
        assert_eq!(
            receipt.state(),
            RuntimeReceiptState::Denied,
            "{label}: {receipt:?}"
        );
        let outcome = outcome.expect("the refusal's outcome");
        assert_eq!(refused_alias(&outcome).as_deref(), Some(A), "{label}");
        assert_eq!(
            problem(Some(outcome)),
            InstanceChangeProblem::InstanceNotQuiet.as_str(),
            "{label}"
        );
        assert_refusal_records_alone(host, request_id, label);
        assert_eq!(summary(host), before, "{label}: nothing changes");
        assert_eq!(
            host.runtime_fact_snapshot().expect("the facts").records,
            facts,
            "{label}: no fact changes"
        );
        assert_eq!(
            states[0].close_count.load(Ordering::SeqCst),
            closes,
            "{label}: nothing closed"
        );
    };
    let (checked, _, _) = dry_run(host);
    assert_removed(&checked, ids, 0, true);
    refused("not paused");
    pause_released(host, A, 5170);
    let (entered, opening) = mpsc::channel();
    let (release, released) = mpsc::channel();
    *states[0].open_hold.lock().expect("fake open hold") = Some((entered, released));
    let run_ids = IdentifierIssuer::new().expect("identifier issuer");
    let run = runtime_request(
        &run_ids,
        RuntimeOperation::run_contained_task(
            A,
            run_ids.mint_holder_id().expect("holder"),
            ContainedTaskRequest::new(package).expect("task request"),
        ),
    );
    let ran = thread::scope(|scope| {
        let running = scope.spawn(|| {
            host.process_request_for_test(&run, ConnectionId::new(5171).expect("connection"))
                .expect("A's run")
        });
        opening
            .recv_timeout(GATE_WAIT)
            .expect("A's run is opening its device");
        refused("a direct run held at its open");
        release.send(()).expect("let A's open go on");
        running.join().expect("A's run thread")
    });
    assert_eq!(ran.state(), RuntimeReceiptState::Completed, "{ran:?}");
    assert!(summary(host).registered.contains_key(A));
    assert!(bench.table.registered.lock().expect("the table").is_empty());
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// (5) The removals this Runtime does not make take the restart path: a member of a device group (B's
// entry names one) and a handset (B an unbound one) are `unsupported_change` naming B, in a dry run
// (a group member with its entry's `device_group` as the key) and in an apply alike, the apply's
// request recorded as its command, `command.received` and `command.rejected` alone and nothing
// changed.
#[test]
fn b1_3a_5_a_group_member_or_a_handset_is_unsupported() {
    let grouped = |settings: RuntimeHostConfig| {
        settings.with_device_group_names(BTreeMap::from([(B.to_owned(), "b1-3a-group".to_owned())]))
    };
    for handset in [false, true] {
        let root = TempDir::new().expect("tempdir");
        let ids = [instance_id(), instance_id(), instance_id()];
        let states = [(); 3].map(|()| Arc::new(FakeState::default()));
        let provider = provider_of(ids, &states, &IN_FILE);
        let bench = if handset {
            let provider = provider.with_resolved_for(
                B,
                resolved_handset(
                    B,
                    ids[1],
                    actingcommand_execution_kernel::HandsetEndpoint::Unbound,
                ),
            );
            start_removal(&root, ids, provider, 1, |s| s)
        } else {
            start_removal(&root, ids, provider, 1, grouped)
        };
        let host = &bench.host;
        let (checked, outcome, _) = dry_run(host);
        assert_eq!(
            checked.state(),
            RuntimeReceiptState::Denied,
            "{handset}: {checked:?}"
        );
        let outcome = outcome.expect("the dry run's refusal");
        assert_eq!(refused_alias(&outcome).as_deref(), Some(B), "{handset}");
        if !handset {
            assert_eq!(
                outcome.value("keys"),
                Some(&json!([format!("instances[{B}].device_group")])),
                "{outcome:?}"
            );
        }
        assert_eq!(
            problem(Some(outcome)),
            InstanceChangeProblem::UnsupportedChange.as_str()
        );
        let before = summary(host);
        let (receipt, outcome, request_id) = apply(host, REMOVED, None);
        assert_eq!(
            receipt.state(),
            RuntimeReceiptState::Denied,
            "{handset}: {receipt:?}"
        );
        assert_eq!(
            problem(outcome),
            InstanceChangeProblem::UnsupportedChange.as_str()
        );
        assert_refusal_records_alone(host, request_id, "unsupported");
        assert_eq!(summary(host), before, "{handset}: nothing changes");
        assert!(bench.table.registered.lock().expect("the table").is_empty());
        assert!(bench.reader.adopted.lock().expect("the reader").is_empty());
        assert!(host.fatal_error().expect("runtime health").is_none());
        bench.host.close().expect("close the host");
    }
}

// (6) B removed, then C added on the same fake device B ran on (one device state for both): the add
// completes as any add, C held by its first-start pause and nothing of B kept; once C is resumed, a
// direct run on it ends a success (no fence or other state of B came with the device).
#[test]
fn b1_3a_6_the_device_of_a_removed_instance_added_again_is_a_new_instance() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let device = Arc::new(FakeState::default());
    let states = [
        Arc::new(FakeState::default()),
        Arc::clone(&device),
        Arc::clone(&device),
    ];
    let bench = start_removal(&root, ids, provider_of(ids, &states, &IN_FILE), 1, |s| s);
    let host = &bench.host;
    pause_released(host, B, 5180);
    let (removed, _, _) = apply(host, REMOVED, None);
    assert_removed(&removed, ids, 1, false);
    let state_root = root.path().to_path_buf();
    bench
        .reader
        .answer(Box::new(move || Ok(adds_c_after_a(&state_root, ids))));
    let (added, outcome, _) = apply(host, READDED, None);
    assert_eq!(added.state(), RuntimeReceiptState::Completed, "{outcome:?}");
    let after = summary(host);
    assert_eq!(after.registered[C].0, ids[2], "{after:?}");
    assert_eq!(after.instance_pauses[C].0, INSTANCE_ADDED_PAUSE_REASON);
    assert!(!after.registered.contains_key(B));
    assert_eq!(after.instance_table[&ids[2]].file_position, 1);
    assert_eq!(
        host.instance_leftovers_for_test(ids[1], B)
            .expect("what the stores keep of B"),
        Vec::<&str>::new()
    );
    assert!(
        !host
            .instance_leftovers_for_test(ids[2], C)
            .expect("what the stores keep of C")
            .contains(&"resource_fences")
    );
    let resumed = resume(host, instance_scope(C), 5181);
    assert_eq!(
        resumed.state(),
        RuntimeReceiptState::Completed,
        "{resumed:?}"
    );
    let package = direct_run_package(&root, &states[2]);
    let run_ids = IdentifierIssuer::new().expect("identifier issuer");
    let (on_c, _, _) = ask(
        host,
        RuntimeOperation::run_contained_task(
            C,
            run_ids.mint_holder_id().expect("holder"),
            ContainedTaskRequest::new(package).expect("task request"),
        ),
    );
    assert_eq!(on_c.state(), RuntimeReceiptState::Completed, "{on_c:?}");
    assert_eq!(
        *bench.table.registered.lock().expect("the table"),
        [format!("-{B}"), C.to_owned()]
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// (7) The coordinator's ruling 73: B's monitor configured (the resident loop held, so no probe
// runs), B paused and removed. A restart of the applied file starts, and so does the next one (the
// first seeds the tagged state, the second loads it from its records): each drops B's monitor
// records and says so once, `monitor_record_dropped` naming B, its registry admitting A alone.
#[test]
fn b1_3a_7_a_removed_instances_monitor_records_are_dropped_at_each_start() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = [(); 3].map(|()| Arc::new(FakeState::default()));
    let bench = start_removal(&root, ids, provider_of(ids, &states, &IN_FILE), 1, |s| s);
    let host = &bench.host;
    host.hold_monitor_loop_for_test()
        .expect("hold the monitor loop");
    let (configured, _, _) = ask(
        host,
        RuntimeOperation::ConfigureMonitor {
            instance_alias: B.to_owned(),
            policy: actingcommand_contract::RuntimeMonitorPolicy::new(60_000, "home", false)
                .expect("monitor policy"),
        },
    );
    assert_eq!(
        configured.state(),
        RuntimeReceiptState::Completed,
        "{configured:?}"
    );
    pause_released(host, B, 5190);
    let (removed, _, _) = apply(host, REMOVED, None);
    assert_removed(&removed, ids, 1, false);
    assert_eq!(summary(host).monitor_aliases, [A.to_owned()]);
    bench.host.close().expect("close the host");
    for start in ["seeding", "loading"] {
        let restarted = restart_without(&root, ids, &states, 1);
        let dropped = restarted
            .monitor_registry_restore()
            .iter()
            .map(|line| (line.code().as_str().to_owned(), refused_alias(line)))
            .collect::<Vec<_>>();
        assert_eq!(
            dropped,
            [(
                HostCode::MonitorRecordDropped.as_str().to_owned(),
                Some(B.to_owned())
            )],
            "{start}"
        );
        assert_eq!(
            summary(&restarted).monitor_aliases,
            [A.to_owned()],
            "{start}"
        );
        assert!(
            restarted.fatal_error().expect("runtime health").is_none(),
            "{start}"
        );
        restarted.close().expect("close the restarted host");
    }
}

// (8) A file that differs elsewhere than the removed instance is refused as before, B paused or not
// (the refusals come before its quiet): over B's removal, A's instruction value superseded by the
// file (`other_instances_affected`); `bind_port` changed (`checks_disagree`); the reader's
// `not_single_instance`; a registration added beside the removal (`unsupported_change`). Each is
// Denied, its request recorded as its command, `command.received` and `command.rejected` alone, the
// summary and the Runtime's facts as they were, and no backend entry retired.
#[test]
fn b1_3a_8_a_difference_outside_the_removed_instance_is_refused() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = [(); 3].map(|()| Arc::new(FakeState::default()));
    let bench = start_removal(&root, ids, provider_of(ids, &states, &IN_FILE), 1, |s| s);
    let host = &bench.host;
    set_cooldown(host, ids[0]);
    let a_cooldown = instance_key(&id_text(ids[0]), STUCK_RECOVERY_COOLDOWN_SECS);
    let state_root = root.path();
    let cases: Vec<(Answer, InstanceChangeProblem)> = vec![
        (
            removes_but(state_root, ids, 1, move |applied| {
                for row in &mut applied.candidate.manifest.parameters {
                    if row.key == a_cooldown {
                        row.value = FactScalar::Integer(300);
                        row.source = ConfigParameterSource::Explicit;
                    }
                }
            }),
            InstanceChangeProblem::OtherInstancesAffected,
        ),
        (
            removes_but(state_root, ids, 1, |applied| {
                for row in &mut applied.candidate.manifest.parameters {
                    if row.key == "bind_port" {
                        row.value = FactScalar::Integer(1);
                        row.source = ConfigParameterSource::Explicit;
                    }
                }
            }),
            InstanceChangeProblem::ChecksDisagree,
        ),
        (
            refusing(
                InstanceChangeRefusal::new(InstanceChangeProblem::NotSingleInstance)
                    .with_keys(["bind_host".to_owned()]),
            ),
            InstanceChangeProblem::NotSingleInstance,
        ),
        (
            removes_but(state_root, ids, 1, move |applied| {
                applied.added = Some(AddedInstance::Registered(spec_of(B, ids[1])));
            }),
            InstanceChangeProblem::UnsupportedChange,
        ),
    ];
    for (paused, (answer, expected)) in [false, false, true, true].into_iter().zip(cases) {
        if paused && !summary(host).instance_pauses.contains_key(B) {
            pause_released(host, B, 5200);
        }
        bench.reader.answer(answer);
        let before = summary(host);
        let facts = host.runtime_fact_snapshot().expect("the facts").records;
        let (receipt, outcome, request_id) = apply(host, REMOVED, None);
        assert_eq!(
            receipt.state(),
            RuntimeReceiptState::Denied,
            "{expected:?}: {receipt:?}"
        );
        assert_eq!(problem(outcome), expected.as_str());
        assert_refusal_records_alone(host, request_id, expected.as_str());
        assert_eq!(summary(host), before, "{expected:?}: nothing changes");
        assert_eq!(
            host.runtime_fact_snapshot().expect("the facts").records,
            facts,
            "{expected:?}: no fact changes"
        );
        assert!(bench.table.registered.lock().expect("the table").is_empty());
    }
    assert!(bench.reader.adopted.lock().expect("the reader").is_empty());
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

/// `error` is the scheduler's refusal of a retired device: `instance_unknown`, not fatal.
fn assert_instance_unknown(error: &RuntimeHostError, label: &str) {
    assert_eq!(
        error.projection().code,
        RuntimeErrorCode::InstanceUnknown,
        "{label}: {error:?}"
    );
    assert!(!error.is_fatal(), "{label}: {error:?}");
}

/// The summary `host` leaves, `host` then closed, against the summary a restart of the file that
/// removes `IN_FILE[at]` leaves: equal, pauses without their revision.
fn assert_restart_leaves(
    host: RuntimeHost,
    root: &TempDir,
    ids: [InstanceId; 3],
    states: &[Arc<FakeState>; 3],
    at: usize,
) {
    let removed = summary(&host);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
    let restarted = restart_without(root, ids, states, at);
    let again = summary(&restarted);
    assert!(restarted.fatal_error().expect("runtime health").is_none());
    restarted.close().expect("close the restarted host");
    assert_eq!(
        rootless(again.without_pause_revisions()),
        rootless(removed.without_pause_revisions())
    );
}

// (9) The coordinator's ruling 77, a request after the door: B paused, its removal held right after
// its door closed (holding B's admission guard and the configuration's gate, B still registered).
// A client's queued lease of B and the Runtime's own ladder claim of B, each resolving B as
// registered then, reach the scheduler and are refused `instance_unknown`, not fatal, and B's device
// has no lease and no queued entry. Let go, the removal completes, the scheduler holds nothing of
// B's device, and a restart of the applied file leaves the summary the removal left.
#[test]
fn b1_3a_9_a_request_after_the_door_is_refused_and_leaves_nothing_in_the_scheduler() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = [(); 3].map(|()| Arc::new(FakeState::default()));
    let bench = start_removal(&root, ids, provider_of(ids, &states, &IN_FILE), 1, |s| s);
    let host = &bench.host;
    pause_released(host, B, 5210);
    let (closed, door) = mpsc::channel();
    let (go_on, gone_on) = mpsc::channel::<()>();
    host.run_after_removal_door_for_test(Box::new(move || {
        closed.send(()).expect("the door closed");
        gone_on
            .recv_timeout(GATE_WAIT)
            .expect("the removal goes on");
    }))
    .expect("arm the door's hook");
    let request_ids = IdentifierIssuer::new().expect("identifier issuer");
    let queued = runtime_request(
        &request_ids,
        RuntimeOperation::queue_lease(
            B,
            request_ids.mint_holder_id().expect("holder"),
            LeaseQueuePolicy::new(LeasePriority::Normal, 2_000).expect("queue policy"),
        ),
    );
    let ((applied, _, _), queued_lease, ladder, during) = thread::scope(|scope| {
        let removing = scope.spawn(|| apply(host, REMOVED, None));
        door.recv_timeout(GATE_WAIT)
            .expect("the removal closed its door");
        let queued_lease = host
            .process_request_for_test(&queued, ConnectionId::new(5211).expect("connection"))
            .expect("the queued lease's receipt");
        let ladder = host.request_host_claim_for_test(B, ClaimKind::Ladder).err();
        let during = host.instance_claims_for_test(B).expect("B's claims");
        go_on.send(()).expect("let the removal go on");
        (
            removing.join().expect("the removal's thread"),
            queued_lease,
            ladder,
            during,
        )
    });
    assert_eq!(
        queued_lease.state(),
        RuntimeReceiptState::Denied,
        "{queued_lease:?}"
    );
    assert_eq!(
        queued_lease
            .error_projection()
            .expect("the queued lease's refusal")
            .code,
        RuntimeErrorCode::InstanceUnknown
    );
    assert_instance_unknown(&ladder.expect("the ladder claim is refused"), "ladder");
    assert_eq!(during, (None, Vec::new()), "nothing on B's device");
    assert_removed(&applied, ids, 1, false);
    assert!(
        !host
            .scheduler_holds_device_for_test(ids[1])
            .expect("the scheduler")
    );
    assert_restart_leaves(bench.host, &root, ids, &states, 1);
}

// (10) The coordinator's ruling 77, a request that resolved the alias before the removal: B paused
// and removed; then each request a client's or the Runtime's own request makes of B's device once it
// resolved B (an immediate claim, a queued claim, a client's queued lease and a session close
// ahead), asked under the device's queue-order lock and the scheduler's lock as such a request asks
// it, is refused `DeviceRetired`, projected `instance_unknown` and not fatal, the scheduler holding
// no state of B's device before them or after; a client's request naming B is refused
// `instance_unknown`; and a restart of the applied file leaves the summary the removal left.
#[test]
fn b1_3a_10_a_request_that_resolved_the_alias_before_the_removal_is_refused_after_it() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = [(); 3].map(|()| Arc::new(FakeState::default()));
    let bench = start_removal(&root, ids, provider_of(ids, &states, &IN_FILE), 1, |s| s);
    let host = &bench.host;
    pause_released(host, B, 5220);
    let (removed, _, _) = apply(host, REMOVED, None);
    assert_removed(&removed, ids, 1, false);
    let held = |label: &str| {
        assert!(
            !host
                .scheduler_holds_device_for_test(ids[1])
                .expect("the scheduler"),
            "{label}"
        );
    };
    held("after the removal");
    let refused = host
        .resolved_requests_for_test(ids[1])
        .expect("the scheduler's answers");
    assert_eq!(refused.len(), 4, "{refused:?}");
    for refusal in &refused {
        let error = refusal
            .clone()
            .unwrap_or_else(|| panic!("a request was taken: {refused:?}"));
        assert_eq!(error, SchedulerError::DeviceRetired, "{refused:?}");
        assert_instance_unknown(
            &RuntimeHostError::scheduler(HostLocation::ApplyInstanceChange, &error),
            "resolved before",
        );
    }
    held("no state built again");
    let request_ids = IdentifierIssuer::new().expect("identifier issuer");
    let (named, _, _) = ask(
        host,
        RuntimeOperation::queue_lease(
            B,
            request_ids.mint_holder_id().expect("holder"),
            LeaseQueuePolicy::new(LeasePriority::Normal, 2_000).expect("queue policy"),
        ),
    );
    assert_eq!(named.state(), RuntimeReceiptState::Denied, "{named:?}");
    assert_eq!(
        named
            .error_projection()
            .expect("the refusal of B's name")
            .code,
        RuntimeErrorCode::InstanceUnknown
    );
    held("a request naming B");
    assert_restart_leaves(bench.host, &root, ids, &states, 1);
}

/// The package file of game B's one rule, which this Runtime's kernel refuses with a suspend code.
const REFUSED_PACKAGE: &str = "fixture.refused.zip";

/// Game B's root: its bundle and `schedule.json` naming one rule of [`REFUSED_PACKAGE`], into pool
/// B, and the package.
fn place_refused_game_b(packs: &Path) {
    let game = packs.join(GAME_B);
    write_json(
        &game.join("bundle.json"),
        &bundle(GAME_B, SERVER_B, &[REFUSED_PACKAGE]),
    );
    write_json(
        &game.join("schedule.json"),
        &json!({
            "schema_version": "actingcommand.schedule.v1",
            "requires": [],
            "rules": [rule(RULE_B, REFUSED_PACKAGE, 100, Some(POOL_B))],
            "pools": [pool(POOL_B)],
            "activity": profiles("-b", Some(POOL_B)),
            "timeline": [],
            "held": []
        }),
    );
    write_package(&game.join(REFUSED_PACKAGE), &refused_package(100));
}

/// The fake provider of the composer bench's two instances, advertising `advertised`.
fn composer_provider(ids: [InstanceId; 2], advertised: &[&str]) -> FakeProvider {
    FakeProvider::from_entries([
        (
            POLICY_INSTANCE_ALIAS.to_owned(),
            ids[0],
            Arc::new(FakeState::default()),
        ),
        (
            POLICY_INSTANCE_ALIAS_B.to_owned(),
            ids[1],
            Arc::new(FakeState::default()),
        ),
    ])
    .with_inventory(advertised.iter().map(|alias| (*alias).to_owned()))
}

/// The first cycle of `host` on `clock` once its admission after start is let go (`release`), and
/// the admission's end (`finished`).
fn first_check(
    host: &RuntimeHost,
    clock: &ManualRuntimeClock,
    release: &mpsc::Sender<()>,
    finished: &mpsc::Receiver<()>,
) {
    release.send(()).expect("let the admission after start go");
    cycle(host, clock, 0);
    finished
        .recv_timeout(GATE_WAIT)
        .expect("the admission after start ends after the first check");
}

// (11) The coordinator's ruling 78, composer mode: A on game A and B on game B, game B's one rule
// naming a package this Runtime's kernel refuses with a suspend code. Once the first check composed
// both games and the admission after start ended, game B's package is suspended. B paused and
// removed: no instance of the file plays game B any more, so the package and its suspension leave
// with it (a start of the file composes without game B and never admits the package). The summary,
// the suspended packages among it, equals the one a restart of the applied file leaves once its
// first check and its admission after start have ended.
#[test]
fn b1_3a_11_the_suspension_of_a_game_no_instance_plays_any_more_leaves_with_it() {
    let state = TempDir::new().expect("state root");
    let packs = TempDir::new().expect("standard-pack root");
    let (a, b) = (POLICY_INSTANCE_ALIAS, POLICY_INSTANCE_ALIAS_B);
    let ids = [instance_id(), instance_id()];
    place(
        packs.path(),
        GAME_A,
        SERVER_A,
        PACKAGE_1,
        &schedule_a(&[(RULE_1, PACKAGE_1, 100)]),
    );
    place_refused_game_b(packs.path());
    let both = composer_facts(&[(a, GAME_A, SERVER_A), (b, GAME_B, SERVER_B)]);
    let alone = composer_facts(&[(a, GAME_A, SERVER_A)]);
    let clock = Arc::new(ManualRuntimeClock::new(
        POLICY_NOW_UNIX_MS,
        POLICY_NOW_UNIX_MS,
    ));
    let answer: Answer = {
        let (state_root, packs_root) = (state.path().to_owned(), packs.path().to_owned());
        let (clock, alone) = (Arc::clone(&clock), alone.clone());
        Box::new(move || {
            Ok(AppliedConfiguration {
                candidate: ReassembledCandidate {
                    config_sha256: REMOVED.to_owned(),
                    kind: InstanceChangeKind::Remove,
                    instance: Some((b.to_owned(), ids[1])),
                    changed_members: Vec::new(),
                    manifest: composer_manifest(),
                    discovery_bound: BTreeSet::new(),
                },
                host: composer_settings(
                    RuntimeHostConfig::new(&state_root, SALT),
                    &clock,
                    &packs_root,
                    &alone,
                )
                .with_config_selection(selection(REMOVED))
                .with_instance_order(vec![a.to_owned()]),
                added: None,
            })
        })
    };
    let reader = Arc::new(Remover {
        answer: Mutex::new(answer),
        adopted: Mutex::new(Vec::new()),
    });
    let provider = Arc::new(composer_provider(ids, &[a, b]));
    let table = Arc::new(Table {
        provider: Arc::clone(&provider),
        registered: Mutex::new(Vec::new()),
        report: None,
    });
    let offered: Arc<dyn InstanceRegistry> = Arc::clone(&table) as Arc<dyn InstanceRegistry>;
    let provider: Arc<dyn ExecutionBackendProvider> = provider;
    let (hold, release, finished) = PackAdmissionHold::open();
    let host = RuntimeHost::start_with_provider(
        composer_settings(config(&state), &clock, packs.path(), &both)
            .with_config_selection(selection(IN_USE))
            .with_instance_order(vec![a.to_owned(), b.to_owned()])
            .with_instance_reassembler(Arc::clone(&reader) as Arc<dyn InstanceReassembler>)
            .with_pack_admission_hold_for_test(hold),
        move |startup| {
            startup.offer_instance_registry(offered);
            Ok(provider)
        },
    )
    .expect("the composer host");
    first_check(&host, &clock, &release, &finished);
    assert_eq!(
        summary(&host).suspended_packages,
        BTreeSet::from([REFUSED_ID.to_owned()]),
        "game B's package is suspended"
    );

    pause_released(&host, b, 5230);
    let (receipt, outcome, _) = apply(&host, REMOVED, None);
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?} {outcome:?}"
    );
    let removed = summary(&host);
    assert!(!removed.registered.contains_key(b), "{removed:?}");
    assert!(
        removed.suspended_packages.is_empty(),
        "the suspension left with game B: {removed:?}"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");

    let restart_clock = Arc::new(ManualRuntimeClock::new(
        POLICY_NOW_UNIX_MS,
        POLICY_NOW_UNIX_MS,
    ));
    let (hold, release, finished) = PackAdmissionHold::open();
    let restarted = RuntimeHost::start(
        composer_settings(config(&state), &restart_clock, packs.path(), &alone)
            .with_config_selection(selection(REMOVED))
            .with_instance_order(vec![a.to_owned()])
            .with_pack_admission_hold_for_test(hold),
        Arc::new(composer_provider(ids, &[a])),
    )
    .expect("the restart of the applied file");
    first_check(&restarted, &restart_clock, &release, &finished);
    let again = summary(&restarted);
    assert!(restarted.fatal_error().expect("runtime health").is_none());
    restarted.close().expect("close the restarted host");
    assert!(again.suspended_packages.is_empty(), "{again:?}");
    assert_eq!(
        rootless(again.without_pause_revisions()),
        rootless(removed.without_pause_revisions())
    );
}
