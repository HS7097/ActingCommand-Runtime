// SPDX-License-Identifier: AGPL-3.0-only

//! `ledger-maintenance reclaim-swap`, `reclaim-undo` and `reclaim-restore` (Workflow #285 R5;
//! `contracts/ledger-maintenance.md`, "Putting the new database in its place", "Putting the old one
//! back", "Writing reclaimed records back"), through `RuntimeHost` on roots real Runtimes wrote. What is
//! judged record by record, and how records are written back, is the ledger's `gate_285_r5`.
//! - r5_h1: a database that passed takes the old one's place, which lies whole in its folder, and no
//!   other file of the root changes; a Runtime starts on it, writes and closes, and it verifies whole.
//!   Asked again, before and after that, the swap moves nothing and says so.
//! - r5_h2: cut between its two moves it leaves a root without a database, on which no Runtime starts and
//!   none makes one; the same request goes on from there, and the undo takes it back from there, after
//!   which it can be swapped as at first.
//! - r5_h3: each thing asked before a file is moved refuses what is there for it, with its word, and no
//!   file is moved; as it was, the database passes.
//! - r5_h4: an old database with something in its log is refused; with `merge_wal` the log is copied into
//!   the file, once: a run that was stopped after it goes on without another copy, and what was in the
//!   log alone is in the old database. One that was cut while it was copied is copied again by the same
//!   request, and by no other.
//! - r5_h5: after a start and a close on the new database the old one is put back, byte for byte, and a
//!   Runtime starts on it, whose owner journal has epochs it knows nothing of. An undo that is cut goes on
//!   too, and says what went by type. The new one is none to swap in any more.
//! - r5_h6: with facts published since, the undo is refused and lists them, as many as asked for.
//! - r5_h7: the records that went are written back from the old database into the new one in its place,
//!   which then verifies whole; stopped it says so, a broken row is written anew by the plan, and a request
//!   that is wrong is refused with its member.
//! - r5_h8: files that lie as no step leaves them, a root marked as a copy, folders within each other and a
//!   running Runtime are refused.
//! - r5_h9: how a comparison came out is told before the check of the structure is through, and who stops
//!   it then is told what was found; a root a Runtime ran on since is refused before anything is compared.
//! - r5_h10: with everything and one instance paused, a changed setting and the capped episodes on the
//!   root, a start and a close on the new database record each of them again, and the undo still is made:
//!   they say what the old one has.
//! - r5_h11: with the pause lifted, or the setting changed, in between, the undo is refused and lists that
//!   one fact.
//! - r5_h12: on a root with a catalog, everything paused, a task told of as held and a book of resources in
//!   use, a start on the new database ends both and an evaluation tells of the slot the pause holds back.
//!   The undo still is made, and the same start and evaluation on the old database write the same again:
//!   the same signals by their ids, and the same book.
//! - r5_h13: a book a run booked on, a slot something else than a pause held back and one that was refused
//!   keep the new database, each listed by its key or its id.

use super::super::super::gate_372k2::{SLOT_TASK, at, slot_sources, slot_task};
use super::*;
use crate::codes::{HeldState, HostCode};
use crate::policy_host::clock_slot::{
    DEFERRED_SIGNAL_PREFIX, SlotRecord, SlotValues, clock_slot_signal,
};
use crate::policy_host::held::{ENDED_SIGNAL_PREFIX, HELD_SIGNAL_PREFIX, HeldRow, held_signal};
use crate::{
    LEDGER_RECLAIM_BUILD_SCHEMA, LedgerReclaimPlaceReceipt, LedgerReclaimRestoreReceipt,
    LedgerReclaimRestoreRequest, LedgerReclaimSwapRequest, LedgerReclaimUndoRequest,
};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    ConfigSettingChange, ResourceBook, ResourceBookEndReason, ResourceBookRow, ResourceBookState,
    RuntimeFactRecord, RuntimeFactScope, SchedulingPauseMode, SchedulingPauseReason,
    SchedulingPauseScope,
};
use actingcommand_policy::PolicyCode;
use actingcommand_runtime_config::frame_retention::EVIDENCE_MAX_AGE_DAYS;
use actingcommand_runtime_database::merge_log;
use std::time::SystemTime;

const SWAP_SCHEMA: &str = "actingcommand.ledger-reclaim-swap-request.v1";
const UNDO_SCHEMA: &str = "actingcommand.ledger-reclaim-undo-request.v1";
const RESTORE_SCHEMA: &str = "actingcommand.ledger-reclaim-restore-request.v1";
/// A root before a swap, cut between its two moves, and after it: whether the state root, the folder of
/// the new database and the one of the old have a database file.
const BEFORE: [bool; 3] = [true, true, false];
const BETWEEN: [bool; 3] = [false, true, true];
const AFTER: [bool; 3] = [true, false, true];
/// A key the book of resources books on.
const BOOKED: &str = "resource.neutral_a";

type Placed = Result<LedgerReclaimPlaceReceipt, LedgerMaintenanceFailure>;
type Restored = Result<LedgerReclaimRestoreReceipt, LedgerMaintenanceFailure>;
type Look = Box<dyn FnMut(LedgerReclaimProgress) -> bool + Send>;

/// A request file of `members` with `schema`, and the folder it is in.
fn request_file(schema: &str, members: &serde_json::Value) -> (TempDir, PathBuf) {
    let desk = TempDir::new().expect("a folder for the request");
    let mut file = serde_json::json!({ "schema": schema });
    for (name, value) in members.as_object().expect("the request's members") {
        file[name] = value.clone();
    }
    let path = desk.path().join("request.json");
    fs::write(&path, file.to_string()).expect("write the request");
    (desk, path)
}

/// The code of a refusal, and the check that was not passed.
fn failed(refusal: &LedgerMaintenanceFailure) -> (String, Option<String>) {
    let name = refusal
        .outcome()
        .value("name")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned);
    (shape(refusal).0, name)
}

fn not_put(name: &str) -> (String, Option<String>) {
    (
        "ledger_reclaim_place_refused".to_owned(),
        Some(name.to_owned()),
    )
}

/// A stopped root, a database made from it that passed, and the folder the old one is to go to.
struct Stage {
    instance: InstanceId,
    root: TempDir,
    /// The plan's files.
    plan: TempDir,
    new: TempDir,
    retired: TempDir,
}

impl Stage {
    fn new() -> Self {
        let instance = instance_id();
        Self::of(root_of_five_starts_with(instance), instance)
    }

