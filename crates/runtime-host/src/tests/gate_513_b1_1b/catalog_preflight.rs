// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #515 CATALOG-PREFLIGHT (the coordinator's work order of 12-17, item 1): the dry run of
// `ApplyInstanceChange` of an instance added composes the scheduler workbench's rules with that
// instance bound beside the instances bound now, before anything is written, and refuses a
// composition refused as a whole. Composer mode on `gate_rl1b`'s fixtures: instance A on game A
// from the start, one generation active after the first cycle (the host's own evaluation on a
// manual clock, no sleep); a scripted reader answers every dry run with the candidate that adds
// instance C to game A, its game and server as the candidate's policy facts give them. The size is
// made with pools: with N instances bound to game A the composed catalog holds N x (1 + extra)
// pools, against the catalog's bound of 1 024 (`limit_exceeded` at `/pools`, naming no game). Item
// 5: check-config's preview of the start's catalog plan reads the state root's active generation,
// and refuses one past its bound (the length of one document's file).

use super::super::gate_369_s6c::head;
use super::super::gate_rl1b::{causes, limit_exceeded_at_pools, schedule_a_crowded};
use super::*;

/// Instance A, on game A from the start, and instance C, which the candidate adds to game A.
const FIRST: &str = POLICY_INSTANCE_ALIAS;
const ADDED: &str = POLICY_INSTANCE_ALIAS_B;
/// The candidate's name and hash every dry run names.
const PART: &str = "actingd.config.json.new-515.part";
const CANDIDATE: &str = "sha256:5151515151515151515151515151515151515151515151515151515151515151";

/// A reader of the configuration that answers every dry run with the candidate it holds; it
/// applies nothing.
struct CandidateReader {
    candidate: Mutex<ReassembledCandidate>,
}

impl InstanceReassembler for CandidateReader {
    fn reassemble_candidate(
        &self,
        _part: &str,
        _config_sha256: &str,
    ) -> Result<ReassembledCandidate, InstanceChangeRefusal> {
        Ok(self.candidate.lock().expect("the candidate").clone())
    }
}

/// One cycle of the host's own evaluation `step` check intervals after the fixture's instant, on
/// the wall clock and the monotonic clock alike, so the workbench's check at its start is due.
fn run_cycle(host: &RuntimeHost, clock: &ManualRuntimeClock, step: u64) {
    let at = POLICY_NOW_UNIX_MS + step * SHORT_INTERVAL_MS;
    clock.set_unix_ms(at);
    clock.set_monotonic_ms(at);
    let sample_capacity = host.capacity_sampler_for_test().expect("capacity owner");
    sample_capacity().expect("capacity sample");
    host.evaluate_policy_cycle(PolicyTrigger::Recovery)
        .unwrap_or_else(|error| panic!("cycle {step}: {error}"));
}

/// The dry run of the candidate: its receipt and its refusal, with the ledger's head and the
/// instance state summary unchanged by it.
fn dry_run(host: &RuntimeHost) -> (RuntimeReceipt, Option<Outcome>) {
    let before = host
        .instance_state_summary_for_test()
        .expect("the summary before");
    let head_before = head(host);
    let (receipt, outcome, _) = ask(
        host,
        RuntimeOperation::ApplyInstanceChange {
            config_sha256: CANDIDATE.to_owned(),
            part: Some(PART.to_owned()),
            dry_run: true,
            with_paused_tasks: false,
            with_device: false,
            expected_binding: None,
            expected_group_binding: None,
        },
    );
    assert_eq!(head(host), head_before, "nothing is recorded: {receipt:?}");
    assert_eq!(
        host.instance_state_summary_for_test()
            .expect("the summary after"),
        before,
        "nothing changes"
    );
    (receipt, outcome)
}