    /// The same of a root on which a person paused everything and one instance and changed a setting, and
    /// which has a record of capped episodes: a start finds each of them and records it again.
    fn held() -> Self {
        let instance = instance_id();
        let root = root_of_five_starts_with(instance);
        let host = started_with_a_setting(&root, instance);
        let mut client = TestClient::connect(&host);
        client.set_receipt_read_timeout();
        let of_one = SchedulingPauseScope::Instance {
            instance_alias: "node.a".to_owned(),
        };
        for scope in [SchedulingPauseScope::Global, of_one] {
            carried_out(&mut client, pause_of(scope));
        }
        carried_out(&mut client, set_to(30));
        drop(client);
        // Of a start that is long gone, which the next one says and drops.
        host.record_runtime_fact_for_test(RuntimeFactRecord {
            scope: RuntimeFactScope::Runtime,
            key: "host.capped_episodes".to_owned(),
            value: ContractFactValue::RecordList(vec![BTreeMap::from([(
                "start_anchor".to_owned(),
                FactScalar::Integer(1),
            )])]),
            observed_at_unix_ms: 1_000,
            source: OriginModule::Runtime,
            ttl_ms: None,
        })
        .expect("a record of capped episodes");
        host.close().expect("the Runtime closes");
        Self::of(root, instance)
    }

    /// The same of a root with a catalog, whose one task is due at 10:00, on which the last of five
    /// Runtimes was told to pause everything and left what the next start ends: a task told of as held, and
    /// a book of resources a run booked on. Each of them has a later time than the one before it.
    fn scheduled() -> Self {
        let instance = instance_id();
        let root = TempDir::new().expect("tempdir");
        let (host, _) = with_a_catalog(&root, instance, at(0, 6, 0));
        host.activate_policy_catalog(&slot_sources(1, &[slot_task(&[600], 1)], None))
            .expect("a catalog");
        for observation in 1..=4 {
            published(&host, observation);
        }
        host.close().expect("close the first Runtime");
        for minute in 1..=3 {
            let (host, _) = with_a_catalog(&root, instance, at(0, 6, minute));
            host.close().expect("close a Runtime between");
        }
        let (host, _) = with_a_catalog(&root, instance, at(0, 6, 30));
        assert!(
            host.append_runtime_fact_snapshot_for_test()
                .expect("seal the facts"),
            "the start's own facts are sealed"
        );
        let why = Outcome::new(PolicyCode::TriggerUnknown);
        let held = HeldRow {
            task_id: SLOT_TASK,
            alias: POLICY_INSTANCE_ALIAS,
            why: &why,
            gate_code: PolicyCode::TriggerUnknown.code(),
            state: HeldState::Undecidable,
            since_unix_ms: at(0, 6, 0),
            after_ms: 1_800_000,
        };
        host.record_policy_planning_signal(held_signal(&held, at(0, 6, 30)))
            .expect("the task is told of as held");
        booked(&host, 1);
        let mut client = TestClient::connect(&host);
        client.set_receipt_read_timeout();
        carried_out(&mut client, pause_of(SchedulingPauseScope::Global));
        drop(client);
        host.close().expect("close the last Runtime");
        Self::of(root, instance)
    }

    /// What a Runtime of such a root leaves that starts at `started_at` and evaluates once, at
    /// `evaluated_at`: the ids of every planning signal in its ledger, and the instance's book.
    fn evaluated(&self, started_at: u64, evaluated_at: u64) -> (BTreeSet<String>, ResourceBook) {
        let (host, clock) = with_a_catalog(&self.root, self.instance, started_at);
        clock.set_unix_ms(evaluated_at);
        let sample_capacity = host.capacity_sampler_for_test().expect("capacity owner");
        sample_capacity().expect("capacity sample");
        let mut facts = policy_facts();
        facts.outcomes.clear();
        let time = EvaluationTime {
            unix_ms: evaluated_at,
            monotonic_ms: evaluated_at,
        };
        let cycle = host
            .evaluate_policy_cycle_with_test_inputs(
                &facts,
                &policy_resources(),
                time,
                7,
                PolicyTrigger::Recovery,
            )
            .expect("an evaluation under the pause");
        assert!(
            cycle.evaluation.is_some() && cycle.pending_dispatch_intents.is_empty(),
            "it evaluated, and the pause holds the task back"
        );
        let signals = host
            .query_persisted_events_for_test(EventQuery {
                event_type: Some(EventType::PolicyPlanningSignalObserved),
                ..EventQuery::default()
            })
            .expect("the planning signals")
            .iter()
            .filter_map(|event| match event.payload() {
                EventPayload::Policy(PolicyPayload::PlanningSignalObserved(signal)) => {
                    Some(signal.signal_id().to_owned())
                }
                _ => None,
            })
            .collect();
        let book = host
            .resource_book_for_test(POLICY_INSTANCE_ALIAS)
            .expect("the stored book")
            .expect("the instance has one")
            .expect("one that reads");
        host.close().expect("the Runtime closes");
        (signals, book)
    }

    fn of(root: TempDir, instance: InstanceId) -> Self {
        let new = TempDir::new().expect("an empty folder");
        let (plan, members) = planned(&root, new.path());
        build(&root, &members).expect("a new database");
        Self {
            instance,
            root,
            plan,
            new,
            retired: TempDir::new().expect("a folder for the old database"),
        }
    }

    /// The members both requests have.
    fn members(&self) -> serde_json::Value {
        serde_json::json!({
            "new_dir": self.new.path(),
            "retired_dir": self.retired.path(),
        })
    }

    fn with(&self, name: &str, value: serde_json::Value) -> serde_json::Value {
        let mut members = self.members();
        members[name] = value;
        members
    }

    fn swap(&self) -> Placed {
        self.swap_by(&self.members(), |_| false)
    }

    fn swap_by(
        &self,
        members: &serde_json::Value,
        look: impl FnMut(LedgerReclaimProgress) -> bool + Send + 'static,
    ) -> Placed {
        let (_desk, path) = request_file(SWAP_SCHEMA, members);
        let request = LedgerReclaimSwapRequest::read(&path)?;
        RuntimeHost::ledger_reclaim_swap(config(&self.root), &request, look)
    }

    fn undo(&self) -> Placed {
        self.undo_by(&self.members(), |_| false)
    }

    fn undo_by(
        &self,
        members: &serde_json::Value,
        look: impl FnMut(LedgerReclaimProgress) -> bool + Send + 'static,
    ) -> Placed {
        let (_desk, path) = request_file(UNDO_SCHEMA, members);
        let request = LedgerReclaimUndoRequest::read(&path)?;
        RuntimeHost::ledger_reclaim_undo(config(&self.root), &request, look)
    }

    fn restore(&self, members: &serde_json::Value) -> Restored {
        self.restore_looked_at(members, |_| false)
    }

    fn restore_looked_at(
        &self,
        members: &serde_json::Value,
        look: impl FnMut(LedgerReclaimProgress) -> bool + Send + 'static,
    ) -> Restored {
        let (_desk, path) = request_file(RESTORE_SCHEMA, members);
        let request = LedgerReclaimRestoreRequest::read(&path)?;
        RuntimeHost::ledger_reclaim_restore(config(&self.root), &request, look)
    }

    /// The record of the new database, from the file itself, for its database may be elsewhere by now.
    fn record(&self) -> LedgerReclaimBuildRecord {
        let path = self.new.path().join(LEDGER_RECLAIM_BUILD_FILE);
        let file: serde_json::Value =
            serde_json::from_slice(&fs::read(path).expect("build.json")).expect("it is JSON");
        serde_json::from_value(file["build"].clone()).expect("the record")
    }

    /// Writes `build.json` anew to say `record`, under its digest.
    fn say(&self, record: &LedgerReclaimBuildRecord) {
        let compact = serde_json::to_vec(record).expect("the record alone");
        let file = serde_json::json!({
            "schema": LEDGER_RECLAIM_BUILD_SCHEMA,
            "qualified": true,
            "build_sha256": digest(&compact),
            "build": record,
        });
        fs::write(
            self.new.path().join(LEDGER_RECLAIM_BUILD_FILE),
            file.to_string(),
        )
        .expect("another build.json");
    }

    /// The old database's own folder.
    fn retired(&self) -> PathBuf {
        let built_at = self.record().built_at_unix_ms;
        self.retired.path().join(built_at.to_string())
    }

    /// Which of the three places has a database file.
    fn databases(&self) -> [bool; 3] {
        [
            self.root.path().to_path_buf(),
            self.new.path().to_path_buf(),
            self.retired(),
        ]
        .map(|folder| folder.join(DATABASE_FILE).is_file())
    }

    /// A look that makes the last move fail: a folder comes to have the database's name in the root.
    fn cut(&self) -> Look {
        let place = self.root.path().join(DATABASE_FILE);
        Box::new(move |progress: LedgerReclaimProgress| {
            if progress.pass == LedgerReclaimPass::Move && progress.sequence == 2 && !place.exists()
            {
                fs::create_dir(&place).expect("a folder of that name");
            }
            false
        })
    }

    /// The folder that was in the way is gone.
    fn clear(&self) {
        fs::remove_dir(self.root.path().join(DATABASE_FILE)).expect("nothing is in it");
    }

    /// A Runtime starts on the root, writes and closes.
    fn ran(&self) {
        started(&self.root, self.instance)
            .close()
            .expect("a Runtime starts on it, writes and closes");
    }

    /// Every record of the ledger reads and is chained.
    fn verifies(&self) {
        RuntimeHost::maintain_ledger(
            config(&self.root),
            crate::LedgerMaintenanceRequest {
                operation: crate::LedgerMaintenanceOperation::Verify,
                backup: None,
                target: None,
                artifact_root: None,
                limits: Default::default(),
                frame_query: false,
                full: true,
            },
        )
        .expect("every record verifies");
    }
}

fn database(folder: &Path) -> Vec<u8> {
    fs::read(folder.join(DATABASE_FILE)).expect("a database file")
}

/// The files of `root` but its database and its owner journal.
fn others(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut others = files(root);
    others.remove(Path::new(OWNER_JOURNAL));
    others.remove(Path::new(DATABASE_FILE));
    others
}

/// A fact of the fixture's server, newer than those `root_of_five_starts` published.
fn published(host: &RuntimeHost, observation: u64) {
    let scope = FactScope::Server {
        server_id: "fixture-server".to_owned(),
    };
    let named = ("env.reclaim_fixture", "detector.fixture");
    published_as(host, scope, named, observation);
}

/// A fact `key` from the source `detector`.
fn published_as(
    host: &RuntimeHost,
    scope: FactScope,
    (key, detector): (&str, &str),
    observation: u64,
) {
    host.publish_fact(FactRecord {
        scope,
        key: key.to_owned(),
        content: FactContent::Inline {
            value: ContractFactValue::Boolean(true),
        },
        observed_at_unix_ms: 1_000 * observation,
        expires_at_unix_ms: None,
        ttl_policy: None,
        confidence_milli: 1_000,
        source_detector: detector.to_owned(),
        source_snapshot_id: format!("snapshot:reclaim-{observation}"),
        schema_version: "fact.v1".to_owned(),
        resource_bundle_hash: "a".repeat(64),
        invalidate_on: Vec::new(),
    })
    .expect("publish a fact");
}

/// A Runtime on `root` as `started` starts one, with a setting an instruction may change.
fn started_with_a_setting(root: &TempDir, instance: InstanceId) -> RuntimeHost {
    let mut parameters = vec![ConfigParameter {
        key: EVIDENCE_MAX_AGE_DAYS.to_owned(),
        value: FactScalar::Integer(15),
        source: ConfigParameterSource::Default,
        settable: false,
    }];
    actingcommand_runtime_config::annotate_settable(&mut parameters)
        .expect("the key is in the key table");
    RuntimeHost::start(
        config(root).with_config_manifest(RuntimeConfigManifest {
            subsystems: Vec::new(),
            parameters,
        }),
        Arc::new(FakeProvider::one(
            "node.a",
            instance,
            Arc::new(FakeState::default()),
        )),
    )
    .expect("runtime host")
}

/// A Runtime on `root` with the instance the fixture catalog is about, whose clock stands at `unix_ms`.
fn with_a_catalog(
    root: &TempDir,
    instance: InstanceId,
    unix_ms: u64,
) -> (RuntimeHost, Arc<ManualRuntimeClock>) {
    let clock = Arc::new(ManualRuntimeClock::new(unix_ms, 0));
    let mut facts = policy_facts();
    facts.outcomes.clear();
    let host = RuntimeHost::start(
        config(root)
            .with_policy_inputs(PolicyInputSnapshot::new(facts, policy_resources()))
            .with_runtime_clock(clock.clone()),
        Arc::new(FakeProvider::one(
            POLICY_INSTANCE_ALIAS,
            instance,
            Arc::new(FakeState::default()),
        )),
    )
    .expect("runtime host");
    (host, clock)
}