/// (1) Game A's `schedule.json` holds 512 more pools: A alone composes (513 pools), one generation
/// active. The dry run of the file that adds C to game A composes A and C, 1 026 pools, two past the
/// bound: it is Denied `instance_change_refused` (`candidate_invalid`, naming C), caused by the
/// refusal as a whole, `policy_catalog_compile_failed` naming no game (`count` 2, the instances
/// composed) caused by `limit_exceeded` with `count` 1 026 and `limit_count` 1 024. Nothing is
/// recorded and nothing changes: C is not registered and holds no pause, and the active generation
/// is the one before. The file then holds 511 more pools, so A and C compose 1 024 pools, the bound
/// itself: the dry run of the same candidate is answered completed (no terminal, the change of C
/// added), and still nothing is recorded or changed.
#[test]
fn catalog_preflight_1_a_dry_run_whose_instance_the_workbench_could_not_compose_is_refused() {
    let state = TempDir::new().expect("state root");
    let packs = TempDir::new().expect("standard-pack root");
    place(
        packs.path(),
        GAME_A,
        SERVER_A,
        PACKAGE_1,
        &schedule_a_crowded(512),
    );
    let clock = Arc::new(ManualRuntimeClock::new(
        POLICY_NOW_UNIX_MS,
        POLICY_NOW_UNIX_MS,
    ));
    let added = instance_id();
    let reader = Arc::new(CandidateReader {
        candidate: Mutex::new(ReassembledCandidate {
            config_sha256: CANDIDATE.to_owned(),
            kind: InstanceChangeKind::Add,
            instance: Some((ADDED.to_owned(), added)),
            changed_members: Vec::new(),
            manifest: composer_manifest(),
            discovery_bound: BTreeSet::new(),
            added_binding: Some((GAME_A.to_owned(), SERVER_A.to_owned())),
        }),
    });
    let host = RuntimeHost::start(
        composer_settings(
            config(&state),
            &clock,
            packs.path(),
            &composer_facts(&[(FIRST, GAME_A, SERVER_A)]),
        )
        .with_config_selection(selection(IN_USE))
        .with_instance_order(vec![FIRST.to_owned()])
        .with_instance_reassembler(reader as Arc<dyn InstanceReassembler>),
        Arc::new(FakeProvider::from_entries([(
            FIRST.to_owned(),
            instance_id(),
            Arc::new(FakeState::default()),
        )])),
    )
    .expect("the composer host");
    run_cycle(&host, &clock, 0);
    let good = host
        .active_policy_catalog()
        .expect("the active catalog")
        .expect("a composed generation");

    // One past the bound with C: refused, nothing written.
    let (receipt, outcome) = dry_run(&host);
    assert_eq!(receipt.state(), RuntimeReceiptState::Denied, "{outcome:?}");
    let outcome = outcome.expect("the refusal's outcome");
    assert_eq!(
        outcome.code().as_str(),
        HostCode::InstanceChangeRefused.as_str(),
        "{outcome:?}"
    );
    assert_eq!(
        outcome.value("instance_change_problem"),
        Some(&json!(InstanceChangeProblem::CandidateInvalid.as_str())),
        "{outcome:?}"
    );
    assert_eq!(outcome.value("alias"), Some(&json!(ADDED)), "{outcome:?}");
    let refused = outcome
        .causes()
        .iter()
        .map(|link| link.outcome())
        .find(|cause| cause.code().as_str() == "policy_catalog_compile_failed")
        .unwrap_or_else(|| panic!("the refusal as a whole: {outcome:?}"));
    assert_eq!(refused.value("game"), None, "{refused:?}");
    assert_eq!(refused.value("count"), Some(&json!(2)), "{refused:?}");
    assert_eq!(
        causes(refused),
        [limit_exceeded_at_pools(1026)],
        "{refused:?}"
    );
    let summary = host.instance_state_summary_for_test().expect("the summary");
    assert!(!summary.registered.contains_key(ADDED), "{summary:?}");
    assert!(!summary.instance_pauses.contains_key(ADDED), "{summary:?}");
    assert_eq!(
        host.active_policy_catalog().expect("the active catalog"),
        Some(good.clone()),
        "no new generation"
    );

    // The bound itself with C: answered, nothing written.
    write_json(
        &packs.path().join(GAME_A).join("schedule.json"),
        &schedule_a_crowded(511),
    );
    let (receipt, outcome) = dry_run(&host);
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{outcome:?}"
    );
    assert!(receipt.terminal().is_none(), "{receipt:?}");
    assert_eq!(
        receipt.result(),
        Some(&RuntimeResult::InstanceChangeApplied {
            change: actingcommand_contract::InstanceChange {
                dry_run: true,
                config_sha256: CANDIDATE.to_owned(),
                kind: InstanceChangeKind::Add,
                instance_alias: Some(ADDED.to_owned()),
                instance_id: Some(added),
                changed_members: Vec::new(),
                paused_tasks: Vec::new(),
                device: None,
            },
        })
    );
    assert_eq!(
        host.active_policy_catalog().expect("the active catalog"),
        Some(good),
        "no new generation"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the composer host");
}