/// Writes the instance's book as the run `run` leaves it, which booked on one key: it is in force.
fn booked(host: &RuntimeHost, run: u32) {
    let run = format!("run-{run}");
    let row = ResourceBookRow {
        state: ResourceBookState::InForce,
        base_event: "event-a".to_owned(),
        base_value: 100,
        base_observed_at_unix_ms: at(0, 5, 0),
        regenerated: 0,
        gains: 0,
        losses: 30,
        value: 70,
        runs: 1,
        first_run: Some(run.clone()),
        last_run: Some(run.clone()),
        as_of_unix_ms: at(0, 6, 30),
        end: None,
    };
    host.write_resource_book_rows_for_test(
        POLICY_INSTANCE_ALIAS,
        &run,
        vec![(BOOKED.to_owned(), row)],
    )
    .expect("a run books");
}

/// The instruction that pauses `scope` until somebody lifts it.
fn pause_of(scope: SchedulingPauseScope) -> RuntimeOperation {
    RuntimeOperation::PauseScheduling {
        scope,
        pause_reason: SchedulingPauseReason::new("gate_check").expect("a pause reason"),
        drain_timeout_ms: 1_000,
        pause_mode: SchedulingPauseMode::Stand,
        expires_at_unix_ms: None,
    }
}

/// The instruction that sets that setting to `days`.
fn set_to(days: i64) -> RuntimeOperation {
    RuntimeOperation::ConfigureSettings {
        changes: vec![ConfigSettingChange {
            key: EVIDENCE_MAX_AGE_DAYS.to_owned(),
            value: Some(days.into()),
        }],
        expected_version: None,
    }
}

/// Asks for `operation` and has it.
fn carried_out(client: &mut TestClient, operation: RuntimeOperation) {
    let request = client.request(operation);
    let receipt = client.send(&request);
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
}

#[test]
fn r5_h1_a_database_that_passed_takes_the_place_and_a_runtime_goes_on_in_it() {
    let stage = Stage::new();
    let (old, new) = (database(stage.root.path()), database(stage.new.path()));
    let untouched = others(stage.root.path());
    let receipt = stage.swap().expect("it passed");
    assert_eq!(receipt.status, "reclaim-swap-sqlite");
    assert!(receipt.activated && !receipt.merged_wal, "{receipt:?}");
    assert_eq!(receipt.records_since, None);
    let record = stage.record();
    assert_eq!(
        (&receipt.plan_sha256, receipt.head_sequence),
        (&record.plan_sha256, record.head_sequence)
    );
    assert_eq!(receipt.retired, record.built_at_unix_ms.to_string());

    assert_eq!(stage.databases(), AFTER);
    assert!(
        database(&stage.retired()) == old,
        "a byte of the old database changed"
    );
    assert!(
        database(stage.root.path()) == new,
        "it is not the one that passed"
    );
    assert!(
        others(stage.root.path()) == untouched,
        "another file of the root changed or appeared"
    );
    assert_eq!(
        fs::metadata(log(stage.root.path())).map_or(0, |log| log.len()),
        0,
        "no log of another database lies beside it"
    );

    // Asked again it moves nothing, and neither after a Runtime wrote to it.
    let again = stage.swap().expect("it is there");
    assert!(!again.activated);
    assert_eq!(again.head_sequence, receipt.head_sequence);
    stage.ran();
    stage.verifies();
    let later = stage.swap().expect("it is there still");
    assert!(!later.activated && later.head_sequence > receipt.head_sequence);
    assert_eq!(stage.databases(), AFTER);
    assert!(database(&stage.retired()) == old);
}

#[test]
fn r5_h2_a_swap_cut_between_its_two_moves_goes_on_or_is_taken_back() {
    let stage = Stage::new();
    let (old, new) = (database(stage.root.path()), database(stage.new.path()));
    let cut = || {
        let refusal = stage
            .swap_by(&stage.members(), stage.cut())
            .expect_err("the last move cannot be made");
        assert!(
            refusal.to_string().contains("the same request goes on"),
            "the developer line says what to do: {refusal}"
        );
        stage.clear();
        assert_eq!(stage.databases(), BETWEEN);
        assert!(database(&stage.retired()) == old && database(stage.new.path()) == new);
    };
    cut();
    // No Runtime starts on a root without its database, and none makes an empty one.
    let start = RuntimeHost::start(
        config(&stage.root),
        Arc::new(FakeProvider::one(
            "node.a",
            stage.instance,
            Arc::new(FakeState::default()),
        )),
    );
    start.err().expect("the root has lost its database");
    assert_eq!(stage.databases(), BETWEEN);

    // Taken back from there, and from there on again.
    let undone = stage.undo().expect("nothing was written to either");
    assert_eq!(
        (undone.activated, undone.records_since, undone.head_sequence),
        (true, Some(0), stage.record().head_sequence)
    );
    assert_eq!(stage.databases(), BEFORE);
    assert!(database(stage.root.path()) == old);
    cut();
    let receipt = stage.swap().expect("the same request goes on");
    assert!(receipt.activated);
    assert_eq!(stage.databases(), AFTER);
    assert!(database(stage.root.path()) == new && database(&stage.retired()) == old);
    stage.ran();
}

#[test]
fn r5_h3_what_is_asked_before_a_file_is_moved_refuses_what_it_is_there_for() {
    let stage = Stage::new();
    let (old, new) = (database(stage.root.path()), database(stage.new.path()));
    let refuses = |expected: (String, Option<String>), what: &str| {
        let refusal = stage.swap().expect_err("it is none to put in place");
        assert_eq!(failed(&refusal), expected, "{what}: {refusal}");
        assert_eq!(stage.databases(), BEFORE, "{what}");
        assert!(empty(stage.retired.path()), "{what}");
    };

    // Only a whole build.json says that a database may be used: a written.json does not, nor one that is
    // not as it was written.
    let path = stage.new.path().join(LEDGER_RECLAIM_BUILD_FILE);
    let whole = fs::read_to_string(&path).expect("build.json");
    assert!(stage.new.path().join(LEDGER_RECLAIM_WRITTEN_FILE).is_file());
    for changed in [
        None,
        Some(whole.replacen("\"spared_records\": 0", "\"spared_records\": 1", 1)),
        Some(whole.replacen("\"qualified\": true", "\"qualified\": false", 1)),
    ] {
        match &changed {
            Some(changed) => fs::write(&path, changed).expect("change it"),
            None => fs::remove_file(&path).expect("there is none"),
        }
        let refusal = stage.swap().expect_err("nothing says that it passed");
        assert_eq!(refused(&refusal), arguments("/new_dir"), "{refusal}");
        fs::write(&path, &whole).expect("as it was");
        assert_eq!(stage.databases(), BEFORE);
    }

    // What the record itself says, each time of a whole one.
    let record = stage.record();
    let but = |change: &dyn Fn(&mut LedgerReclaimBuildRecord)| {
        let mut changed = record.clone();
        change(&mut changed);
        changed
    };
    for check in record.checks.clone() {
        stage.say(&but(&|record| record.checks.retain(|one| *one != check)));
        refuses(not_put("checks"), check.as_str());
    }
    for (name, changed) in [
        ("source", but(&|r| r.source.root = LedgerReclaimRoot::Copy)),
        ("source", but(&|r| r.source.database_bytes += 1)),
        (
            "source",
            but(&|r| r.source.log.sha256 = digest(b"another log")),
        ),
        ("told", but(&|r| r.plan_sha256 = digest(b"another plan"))),
        ("told", but(&|r| r.rule_version += 1)),
        ("told", but(&|r| r.head_sequence += 1)),
        ("told", but(&|r| r.removed.records += 1)),
        (
            "file",
            but(&|r| r.database.sha256 = digest(b"another file")),
        ),
    ] {
        stage.say(&changed);
        refuses(not_put(name), &format!("{changed:?}"));
    }
    stage.say(&record);

    // What the files are: the old one written to meanwhile, something in the new one's log, a byte of
    // the new one changed that nothing reads, another format, the database of another root, and a dump
    // that waits for the next start.
    let old_file = stage.root.path().join(DATABASE_FILE);
    let written_at = |at: SystemTime| {
        fs::File::options()
            .write(true)
            .open(&old_file)
            .and_then(|file| file.set_modified(at))
            .expect("the time of the old file's last write");
    };
    let modified = fs::metadata(&old_file)
        .and_then(|file| file.modified())
        .expect("when it was last written");
    written_at(modified + Duration::from_secs(1));
    refuses(not_put("source"), "another time of the last write");
    written_at(modified);
    let new_log = log(stage.new.path());
    let log_as_it_was = fs::read(&new_log).ok();
    fs::write(&new_log, [1; 32]).expect("something in its log");
    refuses(not_put("new_log"), "a log that holds something");
    match log_as_it_was {
        Some(bytes) => fs::write(&new_log, bytes).expect("as it was"),
        None => fs::remove_file(&new_log).expect("as it was"),
    }
    let new_file = stage.new.path().join(DATABASE_FILE);
    let another = Stage::new();
    for (name, bytes) in [
        // The number of a SQLite file that is left to whoever uses it, and the one a ledger has its
        // format in.
        ("file", {
            let mut changed = new.clone();
            changed[71] = changed[71].wrapping_add(1);
            changed
        }),
        ("new_ledger", {
            let mut changed = new.clone();
            changed[63] = 2;
            changed
        }),
        ("new_ledger", database(another.new.path())),
    ] {
        fs::write(&new_file, &bytes).expect("another file");
        refuses(not_put(name), "another file");
    }
    fs::write(&new_file, &new).expect("as it was");
    let dump = stage.root.path().join(LEDGER_DUMP_FILE_NAME);
    fs::write(&dump, "").expect("a dump an earlier Runtime left");
    refuses(not_put("dump"), "a dump that waits");
    fs::remove_file(&dump).expect("the next start took it");
    assert!(
        database(stage.root.path()) == old,
        "the old database was only read"
    );

    // As everything was it passes.
    stage.swap().expect("nothing is wrong with it");
    assert_eq!(stage.databases(), AFTER);

    // And a Runtime that ran on the old database since: by its file, and where the record tells of a log
    // that was merged since, by where it ends.
    let stage = another;
    stage.ran();
    let refusal = stage.swap().expect_err("the old database went on");
    assert_eq!(failed(&refusal), not_put("source"), "{refusal}");
    let mut record = stage.record();
    record.source.log.byte_count = 1;
    stage.say(&record);
    let refusal = stage.swap().expect_err("the old database went on");
    assert_eq!(failed(&refusal), not_put("head"), "{refusal}");
    assert_eq!(stage.databases(), BEFORE);
}

/// A stopped root whose last commit is in its log alone, as a crash leaves one.
fn root_with_a_log() -> TempDir {
    let root = root_of_five_starts();
    let database = RuntimeDatabase::open_existing(root.path(), false).expect("the state database");
    database
        .connection(OPERATION)
        .expect("the state database's connection")
        .execute_batch("INSERT INTO state_meta(key,value) VALUES('fixture','in the log alone')")
        .expect("a commit");
    let crashed = TempDir::new().expect("a root of its own");
    write_files(crashed.path(), files(root.path()));
    let committed = fs::read(log(root.path())).expect("the log in use");
    assert!(!committed.is_empty());
    fs::write(log(crashed.path()), &committed).expect("copy the log");
    crashed
}

#[test]
fn r5_h4_a_log_that_holds_something_is_merged_once_and_only_when_asked() {
    let noted = |stage: &Stage, folder: &Path| {
        let database = RuntimeDatabase::open_with_key_of(stage.root.path(), folder, OPERATION)
            .expect("a database of the root");
        let connection = database.connection(OPERATION).expect("its connection");
        connection
            .query_row(
                "SELECT COUNT(*) FROM state_meta WHERE key='fixture'",
                [],
                |row| row.get::<_, i64>(0),
            )
            .expect("whether it is there")
    };
    for stopped_first in [false, true] {
        let stage = Stage::of(root_with_a_log(), instance_id());
        assert!(stage.record().source.log.byte_count > 0);
        let (old, held) = (
            database(stage.root.path()),
            fs::read(log(stage.root.path())).expect("its log"),
        );
        let refusal = stage.swap().expect_err("its log holds something");
        assert_eq!(failed(&refusal), not_put("log"), "{refusal}");
        assert_eq!(stage.databases(), BEFORE);
        assert!(
            database(stage.root.path()) == old
                && fs::read(log(stage.root.path())).expect("its log") == held,
            "the refusal wrote to the old database"
        );

        let merging = stage.with("merge_wal", true.into());
        if stopped_first {
            let refusal = stage
                .swap_by(&merging, |progress| {
                    progress.pass == LedgerReclaimPass::Merge
                })
                .expect_err("it was stopped once the log was copied");
            assert_eq!(
                shape(&refusal).0,
                "maintenance_check_interrupted",
                "{refusal}"
            );
            assert_eq!(stage.databases(), BEFORE);
        }
        let receipt = stage
            .swap_by(&merging, |_| false)
            .expect("the log is in the file");
        assert_eq!(receipt.merged_wal, !stopped_first, "{receipt:?}");
        assert_eq!(
            receipt
                .steps
                .iter()
                .any(|step| step.pass == LedgerReclaimPass::Merge),
            !stopped_first,
            "it is copied once"
        );
        assert_eq!(stage.databases(), AFTER);
        assert_eq!(
            fs::metadata(log(&stage.retired())).map_or(0, |log| log.len()),
            0
        );
        for folder in [stage.retired(), stage.root.path().to_path_buf()] {
            assert_eq!(noted(&stage, &folder), 1, "what was in the log alone");
        }
    }

    // Cut while it was copied: pages of the log are in the file, and the log, which is emptied last, is
    // whole.
    let stage = Stage::of(root_with_a_log(), instance_id());
    let (old, held) = (
        database(stage.root.path()),
        fs::read(log(stage.root.path())).expect("its log"),
    );
    assert!(merge_log(stage.root.path(), OPERATION).expect("its log is copied"));
    fs::write(log(stage.root.path()), &held).expect("the log before it was emptied");
    assert!(
        database(stage.root.path()) != old,
        "pages of it are in the file"
    );
    let refusal = stage.swap().expect_err("it is another file");
    assert_eq!(failed(&refusal), not_put("source"), "{refusal}");
    let receipt = stage
        .swap_by(&stage.with("merge_wal", true.into()), |_| false)
        .expect("the same request copies it again");
    assert!(receipt.activated && receipt.merged_wal, "{receipt:?}");
    for folder in [stage.retired(), stage.root.path().to_path_buf()] {
        assert_eq!(noted(&stage, &folder), 1, "what was in the log alone");
    }
}