/// (2) Item 5, the rollback gate's part 4: a build's check-config previews the start's catalog plan
/// from the state root and so reads its active generation. A composed generation active and the
/// host closed: the preview reads it as written. One document of it then past the bound of a
/// composed generation's document (one byte more than the catalog's bound, a file's length alone):
/// the preview refuses `catalog_file_too_large`, the refusal with which check-config refuses at
/// its stage `policy_state`, so a target build whose bound the active generation passes fails the
/// gate's check-config part.
#[test]
fn catalog_preflight_2_a_preview_refuses_an_active_generation_past_its_bound() {
    let state = TempDir::new().expect("state root");
    let packs = TempDir::new().expect("standard-pack root");
    place(
        packs.path(),
        GAME_A,
        SERVER_A,
        PACKAGE_1,
        &schedule_a(&[(RULE_1, PACKAGE_1, 100)]),
    );
    let clock = Arc::new(ManualRuntimeClock::new(
        POLICY_NOW_UNIX_MS,
        POLICY_NOW_UNIX_MS,
    ));
    let host = RuntimeHost::start(
        composer_settings(
            config(&state),
            &clock,
            packs.path(),
            &composer_facts(&[(FIRST, GAME_A, SERVER_A)]),
        )
        .with_config_selection(selection(IN_USE))
        .with_instance_order(vec![FIRST.to_owned()]),
        Arc::new(FakeProvider::from_entries([(
            FIRST.to_owned(),
            instance_id(),
            Arc::new(FakeState::default()),
        )])),
    )
    .expect("the composer host");
    run_cycle(&host, &clock, 0);
    let good = host
        .active_policy_catalog()
        .expect("the active catalog")
        .expect("a composed generation");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the composer host");

    let preview = || {
        crate::preview_policy_catalog_transition(&crate::CatalogPreviewRequest {
            state_root: state.path(),
            catalog: None,
            transition: None,
            approval_ids: &[],
        })
    };
    let read = preview().expect("the preview of the generation as written");
    assert_eq!(
        read.active().map(CatalogGeneration::catalog_hash),
        Some(good.catalog_hash())
    );

    let hex = good
        .catalog_hash()
        .strip_prefix("sha256:")
        .expect("a catalog hash");
    let tasks = actingcommand_contract::CATALOG_STORE_PATH
        .iter()
        .fold(state.path().to_path_buf(), |path, part| path.join(part))
        .join(actingcommand_contract::CATALOG_GENERATIONS_DIRECTORY)
        .join(hex)
        .join("tasks.json");
    let past = u64::try_from(actingcommand_policy::MAX_CATALOG_BYTES).expect("the bound") + 1;
    std::fs::OpenOptions::new()
        .write(true)
        .open(&tasks)
        .expect("the generation's task document")
        .set_len(past)
        .expect("the document past the bound");
    let error = preview().expect_err("an active generation past the bound is refused");
    assert_eq!(
        error.code(),
        HostCode::CatalogFileTooLarge.as_str(),
        "{error:?}"
    );
}