#[test]
fn r5_h5_after_a_start_the_old_database_is_put_back_and_starts_again() {
    let stage = Stage::new();
    let old = database(stage.root.path());
    stage.swap().expect("it passed");
    stage.ran();
    // Cut between its two moves it goes on as well.
    stage
        .undo_by(&stage.members(), stage.cut())
        .expect_err("the last move cannot be made");
    stage.clear();
    assert_eq!(stage.databases(), BETWEEN);
    let receipt = stage.undo().expect("only what a start writes of itself");
    assert_eq!(receipt.status, "reclaim-undo-sqlite");
    assert!(
        receipt.activated && receipt.records_since > Some(0),
        "{receipt:?}"
    );
    assert_eq!(
        (
            receipt.types_since.get("runtime.started").copied(),
            Some(receipt.types_since.values().sum::<u64>())
        ),
        (Some(1), receipt.records_since),
        "{receipt:?}"
    );
    assert_eq!(receipt.head_sequence, stage.record().head_sequence);
    assert_eq!(stage.databases(), BEFORE);
    assert!(
        database(stage.root.path()) == old,
        "it is the old one, byte for byte"
    );
    assert!(!stage.undo().expect("nothing is left to do").activated);

    // The new one was written to: it is not the one that passed any more.
    let refusal = stage.swap().expect_err("a Runtime ran on it");
    assert_eq!(failed(&refusal), not_put("head"), "{refusal}");
    // The owner journal has the epochs that ran on the new one, and the Runtime starts all the same.
    stage.ran();
    stage.verifies();
}

#[test]
fn r5_h6_what_may_not_be_lost_keeps_the_new_database_and_is_listed() {
    let stage = Stage::new();
    stage.swap().expect("it passed");
    let host = started(&stage.root, stage.instance);
    for observation in [5, 6] {
        published(&host, observation);
    }
    host.close().expect("the Runtime closes");

    let refusal = stage.undo().expect_err("two facts would be lost");
    assert_eq!(
        shape(&refusal).0,
        "ledger_reclaim_undo_refused",
        "{refusal}"
    );
    let listed = refusal.records_not_to_be_lost();
    assert_eq!(
        listed
            .iter()
            .map(|record| record.event_type.as_str())
            .collect::<Vec<_>>(),
        ["fact.published"; 2],
        "{listed:?}"
    );
    assert!(
        listed
            .iter()
            .all(|record| record.fact_key.as_deref() == Some("env.reclaim_fixture")),
        "{listed:?}"
    );
    let value = |name: &str| refusal.outcome().value(name).cloned();
    assert_eq!(
        (value("count"), value("ledger_sequence")),
        (
            Some(serde_json::json!(2)),
            Some(serde_json::json!(listed[0].sequence))
        )
    );
    let one = stage
        .undo_by(&stage.with("listed_records", 1.into()), |_| false)
        .expect_err("the same");
    assert_eq!(one.records_not_to_be_lost(), &listed[..1]);
    assert_eq!(stage.databases(), AFTER);
    for (name, value) in [("listed_records", 0), ("progress_interval_ms", 1)] {
        let refusal = stage
            .undo_by(&stage.with(name, value.into()), |_| false)
            .expect_err("it is out of its range");
        let member = format!("/{name}");
        assert_eq!(refused(&refusal), arguments(&member), "{refusal}");
    }
}

#[test]
fn r5_h10_a_start_with_everything_paused_leaves_the_way_back() {
    let stage = Stage::held();
    let old = database(stage.root.path());
    stage.swap().expect("it passed");
    // The new one is looked at: started, every pause held, and closed. And the Runtime says itself that an
    // instance is out of use, as it does of one whose device it has not looked at yet.
    let host = started_with_a_setting(&stage.root, stage.instance);
    let elsewhere = FactScope::Instance {
        instance_id: "node.elsewhere".to_owned(),
    };
    let own = ("session.instance.available", "runtime.backend-selfcheck");
    published_as(&host, elsewhere, own, 1);
    host.close().expect("the Runtime closes");

    let receipt = stage.undo().expect("it says nothing the old one does not");
    assert!(receipt.activated, "{receipt:?}");
    assert_eq!(receipt.types_since.get("fact.published"), Some(&1));
    assert!(
        receipt.types_since.contains_key("runtime.failed"),
        "the start said that it dropped the capped episodes: {receipt:?}"
    );
    assert_eq!(stage.databases(), BEFORE);
    assert!(database(stage.root.path()) == old, "byte for byte");
    // Each of them was recorded again by that start, or this gate would show nothing.
    let head = (stage.record().head_sequence ^ (1 << 63)) as i64;
    for key in [
        "host.scheduling_pause",
        "host.config_overrides",
        "host.capped_episodes",
    ] {
        let recorded = read_new(
            stage.root.path(),
            stage.new.path(),
            &format!(
                "SELECT COUNT(*) FROM ledger_events WHERE event_type='runtime.fact_recorded' AND sequence>{head} AND CAST(canonical_record AS TEXT) LIKE '%\"{key}\"%'"
            ),
        );
        assert_eq!(recorded, 1, "{key}");
    }
    // The old one starts as it was, and finds the same again.
    started_with_a_setting(&stage.root, stage.instance)
        .close()
        .expect("a Runtime starts on it and closes");
    stage.verifies();
}

#[test]
fn r5_h11_a_pause_or_a_setting_that_was_changed_since_keeps_the_new_database() {
    let lifted = RuntimeOperation::ResumeScheduling {
        scope: SchedulingPauseScope::Global,
        expected: None,
        person_dealt_with: false,
    };
    for (key, change) in [
        ("host.scheduling_pause", lifted),
        ("host.config_overrides", set_to(20)),
    ] {
        let stage = Stage::held();
        stage.swap().expect("it passed");
        let host = started_with_a_setting(&stage.root, stage.instance);
        let mut client = TestClient::connect(&host);
        client.set_receipt_read_timeout();
        carried_out(&mut client, change);
        drop(client);
        host.close().expect("the Runtime closes");

        let refusal = stage.undo().expect_err("somebody changed it since");
        assert_eq!(
            shape(&refusal).0,
            "ledger_reclaim_undo_refused",
            "{refusal}"
        );
        let facts = refusal
            .records_not_to_be_lost()
            .iter()
            .filter_map(|record| record.fact_key.as_deref())
            .collect::<Vec<_>>();
        assert_eq!(facts, [key], "the one that was changed: {refusal}");
        assert_eq!(stage.databases(), AFTER);
    }
}

#[test]
fn r5_h12_what_an_evaluation_under_the_pause_finds_leaves_the_way_back() {
    let stage = Stage::scheduled();
    let old = database(stage.root.path());
    stage.swap().expect("it passed");
    let (signals, book) = stage.evaluated(at(0, 9, 0), at(0, 10, 0));
    // The one told of before the swap, its end, and the slot the pause holds back, each once.
    for begins in [
        HELD_SIGNAL_PREFIX,
        ENDED_SIGNAL_PREFIX,
        DEFERRED_SIGNAL_PREFIX,
    ] {
        let of_it = signals.iter().filter(|id| id.starts_with(begins)).count();
        assert_eq!(of_it, 1, "{begins}: {signals:?}");
    }
    assert_eq!(signals.len(), 3, "{signals:?}");
    let end = book.row(BOOKED).and_then(|row| row.end.as_ref());
    assert_eq!(
        end.map(|end| end.reason),
        Some(ResourceBookEndReason::Restart),
        "{book:?}"
    );

    let receipt = stage.undo().expect("the old one says all of it again");
    assert!(receipt.activated, "{receipt:?}");
    assert_eq!(
        receipt.types_since.get("policy.planning_signal_observed"),
        Some(&2),
        "{receipt:?}"
    );
    assert!(
        receipt.types_since.contains_key("fact.published"),
        "the book among them: {receipt:?}"
    );
    assert_eq!(stage.databases(), BEFORE);
    assert!(database(stage.root.path()) == old, "byte for byte");
    // And it does: the same start, and an evaluation while the same slot is due.
    assert_eq!(
        stage.evaluated(at(0, 10, 20), at(0, 10, 30)),
        (signals, book)
    );
    stage.verifies();
}

#[test]
fn r5_h13_a_book_or_a_signal_of_anything_else_keeps_the_new_database() {
    let stage = Stage::scheduled();
    stage.swap().expect("it passed");
    let (host, _) = with_a_catalog(&stage.root, stage.instance, at(0, 9, 0));
    // A run booked; a fence, which no start finds again, held the slot back; and it was refused.
    booked(&host, 2);
    let slot = |record: SlotRecord, gate: HostCode| {
        let values = SlotValues {
            gate_code: Some(gate.code()),
            occurrence_unix_ms: at(0, 10, 0),
            ..SlotValues::default()
        };
        let alias = POLICY_INSTANCE_ALIAS;
        clock_slot_signal(record, SLOT_TASK, alias, &values, at(0, 10, 0))
    };
    let signals = [
        slot(SlotRecord::Deferred, HostCode::DispatchResourceFenced),
        slot(SlotRecord::Refused, HostCode::PolicyTaskPaused),
    ];
    assert!(signals[0].signal_id.starts_with(DEFERRED_SIGNAL_PREFIX));
    for signal in &signals {
        host.record_policy_planning_signal(signal.clone())
            .expect("the signal is recorded");
    }
    host.close().expect("the Runtime closes");

    let refusal = stage.undo().expect_err("none of them comes again");
    assert_eq!(
        shape(&refusal).0,
        "ledger_reclaim_undo_refused",
        "{refusal}"
    );
    let listed = refusal
        .records_not_to_be_lost()
        .iter()
        .map(|record| record.fact_key.as_ref().or(record.signal_id.as_ref()))
        .map(|named| named.map(String::as_str))
        .collect::<Vec<_>>();
    let [fenced, slot_refused] = signals.each_ref().map(|signal| signal.signal_id.as_str());
    assert_eq!(
        listed,
        [Some("session.book"), Some(fenced), Some(slot_refused)],
        "{refusal}"
    );
    assert_eq!(stage.databases(), AFTER);
}

#[test]
fn r5_h7_what_went_is_written_back_into_the_new_database() {
    let stage = Stage::new();
    let gone = goes(stage.plan.path());
    stage.swap().expect("it passed");
    let old = database(&stage.retired());
    let all = serde_json::json!({ "old_dir": stage.retired(), "sequences": gone });
    let with = |name: &str, value: serde_json::Value| {
        let mut members = all.clone();
        members[name] = value;
        members
    };
    for (members, member) in [
        (with("schema", "fixture".into()), "/schema"),
        (with("delete", true.into()), ""),
        (with("sequences", serde_json::json!([])), "/sequences"),
        (
            with(
                "kinds",
                serde_json::json!([{"event_type": "fact.published", "from_sequence": 2, "to_sequence": 1}]),
            ),
            "/kinds",
        ),
        (
            with("plan_dir", serde_json::json!(stage.new.path())),
            "/plan_dir",
        ),
        (
            with("progress_interval_ms", 1.into()),
            "/progress_interval_ms",
        ),
    ] {
        let refusal = stage.restore(&members).expect_err("it is no such request");
        assert_eq!(refused(&refusal), arguments(member), "{refusal}");
    }
    let refusal = stage
        .restore_looked_at(&all, |progress| progress.pass == LedgerReclaimPass::Restore)
        .expect_err("it was stopped");
    assert_eq!(
        shape(&refusal).0,
        "maintenance_check_interrupted",
        "{refusal}"
    );

    // A row that does not add up: which records are gone is not known, until the plan says it.
    {
        let database = RuntimeDatabase::open_existing_for_start(stage.root.path())
            .expect("the database in place");
        database
            .connection(OPERATION)
            .expect("its connection")
            .execute_batch("UPDATE ledger_reclaimed SET records=records+1")
            .expect("break its one row");
    }
    let refusal = stage.restore(&all).expect_err("nothing tells what is gone");
    assert_eq!(shape(&refusal).0, "ledger_index_mismatch", "{refusal}");
    let by_the_plan = serde_json::json!({
        "old_dir": stage.retired(),
        "plan_dir": stage.plan.path(),
    });
    let receipt = stage.restore(&by_the_plan).expect("the plan does");
    assert_eq!(
        (
            receipt.activated,
            receipt.rewritten_segments,
            receipt.restored.records
        ),
        (true, 1, 0)
    );

    let receipt = stage.restore(&all).expect("they are written back");
    assert_eq!(receipt.status, "reclaim-restore-sqlite");
    assert_eq!(
        (
            receipt.activated,
            receipt.restored.records,
            receipt.there_already
        ),
        (true, gone.len() as u64, 0)
    );
    assert_eq!(receipt.facts_before_sequence, None, "nothing is missing");
    assert!(
        gone.iter()
            .all(|sequence| rows_of(stage.root.path(), stage.root.path(), *sequence) == 1)
    );
    let again = stage.restore(&all).expect("they are there");
    assert!(!again.activated);
    assert_eq!(again.there_already, gone.len() as u64);
    stage.verifies();
    stage.ran();
    assert!(
        database(&stage.retired()) == old,
        "the old database was only read"
    );
}

#[test]
fn r5_h8_files_as_no_step_leaves_them_and_a_running_runtime_are_refused() {
    let stage = Stage::new();
    let unexpected = |answer: Placed| {
        let refusal = answer.expect_err("nobody knows where it stands");
        assert_eq!(
            shape(&refusal).0,
            "ledger_reclaim_files_unexpected",
            "{refusal}"
        );
        assert!(
            refusal.to_string().contains("the state root has ["),
            "the developer line lists the three places: {refusal}"
        );
    };
    // A database in each of the three places; and the old one both in the root and in its folder.
    fs::create_dir(stage.retired()).expect("the old one's folder");
    let (new_file, aside) = (
        stage.new.path().join(DATABASE_FILE),
        stage.new.path().join("aside"),
    );
    fs::copy(
        stage.root.path().join(DATABASE_FILE),
        stage.retired().join(DATABASE_FILE),
    )
    .expect("a third one");
    unexpected(stage.swap());
    unexpected(stage.undo());
    fs::rename(&new_file, &aside).expect("the new one is elsewhere");
    unexpected(stage.swap());
    unexpected(stage.undo());
    fs::rename(&aside, &new_file).expect("as it was");
    fs::remove_file(stage.retired().join(DATABASE_FILE)).expect("as it was");

    // Folders in the root, and a root that is a copy.
    let inside = stage.with(
        "retired_dir",
        serde_json::json!(stage.root.path().join("retired")),
    );
    let refusal = stage
        .swap_by(&inside, |_| false)
        .expect_err("the old one would stay in the root");
    assert_eq!(shape(&refusal).0, "maintenance_paths_overlap", "{refusal}");
    let mark = stage.root.path().join("ledger-copy.json");
    fs::write(&mark, "{}").expect("a mark");
    let refusal = stage.swap().expect_err("it is no root to put one into");
    assert_eq!(refused(&refusal), arguments(""), "{refusal}");
    fs::remove_file(&mark).expect("as it was");

    let host = started(&stage.root, stage.instance);
    let restoring = serde_json::json!({ "old_dir": stage.new.path(), "sequences": [1] });
    for refusal in [
        stage.swap().expect_err("the Runtime holds the root"),
        stage.undo().expect_err("the Runtime holds the root"),
        stage
            .restore(&restoring)
            .expect_err("the Runtime holds the root"),
    ] {
        assert_eq!(shape(&refusal).0, "owner_conflict", "{refusal}");
    }
    host.close().expect("the Runtime closes as usual");
    assert_eq!(stage.databases(), BEFORE);
}

#[test]
fn r5_h9_a_comparison_that_did_not_pass_is_told_at_once() {
    let instance = instance_id();
    let root = root_of_five_starts_with(instance);
    let out = TempDir::new().expect("an empty folder");
    let (folder, mut members) = planned(&root, out.path());
    build(&root, &members).expect("a new database");
    let written: serde_json::Value = serde_json::from_slice(
        &fs::read(out.path().join(LEDGER_RECLAIM_WRITTEN_FILE)).expect("written.json"),
    )
    .expect("it is JSON");
    let record = LedgerReclaimBuildRecord::read(out.path()).expect("it passed");
    assert_eq!(
        written["head_sha256"],
        serde_json::json!(record.head_sha256),
        "what a later comparison asks the root's head"
    );

    // Compared again, and stopped while only the check of the structure may still run.
    members["compare"] = true.into();
    let compared = |members: &serde_json::Value| {
        let mut told = None;
        let refusal = RuntimeHost::ledger_reclaim_build(
            config(&root),
            &asked(members).expect("a whole request"),
            |progress| progress.pass == LedgerReclaimPass::Wait,
            |_| {},
            |comparison| told = Some(comparison.passed()),
        )
        .expect_err("it was stopped");
        (refusal, told)
    };
    let (refusal, told) = compared(&members);
    assert_eq!(told, Some(true));
    assert_eq!(
        shape(&refusal).0,
        "maintenance_check_interrupted",
        "{refusal}"
    );
    // The same of one that has lost a record a start read.
    let desk = TempDir::new().expect("a folder for the log");
    let path = desk.path().join("start-reads.bits");
    let at = usize::try_from(goes(folder.path())[0] - 1).expect("a small ledger");
    let mut read = vec![0_u8; at / 8 + 1];
    read[at / 8] |= 1 << (at % 8);
    fs::write(&path, &read).expect("a log of a start");
    let mut with_a_log = members.clone();
    with_a_log["start_read_log"] = serde_json::json!(path);
    let (refusal, told) = compared(&with_a_log);
    assert_eq!(told, Some(false));
    assert_eq!(
        failed(&refusal),
        (
            "ledger_reclaim_build_mismatch".to_owned(),
            Some("start_reads_present".to_owned())
        ),
        "what was found is the answer: {refusal}"
    );

    // A Runtime ran on the root since: told by its head, and nothing is compared.
    started(&root, instance).close().expect("another start");
    let refusal = RuntimeHost::ledger_reclaim_build(
        config(&root),
        &asked(&members).expect("a whole request"),
        |_| false,
        |_| {},
        |_| panic!("nothing is compared"),
    )
    .expect_err("the root's ledger went on");
    assert_eq!(
        failed(&refusal),
        (
            "ledger_reclaim_build_mismatch".to_owned(),
            Some("head_same".to_owned())
        ),
        "{refusal}"
    );
    assert!(
        refusal.to_string().contains("nothing was compared"),
        "{refusal}"
    );
}
