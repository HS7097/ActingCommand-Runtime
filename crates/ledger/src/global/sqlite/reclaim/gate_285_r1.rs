// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #285 R1 (`contracts/ledger-maintenance.md`, "What a reclaim would let go"): the judgment of
// a reclaim plan.
// - K1 to K11: for each rule, records it keeps, and for each of them one that differs in nothing but
//   what the rule looks at, and goes: without the rule the first would go as well.
// - A start line with one of its places unknown, or with a dump that waits for the next start, lets
//   nothing go.
// - A run whose effect, dispatch or intent is open, or that had begun a step and was cut, is kept
//   whole, and the plan says how many runs each of the four keeps. A press is ended by a later record
//   of its own step alone: a completion of another step does not stand for it, and more presses than
//   completions do not keep a run whose steps all ended.
// - A failed task's terminal goes at no cutoff, at Warning as below it.
// - The look-backs: a run's records count from its end, the evidence's cutoff holds for warnings and
//   for the steps of a run that did not succeed, and a cutoff itself is not before it. A record with an
//   old time after a newer one has not outlived any.
// - What cannot be judged stays and is counted by its cause; but a missing link row that hides what a
//   run began refuses the plan.
// - The three files are the same bytes every time, and a folder that holds one is refused.
// - Whoever asks can stop it, before it begins and in the middle.
// - Every statement passes the plan rule (`plan_check`).
// - Of R4: the marks of the Runtime hold a run, or a stretch by its records or by its time, and a plan
//   is read back as it was written; old times after a gap as long as the look-back have outlived none;
//   a run whose every press without an end was made is kept too, and counted apart.
// - K12, of rule version 4: the one publication a start looks at beside a fact's latest record stays, and
//   is exactly what the load of a start reads there. A plan by the rules before is refused.
// - K13, of rule version 5, what the open reads back over before the start line to tell the owners: in
//   `gate_285_r4`, with the new database; K8's old summaries go because they lie before that.
//
// Real formal SQLite roots. Their records are neutral ones written at their sequences
// (`SyntheticAppender`); the columns the plan reads are then set by hand, since it authenticates only
// the owner records and the head. No clock, no sleep.

use super::super::encode;
use super::super::plan_check::check_plan;
use super::judge::{Bits, STATEMENTS};
use super::*;
use crate::PersistedEvent;
use crate::global::history::MAX_HISTORY_PAGE_ROWS;
use crate::global::{
    LEDGER_DUMP_FILE_NAME, LedgerMaintenance, Sha256SecretFingerprinter, SyntheticAppender,
    fallback_dump_path,
};
use actingcommand_contract::{
    AuditInput, CapacityPurpose, CapacityState, CapacityThresholds, CapacityVolumeSample,
    CommandPayloadDraft, EventAction, EventActor, EventDraft, EventId, EventLinksDraft,
    EventOrigin, EventPayloadDraft, EventSeverity, EventSource, EventType, FactContent,
    FactInvalidationEventData, FactPayloadDraft, FactRecord, FactScope, FactValue,
    IdentifierIssuer, InstanceId, OWNER_JOURNAL_SCHEMA, OriginModule, OwnerEpoch,
    OwnerEpochCloseEvidence, PerformanceCapacitySample, PerformanceContext,
    PerformancePayloadDraft, PerformanceSummaryEventData, PriorEpochCloseBasis,
    PriorEpochCloseFact, PriorEpochOwnerImport, RuntimeLifecyclePhase, RuntimePayloadDraft,
    UnprovenReason,
};
use actingcommand_runtime_database::{DatabaseLocation, MaintenanceLimits, digest};
use actingcommand_runtime_state::RuntimeStateStore;
use std::collections::BTreeMap;
use tempfile::TempDir;

// Workflow #285 R4: the database written anew from such a ledger, and its comparison with it.
#[path = "gate_285_r4.rs"]
mod gate_285_r4;

const STATE_KEY: &[u8] = b"gate-285-r1-fixture";
const OWNER: &str = "gate-285-r1-fixture";
const DAY_MS: u64 = 86_400_000;
// The fixture's old records are of this time; its last ones of `NOW_MS`, 200 days later, which every
// cutoff lies between.
const AT_MS: u64 = 1_752_147_200_000;
const NOW_MS: u64 = AT_MS + 200 * DAY_MS;
// A step and an observation that no rule is about.
const STEP: &str = "task.step_finished";
const LOOK: &str = "recognition.completed";
// A step's start, its press and the completion of its effect; its end is `STEP`.
const STARTED: &str = "task.step_started";
const PRESS: &str = "task.effect_intent";
const DONE: &str = "task.effect_completed";
const CAPTURE: &str = "capture.completed";
const INSTANCE: &str = "instance_000000000000000000000000000000b1";
const OTHER_INSTANCE: &str = "instance_000000000000000000000000000000b2";
// The terminal a start writes for a run its predecessor was cut in, and another cancellation.
const CUT: &str = "contained_task_recovered_after_restart";
const CANCELLED: &str = "contained_task_cancelled";

fn runtime() -> EventOrigin {
    EventOrigin::new(
        EventSource::Runtime,
        OriginModule::Runtime,
        EventActor::Runtime,
    )
}

fn artifact_text(number: u8) -> String {
    format!("artifact_{number:032x}")
}

fn artifact(number: u8) -> ArtifactId {
    identifier(&artifact_text(number)).expect("an artifact id")
}

fn instance(text: &str) -> InstanceId {
    serde_json::from_value(serde_json::Value::String(text.to_owned())).expect("an instance id")
}

/// A ledger being laid out: neutral records at their sequences, and what is then set in their columns.
struct Book {
    database: Arc<RuntimeDatabase>,
    root: TempDir,
    ids: IdentifierIssuer,
    fingerprinter: Sha256SecretFingerprinter,
    first: u64,
    events: Vec<PersistedEvent>,
    sql: Vec<String>,
}

impl Book {
    fn new() -> Self {
        let root = tempfile::tempdir().expect("state root");
        let database = Arc::new(
            RuntimeStateStore::open_database(root.path(), STATE_KEY).expect("State database"),
        );
        let limits = MaintenanceLimits::default();
        let maintenance = LedgerMaintenance::acquire(
            root.path(),
            true,
            limits,
            limits.deadline().expect("deadline"),
        )
        .expect("maintenance owner");
        maintenance
            .initialize_empty(&database)
            .expect("formal ledger");
        maintenance
            .open_writer(Arc::clone(&database), OWNER.into())
            .expect("formal writer")
            .close()
            .expect("close the formal writer");
        let first = SyntheticAppender::open(&database)
            .expect("the root's appender")
            .next_sequence()
            .expect("the next sequence");
        Self {
            database,
            root,
            ids: IdentifierIssuer::new().expect("identifier issuer"),
            fingerprinter: Sha256SecretFingerprinter::new(STATE_KEY).expect("fingerprinter"),
            first,
            events: Vec::new(),
            sql: Vec::new(),
        }
    }

    fn owner(&self) -> OwnerEpoch {
        *self
            .ids
            .mint_owner_epoch()
            .expect("owner epoch")
            .transport()
    }

    /// A record as it is written.
    fn push(&mut self, at: u64, origin: EventOrigin, payload: EventPayloadDraft) -> u64 {
        self.push_linked(at, origin, EventLinksDraft::default(), payload)
    }

    fn push_linked(
        &mut self,
        at: u64,
        origin: EventOrigin,
        links: EventLinksDraft,
        payload: EventPayloadDraft,
    ) -> u64 {
        let sequence = self.first + self.events.len() as u64;
        let draft = EventDraft::new(
            self.ids.mint_event_id().expect("event id"),
            at,
            EventSeverity::Info,
            origin,
            links,
            payload,
        )
        .sanitize(&self.fingerprinter)
        .expect("a fixture record");
        self.events
            .push(PersistedEvent::from_sanitized(sequence, draft).expect("a record at its place"));
        sequence
    }

    fn neutral(&mut self, at: u64) -> u64 {
        self.push(
            at,
            EventOrigin::new(EventSource::Cli, OriginModule::Actingctl, EventActor::User),
            CommandPayloadDraft::received(EventAction::RuntimeStart, AuditInput::new()).into(),
        )
    }

    /// As many old records that no rule is about.
    fn quiet(&mut self, records: usize) {
        for _ in 0..records {
            self.neutral(AT_MS);
        }
    }

    /// An old record of type `kind`, of `run` when it has one.
    fn row(&mut self, kind: &str, run: Option<&str>) -> u64 {
        let sequence = self.neutral(AT_MS);
        self.set(sequence, "event_type", kind);
        if let Some(run) = run {
            self.sql.push(format!(
                "UPDATE ledger_links SET run_id='{run}',instance_id='{INSTANCE}' WHERE sequence={}",
                encode(sequence)
            ));
        }
        sequence
    }

    /// An old record of type `kind` of the step of `run` whose action is `action`.
    fn of_step(&mut self, kind: &str, run: &str, action: &str) -> u64 {
        let sequence = self.row(kind, Some(run));
        self.sql.push(format!(
            "UPDATE ledger_links SET action_id='{action}' WHERE sequence={}",
            encode(sequence)
        ));
        sequence
    }

    fn set(&mut self, sequence: u64, column: &str, value: &str) {
        self.sql.push(format!(
            "UPDATE ledger_events SET {column}='{value}' WHERE sequence={}",
            encode(sequence)
        ));
    }

    fn at(&mut self, sequence: u64, unix_ms: u64) {
        self.sql.push(format!(
            "UPDATE ledger_events SET timestamp_unix_ms={} WHERE sequence={}",
            encode(unix_ms),
            encode(sequence)
        ));
    }

    /// The terminal of `run`, as the run index lists it.
    fn ends(&mut self, run: &str, kind: &str, code: Option<&str>) -> u64 {
        let sequence = self.row(&format!("task.{kind}"), Some(run));
        let code = code.map_or_else(|| "NULL".to_owned(), |code| format!("'{code}'"));
        self.sql.push(format!(
            "INSERT INTO ledger_run_facts(sequence,run_id,instance_id,kind,key,code,timestamp_unix_ms) VALUES({},'{run}','{INSTANCE}','{kind}',NULL,{code},{})",
            encode(sequence),
            encode(AT_MS)
        ));
        sequence
    }

    /// `sequence` stored the file `number` of the frame `frame_<number>`.
    fn stored(&mut self, sequence: u64, number: u8, run: Option<&str>) {
        let run = run.map_or_else(|| "NULL".to_owned(), |run| format!("'{run}'"));
        self.sql.push(format!(
            "INSERT INTO ledger_artifacts(sequence,ordinal,artifact_id,kind,run_id,frame_id,correlation_id,object_key,media_type,byte_count,sha256,created_at_unix_ms,producer,retention_class,redaction_state) VALUES({},0,'{}','capture.frame',{run},'frame_{number}',NULL,'fixture','image/png',{},'fixture',{},'fixture','fixture','fixture')",
            encode(sequence),
            artifact_text(number),
            encode(1),
            encode(AT_MS)
        ));
    }

    /// The payload of `sequence` names the file `number`.
    fn names(&mut self, sequence: u64, number: u8) {
        self.sql.push(format!(
            "INSERT INTO ledger_frame_refs(target_kind,target_id,sequence,pointer,run_id) VALUES('artifact','{}',{},'published_artifact',NULL)",
            artifact_text(number),
            encode(sequence)
        ));
    }

    fn indexed(&mut self, sequence: u64, role: &str) {
        self.sql.push(format!(
            "INSERT INTO ledger_index(role,key,sequence,event_id,value_sha256) VALUES('{role}','fixture/{sequence}',{},'fixture','fixture')",
            encode(sequence)
        ));
    }

    /// A record that names `owner`.
    fn observed(&mut self, owner: OwnerEpoch, at: u64) -> u64 {
        let payload = RuntimePayloadDraft::lifecycle_observed(
            owner,
            RuntimeLifecyclePhase::ShutdownRequested,
            AuditInput::new(),
        );
        self.push(at, runtime(), payload.into())
    }

    /// The import of `subject`, whose epoch ends at `through`, by the start of `writer`, which closes what
    /// it left: a later start needs the epoch of `subject` too, for as long as it needs that of `writer`.
    fn imported(&mut self, writer: OwnerEpoch, subject: OwnerEpoch, through: u64) -> u64 {
        let import = PriorEpochOwnerImport {
            evidence: OwnerEpochCloseEvidence {
                schema_version: OWNER_JOURNAL_SCHEMA.to_owned(),
                subject,
                pid: 0,
                started_at_unix_ms: 0,
                first_revision: 0,
                confirmed_revision: 0,
                final_revision: 0,
                journal_through_revision: 0,
                journal_bytes: 0,
                journal_sha256: "0".repeat(64),
                suffix: Vec::new(),
            },
            basis: PriorEpochCloseBasis::Unproven {
                reason: UnprovenReason::ProofMissing,
            },
            through_sequence: self.first + self.events.len() as u64 - 1,
            scope_upper_sequence: through,
        };
        let links = EventLinksDraft::default()
            .with_request_id(self.ids.mint_request_id().expect("request id"))
            .with_correlation_id(self.ids.mint_correlation_id().expect("correlation id"))
            .with_action_id(self.ids.mint_action_id().expect("action id"));
        let origin = EventOrigin::new(
            EventSource::Runtime,
            OriginModule::GlobalLedger,
            EventActor::Runtime,
        );
        let fact = PriorEpochCloseFact::OwnerImported(import);
        let payload = RuntimePayloadDraft::prior_epoch_close(writer, fact);
        self.push_linked(AT_MS, origin, links, payload.into())
    }

    /// A performance summary that names `owner`.
    fn measured(&mut self, owner: OwnerEpoch) -> u64 {
        let summary = PerformanceSummaryEventData {
            context: PerformanceContext::unavailable(AT_MS),
            foreground: None,
            pacing: None,
            owned_processes: Vec::new(),
            third_party_high_load: Vec::new(),
            ledger_commits: None,
            capacity: Some(PerformanceCapacitySample {
                owner_epoch: owner,
                observed_at_unix_ms: AT_MS,
                observed_at_monotonic_ms: 1,
                freshness_ms: 5_000,
                thresholds: CapacityThresholds::default(),
                volumes: vec![CapacityVolumeSample {
                    volume_id: Some("fixture-volume".to_owned()),
                    purposes: vec![
                        CapacityPurpose::Installation,
                        CapacityPurpose::State,
                        CapacityPurpose::Artifact,
                        CapacityPurpose::ArtifactStaging,
                    ],
                    available_bytes: Some(1 << 40),
                    state: CapacityState::Sufficient,
                    cause: None,
                }],
            }),
        };
        self.push(
            AT_MS,
            runtime(),
            PerformancePayloadDraft::summary(summary, AuditInput::new()).into(),
        )
    }

    fn start(&mut self, at: u64) -> u64 {
        let payload = RuntimePayloadDraft::started(EventAction::RuntimeStart, AuditInput::new());
        self.push(at, runtime(), payload.into())
    }

    fn published(&mut self, key: &str) -> u64 {
        let record = FactRecord {
            scope: FactScope::Instance {
                instance_id: "fixture-instance-a".to_owned(),
            },
            key: format!("resource.{key}"),
            content: FactContent::Inline {
                value: FactValue::Integer(1),
            },
            observed_at_unix_ms: AT_MS,
            expires_at_unix_ms: None,
            ttl_policy: None,
            confidence_milli: 1_000,
            source_detector: "fixture-detector".to_owned(),
            source_snapshot_id: "fixture-snapshot".to_owned(),
            schema_version: "fact.v1".to_owned(),
            resource_bundle_hash: "5".repeat(64),
            invalidate_on: Vec::new(),
        };
        let payload = FactPayloadDraft::published(record, AuditInput::new());
        self.push(AT_MS, runtime(), payload.into())
    }

    /// The end of the reading of `key` by a record the ledger has not.
    fn invalidated(&mut self, key: &str) -> u64 {
        let trigger = *self.ids.mint_event_id().expect("event id").transport();
        self.ended_by(key, trigger, EventType::TaskCompleted)
    }

    /// The same by the record at `trigger`, which is said to be of type `kind`: a step's end makes it an
    /// adjustment's.
    fn ended(&mut self, key: &str, trigger: u64, kind: EventType) -> u64 {
        let at = usize::try_from(trigger - self.first).expect("a small ledger");
        let trigger = *self.events[at].event_id();
        self.ended_by(key, trigger, kind)
    }

    fn ended_by(&mut self, key: &str, trigger: EventId, kind: EventType) -> u64 {
        let invalidation = FactInvalidationEventData {
            scope: FactScope::Instance {
                instance_id: "fixture-instance-a".to_owned(),
            },
            key: format!("resource.{key}"),
            source_snapshot_id: "fixture-snapshot".to_owned(),
            invalidated_at_unix_ms: AT_MS,
            invalidated_by_event_id: trigger,
            invalidated_by_event_type: kind,
        };
        let payload = FactPayloadDraft::invalidated(invalidation, AuditInput::new());
        self.push(AT_MS, runtime(), payload.into())
    }

    /// The ledger, after the records of its last start: the start line is that start's first record.
    fn finish(mut self) -> Fixture {
        let line = self.starts_again();
        self.laid(line)
    }

    /// The records of a last start; the first of them.
    fn starts_again(&mut self) -> u64 {
        let owner = self.owner();
        let line = self.observed(owner, NOW_MS);
        self.start(NOW_MS);
        self.neutral(NOW_MS);
        line
    }

    fn append(&self) {
        SyntheticAppender::open(&self.database)
            .expect("the root's appender")
            .append(&self.events)
            .expect("the fixture's records");
    }

    /// The ledger as it is, with every other place of the start line at `line`.
    fn laid(self, line: u64) -> Fixture {
        self.append();
        // What the neutral records themselves left in the two indexes is not what the test is about; and
        // the usage tally counted them as what they were, so this is the ledger of a build that has none.
        let sql = format!(
            "DELETE FROM ledger_index; DELETE FROM ledger_run_facts; DELETE FROM ledger_usage_tally; DELETE FROM ledger_usage_segments; {}",
            self.sql.join("; ")
        );
        self.database
            .connection(DatabaseLocation::OpenExistingDatabase.location())
            .expect("the shared connection")
            .execute_batch(&sql)
            .expect("set the fixture's columns");
        self.closed(line)
    }

    /// The ledger that was written, and what its plan is made with.
    fn closed(self, line: u64) -> Fixture {
        Fixture {
            database: self.database,
            root: self.root,
            line,
            inputs: LedgerReclaimInputs {
                cutoffs: LedgerReclaimCutoffs {
                    observations_before_unix_ms: NOW_MS - 7 * DAY_MS,
                    steps_before_unix_ms: NOW_MS - 30 * DAY_MS,
                    evidence_before_unix_ms: NOW_MS - 90 * DAY_MS,
                },
                starts: LedgerReclaimStarts {
                    contained_settlement: Some(line),
                    planning_checkpoint: Some(line),
                    fact_snapshot: Some(line),
                    dump_waits: false,
                },
                projection_sequences: BTreeSet::new(),
                files: LedgerReclaimFiles::default(),
                holds: Vec::new(),
                cut_run: Code::relayed(CUT).expect("a registered code"),
            },
        }
    }
}

/// A closed ledger and what its plan is made with.
struct Fixture {
    database: Arc<RuntimeDatabase>,
    root: TempDir,
    line: u64,
    inputs: LedgerReclaimInputs,
}

impl Fixture {
    fn plan(&self) -> LedgerReclaimPlan {
        match super::plan(&self.database, &self.inputs, |_| false).expect("a plan") {
            LedgerReclaimAnswer::Planned(plan) => *plan,
            LedgerReclaimAnswer::Stopped => panic!("nobody stopped it"),
        }
    }

    /// `rule` keeps `stays` and no rule keeps anything else, and `goes` is all that goes.
    fn keeps(&self, rule: LedgerReclaimRule, stays: &[u64], goes: &[u64]) {
        let plan = self.plan();
        assert_eq!(
            kept(&plan),
            BTreeMap::from([(rule, stays.len() as u64)]),
            "{plan:?}"
        );
        assert!(plan.unjudged.is_empty(), "{plan:?}");
        for sequence in stays {
            assert!(!plan.removes(*sequence), "{sequence} stays: {plan:?}");
        }
        for sequence in goes {
            assert!(plan.removes(*sequence), "{sequence} goes: {plan:?}");
        }
        assert_eq!(plan.remove.records, goes.len() as u64, "{plan:?}");
        assert!(plan.remove.bytes > 0, "{plan:?}");
    }
}

/// The records each rule keeps, of both classes together.
fn kept(plan: &LedgerReclaimPlan) -> BTreeMap<LedgerReclaimRule, u64> {
    let mut rules = BTreeMap::new();
    for kept in &plan.kept {
        *rules.entry(kept.rule).or_default() += kept.kept.records;
    }
    rules
}

#[test]
fn r1_k1_what_the_next_start_reads_back_to_stays() {
    // The three places the host gives: each of them alone draws the line at the second record.
    let mut book = Book::new();
    let (goes, stays) = (book.row(STEP, None), book.row(LOOK, None));
    let mut fixture = book.finish();
    let line = fixture.line;
    for place in 0..3 {
        let at = |own: usize| Some(if own == place { stays } else { line });
        fixture.inputs.starts = LedgerReclaimStarts {
            contained_settlement: at(0),
            planning_checkpoint: at(1),
            fact_snapshot: at(2),
            dump_waits: false,
        };
        fixture.keeps(LedgerReclaimRule::AfterStartLine, &[stays], &[goes]);
    }

    // The owner epochs: with seven starts before the last one, the line is the first record of the
    // owner before the last, however few of the owner records were read.
    let mut book = Book::new();
    let (mut steps, mut previous) = (Vec::new(), 0);
    for _ in 0..7 {
        let owner = book.owner();
        previous = book.observed(owner, AT_MS);
        book.start(AT_MS);
        steps.push(book.row(STEP, None));
        book.observed(owner, AT_MS);
    }
    let fixture = book.finish();
    assert_eq!(fixture.plan().start_line.owner_epochs, Some(previous));
    let (goes, stays) = steps.split_at(6);
    fixture.keeps(LedgerReclaimRule::AfterStartLine, stays, goes);
}

#[test]
fn r1_a_start_line_that_is_not_known_lets_nothing_go() {
    let nothing_goes = |fixture: &Fixture, records: u64| {
        let plan = fixture.plan();
        assert_eq!(plan.start_line.sequence, 1, "{plan:?}");
        assert_eq!(plan.remove, LedgerReclaimAmount::default(), "{plan:?}");
        assert_eq!(
            kept(&plan),
            BTreeMap::from([(LedgerReclaimRule::AfterStartLine, records)]),
            "{plan:?}"
        );
    };
    let mut book = Book::new();
    let steps = [book.row(STEP, None), book.row(LOOK, None)];
    let mut fixture = book.finish();
    let known = fixture.inputs.starts;
    for starts in [
        LedgerReclaimStarts {
            contained_settlement: None,
            ..known
        },
        LedgerReclaimStarts {
            planning_checkpoint: None,
            ..known
        },
        LedgerReclaimStarts {
            fact_snapshot: None,
            ..known
        },
        // All known, but a dump waits for the next start.
        LedgerReclaimStarts {
            dump_waits: true,
            ..known
        },
    ] {
        fixture.inputs.starts = starts;
        nothing_goes(&fixture, 2);
    }
    fixture.inputs.starts = known;
    assert!(steps.iter().all(|step| fixture.plan().removes(*step)));

    // No record names an owner.
    let mut book = Book::new();
    book.row(STEP, None);
    book.start(NOW_MS);
    let line = book.neutral(NOW_MS);
    nothing_goes(&book.laid(line), 1);

    // The frame index does not tell of the first record.
    let mut book = Book::new();
    book.row(STEP, None);
    book.sql.push(format!(
        "UPDATE ledger_frame_refs_extent SET from_sequence={}",
        encode(2)
    ));
    let fixture = book.finish();
    assert!(!fixture.plan().start_line.frame_index_whole);
    nothing_goes(&fixture, 1);
}

#[test]
fn r1_a_dump_that_waits_is_looked_for_where_a_start_imports_one_from() {
    let fixture = Book::new().finish();
    let root = fixture.root.path();
    let fallback = tempfile::tempdir().expect("the fallback folder");
    let limits = MaintenanceLimits::default();
    // The root taken for a stopped one, and taken for a copy of another.
    let waits = || {
        let deadline = limits.deadline().expect("deadline");
        let stopped = LedgerMaintenance::acquire(root, false, limits, deadline)
            .expect("the root of a closed writer");
        let of_stopped = stopped.dump_waits(Some(fallback.path()));
        stopped.close().expect("give the root back");
        let copy = LedgerMaintenance::acquire_copy(root, limits, deadline).expect("a copy's root");
        let of_copy = copy.dump_waits(Some(fallback.path()));
        copy.close().expect("give the copy back");
        [of_stopped, of_copy].map(|waits| waits.expect("its places can be looked at"))
    };
    assert_eq!(waits(), [false, false]);
    // In the fallback folder a dump is named by the path of the root it is of, which is not the copy's.
    let named_by_root = fallback_dump_path(
        fallback.path(),
        &root.canonicalize().expect("the root's path"),
    );
    std::fs::write(named_by_root, "").expect("a dump in the fallback folder");
    assert_eq!(waits(), [true, false]);
    std::fs::write(root.join(LEDGER_DUMP_FILE_NAME), "").expect("a dump in the root");
    assert_eq!(waits(), [true, true]);
}

#[test]
fn r1_k2_k3_what_the_index_and_the_projection_name_stays() {
    let mut book = Book::new();
    let (goes, stays) = (book.row(STEP, None), book.row(STEP, None));
    book.indexed(stays, "state");
    book.finish()
        .keeps(LedgerReclaimRule::NamedByIndex, &[stays], &[goes]);

    let mut book = Book::new();
    let (goes, stays) = (book.row(STEP, None), book.row(STEP, None));
    let mut fixture = book.finish();
    fixture.inputs.projection_sequences = BTreeSet::from([stays]);
    fixture.keeps(LedgerReclaimRule::NamedByProjection, &[stays], &[goes]);
}

/// How many runs each cause of an unfinished run keeps records of, and how many records.
fn unfinished(plan: &LedgerReclaimPlan) -> Vec<(LedgerReclaimUnfinished, u64, u64)> {
    plan.unfinished
        .iter()
        .map(|of_cause| (of_cause.cause, of_cause.runs, of_cause.kept.records))
        .collect()
}

/// The records `begun` of one step of `run`, and after them the end of a step of another action and an
/// observation.
fn run(book: &mut Book, run: &str, begun: &[&str]) -> (Vec<u64>, [u64; 2]) {
    let begun = begun
        .iter()
        .map(|kind| book.of_step(kind, run, &format!("{run}_press")))
        .collect();
    let end = book.of_step(STEP, run, &format!("{run}_other"));
    (begun, [end, book.row(LOOK, Some(run))])
}

/// The records of `run`, each of the step named beside it, and an observation; of those the ones that
/// may go: the starts and the ends of the steps, and the observation.
fn steps(book: &mut Book, run: &str, records: &[(&str, &str)]) -> Vec<u64> {
    let mut may_go = Vec::new();
    for (kind, step) in records {
        let sequence = book.of_step(kind, run, &format!("{run}_{step}"));
        if [STARTED, STEP].contains(kind) {
            may_go.push(sequence);
        }
    }
    may_go.push(book.row(LOOK, Some(run)));
    may_go
}

#[test]
fn r1_k4_a_run_that_did_not_finish_what_it_began_stays_whole() {
    let mut book = Book::new();
    let effect = [PRESS, DONE];

    // An effect without its completion.
    let (_, open_effect) = run(&mut book, "run_effect", &effect[..1]);
    book.ends("run_effect", "completed", None);
    // A dispatch that was admitted and never completed.
    let (_, open_dispatch) = run(&mut book, "run_dispatch", &["policy.dispatch_admitted"]);
    book.ends("run_dispatch", "completed", None);
    // An effect whose intent the index table still holds open.
    let (begun, open_intent) = run(&mut book, "run_intent", &effect);
    book.indexed(begun[0], "open");
    book.ends("run_intent", "completed", None);
    // Cut by a restart after it pressed something; the same, as the run index lists nothing of it; and
    // without any terminal.
    let (_, cut) = run(&mut book, "run_cut", &effect);
    book.ends("run_cut", "cancelled", Some(CUT));
    let (_, perhaps_cut) = run(&mut book, "run_perhaps", &effect);
    book.row("task.cancelled", Some("run_perhaps"));
    let (_, lost) = run(&mut book, "run_lost", &effect);

    // The same runs, with what they began finished or with nothing pressed.
    let (_, whole) = run(
        &mut book,
        "run_whole",
        &[
            effect[0],
            effect[1],
            "policy.dispatch_admitted",
            "policy.dispatch_completed",
        ],
    );
    book.ends("run_whole", "completed", None);
    let (_, stopped) = run(&mut book, "run_stopped", &effect);
    book.ends("run_stopped", "cancelled", Some(CANCELLED));
    let (_, idle) = run(&mut book, "run_idle", &[]);
    book.ends("run_idle", "cancelled", Some(CUT));
    let (_, gone) = run(&mut book, "run_gone", &[]);
    book.start(AT_MS);

    let fixture = book.finish();
    fixture.keeps(
        LedgerReclaimRule::UnfinishedRun,
        &[
            open_effect,
            open_dispatch,
            open_intent,
            cut,
            perhaps_cut,
            lost,
        ]
        .concat(),
        &[whole, stopped, idle, gone].concat(),
    );
    // The plan and the owner's page say how many runs each of the four keeps.
    let plan = fixture.plan();
    assert_eq!(
        unfinished(&plan),
        [
            (LedgerReclaimUnfinished::OpenEffect, 1, 2),
            (LedgerReclaimUnfinished::OpenDispatch, 1, 2),
            (LedgerReclaimUnfinished::OpenIntent, 1, 2),
            (LedgerReclaimUnfinished::Cut, 3, 6),
        ]
    );
    let out = tempfile::tempdir().expect("an empty folder");
    plan.write(out.path()).expect("the three files");
    let page = std::fs::read_to_string(out.path().join("plan.md")).expect("the owner's page");
    assert!(page.contains("做到一半被切断 3 次（6 条）"), "{page}");
}

#[test]
fn r1_k4_a_press_is_ended_by_a_later_record_of_its_own_step_alone() {
    let mut book = Book::new();
    // The run restarted the application, a completion nobody announced, and then pressed something
    // whose input failed: as many presses as completions, and the press has no end.
    let restarted = steps(
        &mut book,
        "run_restarted",
        &[
            (STARTED, "restart"),
            (DONE, "restart"),
            (STEP, "restart"),
            (STARTED, "tap"),
            (PRESS, "tap"),
        ],
    );
    book.ends("run_restarted", "failed", Some("capture_failed"));
    // Two presses of one step, each to be completed before the next: the second was not.
    let pressed_again = steps(
        &mut book,
        "run_pressed_again",
        &[
            (STARTED, "tap"),
            (PRESS, "tap"),
            (DONE, "tap"),
            (PRESS, "tap"),
        ],
    );
    book.ends("run_pressed_again", "failed", Some("capture_failed"));

    // A list scrolled three times: no completion follows, and the step ended.
    let scrolled = steps(
        &mut book,
        "run_scrolled",
        &[
            (STARTED, "scroll"),
            (PRESS, "scroll"),
            (PRESS, "scroll"),
            (PRESS, "scroll"),
            (STEP, "scroll"),
            (STARTED, "tap"),
            (PRESS, "tap"),
            (DONE, "tap"),
            (STEP, "tap"),
        ],
    );
    book.ends("run_scrolled", "completed", None);
    // Three things chosen with one completion; the run failed after it, before the step's end.
    let chosen = steps(
        &mut book,
        "run_chosen",
        &[
            (STARTED, "choose"),
            (PRESS, "choose"),
            (PRESS, "choose"),
            (PRESS, "choose"),
            (DONE, "choose"),
        ],
    );
    book.ends("run_chosen", "failed", Some("capture_failed"));

    let fixture = book.finish();
    fixture.keeps(
        LedgerReclaimRule::UnfinishedRun,
        &[restarted, pressed_again].concat(),
        &[scrolled, chosen].concat(),
    );
    assert_eq!(
        unfinished(&fixture.plan()),
        [(LedgerReclaimUnfinished::OpenEffect, 2, 6)]
    );
}

#[test]
fn r1_k4_a_run_cut_in_a_step_that_announced_no_press_stays_whole() {
    let mut book = Book::new();
    // A program of somebody else's was at work when the Runtime ended: no press is announced for it,
    // and no completion is written. The run has no terminal, or the one the next start wrote.
    let lost = steps(&mut book, "run_lost", &[(STARTED, "program")]);
    let cut = steps(&mut book, "run_cut", &[(STARTED, "program")]);
    book.ends("run_cut", "cancelled", Some(CUT));

    // The same step in a run that could say itself how it ended.
    let failed = steps(&mut book, "run_failed", &[(STARTED, "program")]);
    book.ends("run_failed", "failed", Some("capture_failed"));
    let stopped = steps(&mut book, "run_stopped", &[(STARTED, "program")]);
    book.ends("run_stopped", "cancelled", Some(CANCELLED));
    let done = steps(
        &mut book,
        "run_done",
        &[(STARTED, "program"), (DONE, "program"), (STEP, "program")],
    );
    book.ends("run_done", "completed", None);
    book.start(AT_MS);

    let fixture = book.finish();
    fixture.keeps(
        LedgerReclaimRule::UnfinishedRun,
        &[lost, cut].concat(),
        &[failed, stopped, done].concat(),
    );
    assert_eq!(
        unfinished(&fixture.plan()),
        [(LedgerReclaimUnfinished::Cut, 2, 4)]
    );
}

/// A ledger with a run whose frame is the file 1, one whose frame is the file 2, and three records of
/// no run: one that names the file 1, one that names its frame, and one that names neither.
struct Framed {
    fixture: Fixture,
    // Of the run of the file 1: its step, its observation, the same at Warning, and the capture.
    step: u64,
    look: u64,
    warning: u64,
    capture: u64,
    // The records of no run that name the frame.
    naming: [u64; 2],
    // Everything else.
    others: [u64; 3],
}

fn framed() -> Framed {
    let mut book = Book::new();
    let run = Some("run_framed");
    let (step, look, warning) = (
        book.row(STEP, run),
        book.row(LOOK, run),
        book.row(LOOK, run),
    );
    book.set(warning, "severity", "warning");
    let capture = book.row(CAPTURE, run);
    book.stored(capture, 1, run);
    book.ends("run_framed", "completed", None);

    let run = Some("run_other");
    let (other_step, other_capture) = (book.row(STEP, run), book.row(CAPTURE, run));
    book.stored(other_capture, 2, run);
    book.ends("run_other", "completed", None);

    let naming = [book.row(LOOK, None), book.row(LOOK, None)];
    book.names(naming[0], 1);
    book.sql.push(format!(
        "UPDATE ledger_links SET frame_id='frame_1' WHERE sequence={}",
        encode(naming[1])
    ));
    let free = book.row(LOOK, None);
    Framed {
        fixture: book.finish(),
        step,
        look,
        warning,
        capture,
        naming,
        others: [other_step, other_capture, free],
    }
}

#[test]
fn r1_k5_a_run_whose_frame_is_still_stored_stays_whole() {
    let mut framed = framed();
    framed.fixture.inputs.files.live_frames = BTreeSet::from([artifact(1)]);
    let [by_file, by_frame] = framed.naming;
    framed.fixture.keeps(
        LedgerReclaimRule::LiveFrame,
        &[
            framed.step,
            framed.look,
            framed.warning,
            framed.capture,
            by_file,
            by_frame,
        ],
        &framed.others,
    );

    // A frame of no run: its own record, and not another one's.
    let mut book = Book::new();
    let (goes, stays) = (book.row(CAPTURE, None), book.row(CAPTURE, None));
    book.stored(goes, 2, None);
    book.stored(stays, 1, None);
    let mut fixture = book.finish();
    fixture.inputs.files.live_frames = BTreeSet::from([artifact(1)]);
    fixture.keeps(LedgerReclaimRule::LiveFrame, &[stays], &[goes]);
}

#[test]
fn r1_k6_a_run_whose_frame_was_kept_keeps_its_steps_and_warnings() {
    let mut framed = framed();
    framed.fixture.inputs.files.kept_frames = BTreeSet::from([artifact(1)]);
    let [by_file, by_frame] = framed.naming;
    let [other_step, other_capture, free] = framed.others;
    framed.fixture.keeps(
        LedgerReclaimRule::KeptFrame,
        &[
            framed.step,
            framed.warning,
            framed.capture,
            by_file,
            by_frame,
        ],
        &[framed.look, other_step, other_capture, free],
    );
}

#[test]
fn r1_k7_what_the_lab_wrote_stays() {
    let mut book = Book::new();
    let (goes, stays) = (book.row(STEP, None), book.row(STEP, None));
    book.set(stays, "origin_source", "lab");
    book.finish()
        .keeps(LedgerReclaimRule::Lab, &[stays], &[goes]);
}

#[test]
fn r1_k8_the_first_summary_of_a_start_and_the_last_frame_of_a_failed_run_stay() {
    let mut book = Book::new();
    let failed = [CAPTURE, CAPTURE].map(|kind| book.row(kind, Some("run_failed")));
    book.ends("run_failed", "failed", Some("capture_failed"));
    let succeeded = book.row(CAPTURE, Some("run_succeeded"));
    book.ends("run_succeeded", "completed", None);
    book.finish().keeps(
        LedgerReclaimRule::LastNamed,
        &failed[1..],
        &[failed[0], succeeded],
    );

    // Two starts long gone, and two the next one may still settle, so far after the summaries of the
    // first two that its open does not read back over them.
    let mut book = Book::new();
    let (mut first, mut later) = (Vec::new(), Vec::new());
    let gone = [book.owner(), book.owner()];
    for owner in gone {
        first.push(book.measured(owner));
        book.start(AT_MS);
        later.push(book.measured(owner));
        later.push(book.measured(owner));
    }
    book.quiet(MAX_HISTORY_PAGE_ROWS + 8);
    book.observed(gone[1], AT_MS);
    let owner = book.owner();
    let line = book.observed(owner, AT_MS);
    book.start(AT_MS);
    let fixture = book.finish();
    assert_eq!(fixture.plan().start_line.sequence, line);
    fixture.keeps(LedgerReclaimRule::LastNamed, &first, &later);
}

#[test]
fn r1_k9_the_latest_fact_of_each_key_and_one_that_names_a_stored_file_stay() {
    let mut book = Book::new();
    let counter = [
        book.published("fixture_counter"),
        book.published("fixture_counter"),
    ];
    let dropped = [
        book.published("fixture_dropped"),
        book.invalidated("fixture_dropped"),
    ];
    let (with_file, latest) = (
        book.published("fixture_listed"),
        book.published("fixture_listed"),
    );
    book.names(with_file, 3);
    let mut fixture = book.finish();
    fixture.inputs.files.live_documents = BTreeSet::from([artifact(3)]);
    // Since R4 the publication of the key that was dropped stays beside its invalidation: each key
    // keeps the latest of both kinds, for the later of the two alone does not tell which one holds.
    fixture.keeps(
        LedgerReclaimRule::Fact,
        &[counter[1], dropped[0], dropped[1], with_file, latest],
        &[counter[0]],
    );
    // Without its file the older one of the two goes too.
    fixture.inputs.files.live_documents.clear();
    assert!(fixture.plan().removes(with_file));

    // From the first record after the steps' cutoff on no fact goes, whatever its own time; and the
    // latest one before it stays although a later one replaced it.
    let mut book = Book::new();
    let before = [(); 2].map(|()| book.published("fixture_late"));
    book.neutral(NOW_MS - DAY_MS);
    let after = [(); 2].map(|()| book.published("fixture_late"));
    let plan = book.finish().plan();
    assert_eq!(plan.fact_watermark, before[1]);
    assert!(plan.removes(before[0]), "{plan:?}");
    for fact in [before[1], after[0], after[1]] {
        assert!(!plan.removes(fact), "{fact}: {plan:?}");
    }
    assert_eq!(
        kept(&plan),
        BTreeMap::from([
            (LedgerReclaimRule::Fact, 1),
            (LedgerReclaimRule::TimeOutOfOrder, 2),
        ]),
        "{plan:?}"
    );
}

#[test]
fn r4_k9_a_publication_stays_before_the_late_invalidation_of_an_older_one() {
    let mut book = Book::new();
    let key = "fixture_overtaken";
    // An older pair of the key, and then: a reading, what invalidates it, the reading that replaced it,
    // and only after that one the record that the first is invalid.
    let (older, older_dropped) = (book.published(key), book.invalidated(key));
    let first = book.published(key);
    book.neutral(AT_MS);
    let (holds, first_dropped) = (book.published(key), book.invalidated(key));
    // Another key has only the one kind, so it keeps one.
    let other = [(); 2].map(|()| book.published("fixture_other"));
    let mut fixture = book.finish();
    fixture.keeps(
        LedgerReclaimRule::Fact,
        &[holds, first_dropped, other[1]],
        &[older, older_dropped, first, other[0]],
    );

    // A tombstone of the State names the older invalidation: it stays whatever came after it.
    fixture.inputs.projection_sequences = BTreeSet::from([older_dropped]);
    let plan = fixture.plan();
    assert!(!plan.removes(older_dropped), "{plan:?}");
    assert_eq!(
        kept(&plan),
        BTreeMap::from([
            (LedgerReclaimRule::NamedByProjection, 1),
            (LedgerReclaimRule::Fact, 3),
        ]),
        "{plan:?}"
    );
}

#[test]
fn r4_k9_of_several_of_each_kind_the_last_publication_and_the_last_invalidation_stay() {
    let mut book = Book::new();
    // One key whose last publication is followed by several invalidations, and one whose last
    // invalidation is followed by several publications.
    let (dropped, set) = ("fixture_dropped", "fixture_set");
    let of_dropped = [
        book.published(dropped),
        book.invalidated(dropped),
        book.published(dropped),
        book.published(dropped),
        book.invalidated(dropped),
        book.invalidated(dropped),
    ];
    let of_set = [
        book.published(set),
        book.invalidated(set),
        book.invalidated(set),
        book.published(set),
        book.published(set),
    ];
    book.finish().keeps(
        LedgerReclaimRule::Fact,
        &[of_dropped[3], of_dropped[5], of_set[2], of_set[4]],
        &[
            of_dropped[0],
            of_dropped[1],
            of_dropped[2],
            of_dropped[4],
            of_set[0],
            of_set[1],
            of_set[3],
        ],
    );
}

/// A ledger of facts as they are written, whose index rows are the writer's own, and what becomes of each
/// of its fact records, in the ledger's order.
struct EndedFacts {
    fixture: Fixture,
    /// The publications a start looks at, each between a trigger or the ledger's beginning and the end of
    /// another key that no later record of that key follows.
    looked_at: [u64; 2],
    /// The latest record of each key.
    by_index: [u64; 6],
    /// Besides, each key's last publication and last end.
    facts: [u64; 5],
    goes: [u64; 5],
}

/// Five keys end, and beside each end another key is published, which is published again later: without
/// the rule each of those but the last would go.
fn ended_facts() -> EndedFacts {
    const BESIDE: &str = "fixture_beside";
    let mut book = Book::new();
    // The trigger is there: of two publications after it the last is looked at, and none before it.
    let triggered = book.published("fixture_triggered");
    let trigger = book.neutral(AT_MS);
    let passed_over = book.published(BESIDE);
    let after_trigger = book.published(BESIDE);
    let triggered_end = book.ended("fixture_triggered", trigger, EventType::TaskCompleted);
    // There is none after it.
    let quiet = book.published("fixture_quiet");
    let before_trigger = book.published(BESIDE);
    let trigger = book.neutral(AT_MS);
    let quiet_end = book.ended("fixture_quiet", trigger, EventType::TaskCompleted);
    // The trigger is gone: the last one before the end is looked at.
    let lost = book.published("fixture_lost");
    let without_trigger = book.published(BESIDE);
    let lost_end = book.invalidated("fixture_lost");
    // An adjustment: none is looked at, also where one lies after its step.
    let adjusted = book.published("fixture_adjusted");
    let step = book.neutral(AT_MS);
    let beside_adjustment = book.published(BESIDE);
    let adjusted_end = book.ended("fixture_adjusted", step, EventType::TaskStepFinished);
    // A later reading of the key itself: its end is no latest record, and no start reads it.
    let replaced = book.published("fixture_replaced");
    let trigger = book.neutral(AT_MS);
    let beside_replaced = book.published(BESIDE);
    let replaced_end = book.ended("fixture_replaced", trigger, EventType::TaskCompleted);
    let again = book.published("fixture_replaced");
    let last = book.published(BESIDE);
    let line = book.starts_again();
    book.append();
    EndedFacts {
        fixture: book.closed(line),
        looked_at: [after_trigger, without_trigger],
        by_index: [
            triggered_end,
            quiet_end,
            lost_end,
            adjusted_end,
            again,
            last,
        ],
        facts: [triggered, quiet, lost, adjusted, replaced_end],
        goes: [
            passed_over,
            before_trigger,
            beside_adjustment,
            replaced,
            beside_replaced,
        ],
    }
}

#[test]
fn r4_k12_the_publication_a_start_looks_at_beside_the_end_of_a_fact_stays() {
    let ended = ended_facts();
    let fixture = &ended.fixture;
    let plan = fixture.plan();
    assert_eq!(
        kept(&plan),
        BTreeMap::from([
            (LedgerReclaimRule::NamedByIndex, 6),
            (LedgerReclaimRule::Fact, 5),
            (LedgerReclaimRule::LookedAtByStart, 2),
        ]),
        "{plan:?}"
    );
    assert!(plan.unjudged.is_empty(), "{plan:?}");
    for sequence in ended
        .looked_at
        .iter()
        .chain(&ended.by_index)
        .chain(&ended.facts)
    {
        assert!(!plan.removes(*sequence), "{sequence} stays: {plan:?}");
    }
    let gone = (1..=plan.head_sequence)
        .filter(|sequence| plan.removes(*sequence))
        .collect::<Vec<_>>();
    assert_eq!(gone, ended.goes, "{plan:?}");

    let out = tempfile::tempdir().expect("an empty folder");
    plan.write(out.path()).expect("the three files");
    let page = std::fs::read_to_string(out.path().join("plan.md")).expect("the owner's page");
    assert!(page.contains("启动时会看一眼的发布 2"), "{page}");

    // By rules before these something else goes than now, as the two did by those of version 3: a plan of
    // the version before, or of any other, is carried out no more.
    assert_eq!(plan.rule_version, 5);
    let before = tempfile::tempdir().expect("an empty folder");
    LedgerReclaimPlan {
        rule_version: 4,
        ..plan
    }
    .write(before.path())
    .expect("a plan by the rules before");
    let refused = LedgerReclaimPlan::read(before.path()).expect_err("other rules");
    assert_eq!(
        refused
            .outcome_values()
            .and_then(|outcome| outcome.value("field")),
        Some(&serde_json::json!("/plan/rule_version"))
    );

    // An end that does not decode hides which one a start looks at there.
    fixture
        .database
        .connection(DatabaseLocation::OpenExistingDatabase.location())
        .expect("the shared connection")
        .execute_batch(&format!(
            "UPDATE ledger_events SET canonical_record=X'00' WHERE sequence={}",
            encode(ended.by_index[0])
        ))
        .expect("damage the end of a fact");
    let refused = super::plan(&fixture.database, &fixture.inputs, |_| false)
        .expect_err("nothing tells what a start looks at");
    assert_eq!(
        (refused.code(), refused.operation()),
        ("invalid_sqlite_value", "ledger_reclaim_plan"),
        "{refused}"
    );
}

#[test]
fn r4_k12_what_the_load_of_a_start_reads_beside_the_latest_records_is_what_the_rule_keeps() {
    let ended = ended_facts();
    let fixture = &ended.fixture;
    let plan = fixture.plan();
    let limits = MaintenanceLimits::default();
    let ledger = LedgerMaintenance::acquire(
        fixture.root.path(),
        false,
        limits,
        limits.deadline().expect("deadline"),
    )
    .expect("the maintenance owner")
    .open_writer(Arc::clone(&fixture.database), OWNER.into())
    .expect("the ledger's writer");
    // What is read from here on is kept, as `ledger_observer.start_read_log_path` has it.
    fixture.database.keep_read_rows();
    let loaded = ledger
        .tagged_state(&["instance_facts/"])
        .expect("what a start loads of the facts");
    let read = Bits(
        fixture
            .database
            .read_rows()
            .expect("the rows read are kept"),
    );
    ledger.close().expect("close the writer");

    let latest = loaded
        .records
        .iter()
        .map(|record| record.event.sequence())
        .collect::<BTreeSet<_>>();
    assert_eq!(latest, BTreeSet::from(ended.by_index));
    let looked_at = read
        .each()
        .filter(|sequence| !latest.contains(sequence))
        .collect::<Vec<_>>();
    assert_eq!(looked_at, ended.looked_at, "{plan:?}");
    assert!(
        read.each().all(|sequence| !plan.removes(sequence)),
        "nothing it reads goes: {plan:?}"
    );
    assert_eq!(
        kept(&plan).get(&LedgerReclaimRule::LookedAtByStart),
        Some(&(looked_at.len() as u64)),
        "and the rule keeps nothing else: {plan:?}"
    );
}

#[test]
fn r1_k10_what_a_hold_covers_stays_with_its_run() {
    let mut book = Book::new();
    let held = [STEP, LOOK].map(|kind| book.row(kind, Some("run_held")));
    book.ends("run_held", "completed", None);
    let other = book.row(STEP, Some("run_other"));
    book.ends("run_other", "completed", None);
    let free = [book.row(STEP, None), book.row(STEP, None)];
    let mut fixture = book.finish();
    let hold = |instance_id, from_sequence, to_sequence| LedgerReclaimHold {
        name: Some("fixture".to_owned()),
        held: LedgerHeld::Range {
            instance_id,
            from_sequence,
            to_sequence,
            // No time at all: by its records alone.
            from_unix_ms: 1,
            to_unix_ms: 0,
        },
    };
    // One record of the run is enough to keep it whole.
    fixture.inputs.holds = vec![hold(None, held[0], held[0]), hold(None, free[0], free[0])];
    fixture.keeps(
        LedgerReclaimRule::Held,
        &[held[0], held[1], free[0]],
        &[other, free[1]],
    );
    // A hold of an instance covers that instance's records and those of none.
    fixture.inputs.holds = vec![hold(Some(instance(INSTANCE)), held[0], held[1])];
    fixture.keeps(LedgerReclaimRule::Held, &held, &[other, free[0], free[1]]);
    fixture.inputs.holds = vec![hold(Some(instance(OTHER_INSTANCE)), held[0], free[0])];
    fixture.keeps(
        LedgerReclaimRule::Held,
        &[free[0]],
        &[held[0], held[1], other, free[1]],
    );
}

#[test]
fn r4_what_a_mark_of_the_runtime_holds_stays() {
    const HELD: &str = "run_000000000000000000000000000000c1";
    const TIMED: &str = "run_000000000000000000000000000000c2";
    const OTHER: &str = "run_000000000000000000000000000000c3";
    let mut book = Book::new();
    let rows = [HELD, TIMED, OTHER].map(|run| {
        let rows = [STEP, LOOK].map(|kind| book.row(kind, Some(run)));
        book.ends(run, "completed", None);
        rows
    });
    let [held, timed, other] = rows;
    let free = [book.row(STEP, None), book.row(STEP, None)];
    // One record of the second run, and one of no run, are of the hour that is held.
    for row in [timed[1], free[0]] {
        book.at(row, AT_MS + 7_200_000);
    }
    // Later than that hour, so that nothing stands after the latest time.
    book.at(free[1], AT_MS + 10_800_000);
    let mut fixture = book.finish();
    let run = LedgerReclaimHold {
        name: Some("fixture-run".to_owned()),
        held: LedgerHeld::Run {
            run_id: identifier(HELD).expect("a run id"),
        },
    };
    fixture.inputs.holds = vec![run.clone()];
    fixture.keeps(
        LedgerReclaimRule::Held,
        &held,
        &[timed[0], timed[1], other[0], other[1], free[0], free[1]],
    );
    // By its time alone: of a mark that does not read whole, whose records are not told.
    let hour = |instance_id| LedgerReclaimHold {
        name: None,
        held: LedgerHeld::Range {
            instance_id,
            from_sequence: 1,
            to_sequence: 0,
            from_unix_ms: AT_MS + 3_600_000,
            to_unix_ms: AT_MS + 7_200_000,
        },
    };
    fixture.inputs.holds = vec![run.clone(), hour(None)];
    fixture.keeps(
        LedgerReclaimRule::Held,
        &[held[0], held[1], timed[0], timed[1], free[0]],
        &[other[0], other[1], free[1]],
    );
    // Of another application only what names none.
    fixture.inputs.holds = vec![hour(Some(instance(OTHER_INSTANCE)))];
    fixture.keeps(
        LedgerReclaimRule::Held,
        &free[..1],
        &[
            held[0], held[1], timed[0], timed[1], other[0], other[1], free[1],
        ],
    );

    // The owner's page names both, and the plan is read back with them.
    fixture.inputs.holds = vec![run, hour(None)];
    let plan = fixture.plan();
    let out = tempfile::tempdir().expect("an empty folder");
    let plan_sha256 = plan.write(out.path()).expect("the three files");
    let page = std::fs::read_to_string(out.path().join("plan.md")).expect("the owner's page");
    assert!(page.contains("- fixture-run：一次任务"), "{page}");
    assert!(page.contains("- 读不全的一处，按能读出的留：从 "), "{page}");
    assert_eq!(
        LedgerReclaimPlan::read(out.path()).expect("the plan read back"),
        (plan_sha256, plan)
    );
}

#[test]
fn r1_k11_the_only_trace_of_a_run_cut_before_its_admission_stays() {
    const ENTRY: &str = "task.entry_preflight";
    let mut book = Book::new();
    let unlisted = [ENTRY, ENTRY].map(|kind| book.row(kind, Some("run_unlisted")));
    book.row("task.requested", Some("run_admitted"));
    let admitted = book.row(ENTRY, Some("run_admitted"));
    let ended = book.row(ENTRY, Some("run_ended"));
    book.ends("run_ended", "failed", Some("capture_failed"));
    book.start(AT_MS);
    book.finish().keeps(
        LedgerReclaimRule::FirstEntry,
        &unlisted[..1],
        &[unlisted[1], admitted, ended],
    );
}

#[test]
fn r1_a_failed_tasks_terminal_goes_at_no_cutoff() {
    let mut book = Book::new();
    let (mut terminals, mut steps) = (Vec::new(), Vec::new());
    for (run, severity) in [("run_low", "info"), ("run_high", "error")] {
        steps.push(book.row(STEP, Some(run)));
        let terminal = book.ends(run, "failed", Some("capture_failed"));
        book.set(terminal, "severity", severity);
        terminals.push(terminal);
    }
    let mut fixture = book.finish();
    for cutoff in [0, AT_MS, NOW_MS, u64::MAX] {
        fixture.inputs.cutoffs = LedgerReclaimCutoffs {
            observations_before_unix_ms: cutoff,
            steps_before_unix_ms: cutoff,
            evidence_before_unix_ms: cutoff,
        };
        let plan = fixture.plan();
        for terminal in &terminals {
            assert!(!plan.removes(*terminal), "at {cutoff}: {plan:?}");
        }
        for step in &steps {
            assert_eq!(plan.removes(*step), cutoff > AT_MS, "at {cutoff}: {plan:?}");
        }
        let failed = plan
            .kinds
            .iter()
            .filter(|kind| kind.event_type == "task.failed")
            .collect::<Vec<_>>();
        assert_eq!(failed.len(), 2, "below Warning and above: {plan:?}");
        for kind in failed {
            assert_eq!(kind.class, LedgerReclaimClass::NeverReclaimed);
            assert_eq!(
                (kind.total.records, kind.remove),
                (1, LedgerReclaimAmount::default())
            );
        }
    }
}

#[test]
fn r1_a_record_goes_by_the_end_of_its_run_and_by_how_it_ended() {
    // The records are in the order of their times, as a clock that is never set back writes them.
    let mut book = Book::new();
    let (mut stays, mut goes) = (Vec::new(), Vec::new());
    // Old records of a run that ends ten days ago (below): an observation's seven days are over, a
    // step's thirty are not.
    stays.push(book.row(STEP, Some("run_recent")));
    goes.push(book.row(LOOK, Some("run_recent")));
    // A run that ended long ago, and one without an end, which counts from the next start: that was
    // just now.
    book.ends("run_ended", "completed", None);
    let lost = book.row(STEP, Some("run_lost"));
    stays.push(lost);
    // Sixty days old: over for a step, not for evidence.
    for (run, kind, severity, over) in [
        (None, STEP, "info", true),
        (None, STEP, "warning", false),
        (None, LOOK, "error", false),
        (Some("run_good"), STEP, "info", true),
        (Some("run_bad"), STEP, "info", false),
        (Some("run_bad"), LOOK, "info", true),
    ] {
        let row = book.row(kind, run);
        book.set(row, "severity", severity);
        book.at(row, NOW_MS - 60 * DAY_MS);
        let side = if over { &mut goes } else { &mut stays };
        side.push(row);
    }
    for (run, kind) in [("run_good", "completed"), ("run_bad", "failed")] {
        let end = book.ends(run, kind, None);
        book.at(end, NOW_MS - 60 * DAY_MS);
    }
    // The cutoff itself is not before it.
    let (before, at) = (book.row(STEP, None), book.row(STEP, None));
    book.at(before, NOW_MS - 30 * DAY_MS - 1);
    book.at(at, NOW_MS - 30 * DAY_MS);
    goes.push(before);
    stays.push(at);
    let end = book.ends("run_recent", "completed", None);
    book.at(end, NOW_MS - 10 * DAY_MS);
    // A record written after the end of its run counts from its own time.
    let late = book.row(STEP, Some("run_ended"));
    book.at(late, NOW_MS - DAY_MS);
    stays.push(late);

    let fixture = book.finish();
    fixture.keeps(LedgerReclaimRule::WithinLookBack, &stays, &goes);
    assert_eq!(
        fixture.plan().cutoff_lines,
        LedgerReclaimLines {
            observations_before_sequence: late,
            steps_before_sequence: at,
            // The first of the sixty days old ones.
            evidence_before_sequence: lost + 1,
        }
    );
}

#[test]
fn r1_an_old_time_after_a_newer_record_has_outlived_no_look_back() {
    let mut book = Book::new();
    let goes = [book.row(STEP, None), book.row(STEP, Some("run_old"))];
    book.ends("run_old", "completed", None);
    // Written before the clock was set back, as the ones above; but of a run that ends after that, and
    // of one without an end, whose next start comes after it.
    let mut stays = vec![
        book.row(STEP, Some("run_over")),
        book.row(LOOK, Some("run_lost")),
    ];
    // One record with the right time, and from here on the clock names an old one again.
    let newer = book.neutral(NOW_MS - DAY_MS);
    book.ends("run_over", "completed", None);
    book.start(AT_MS);
    stays.extend([STEP, LOOK].map(|kind| book.row(kind, None)));

    let fixture = book.finish();
    fixture.keeps(LedgerReclaimRule::TimeOutOfOrder, &stays, &goes);
    assert_eq!(
        fixture.plan().cutoff_lines,
        LedgerReclaimLines {
            observations_before_sequence: newer,
            steps_before_sequence: newer,
            evidence_before_sequence: newer,
        }
    );
}

#[test]
fn r4_old_times_after_a_gap_as_long_as_the_look_back_have_outlived_none() {
    // The machine was off for longer than the two shorter look-backs, and came up with its clock reset:
    // the stretch it then wrote names a time of long ago, and no record within those look-backs stands
    // before it.
    let mut book = Book::new();
    let goes = [book.row(STEP, None), book.row(LOOK, None)];
    let last = book.neutral(NOW_MS - 31 * DAY_MS);
    let stretch = [STEP, LOOK].map(|kind| book.row(kind, None));
    for row in stretch {
        book.at(row, AT_MS + DAY_MS);
    }
    let fixture = book.finish();
    fixture.keeps(LedgerReclaimRule::TimeOutOfOrder, &stretch, &goes);
    assert_eq!(
        fixture.plan().cutoff_lines,
        LedgerReclaimLines {
            observations_before_sequence: last + 1,
            steps_before_sequence: last + 1,
            evidence_before_sequence: last,
        }
    );
}

#[test]
fn r4_a_run_whose_every_open_press_was_made_is_kept_and_counted_apart() {
    const INPUT: &str = "input.committed";
    let mut book = Book::new();
    // A list scrolled to its end without the thing looked for: each press was made, and the run ends
    // without the end of its step.
    let looked_through = steps(
        &mut book,
        "run_looked_through",
        &[
            (STARTED, "scroll"),
            (PRESS, "scroll"),
            (INPUT, "first_input"),
            (PRESS, "scroll"),
            (INPUT, "second_input"),
        ],
    );
    book.ends("run_looked_through", "failed", Some("capture_failed"));
    // The same, but of the last press nothing says that it was made.
    let in_doubt = steps(
        &mut book,
        "run_in_doubt",
        &[
            (STARTED, "scroll"),
            (PRESS, "scroll"),
            (INPUT, "first_input"),
            (PRESS, "scroll"),
        ],
    );
    book.ends("run_in_doubt", "failed", Some("capture_failed"));
    // An input after the press of another step says nothing of the first one's.
    let of_another = steps(
        &mut book,
        "run_of_another",
        &[
            (STARTED, "tap"),
            (PRESS, "tap"),
            (STARTED, "other"),
            (PRESS, "other"),
            (INPUT, "other_input"),
            (DONE, "other"),
        ],
    );
    book.ends("run_of_another", "failed", Some("capture_failed"));
    let free = book.row(STEP, None);
    let fixture = book.finish();
    fixture.keeps(
        LedgerReclaimRule::UnfinishedRun,
        &[looked_through, in_doubt, of_another].concat(),
        &[free],
    );
    assert_eq!(
        unfinished(&fixture.plan()),
        [
            (LedgerReclaimUnfinished::OpenEffect, 2, 5),
            (LedgerReclaimUnfinished::MadeEffect, 1, 2),
        ]
    );
}

#[test]
fn r1_what_cannot_be_judged_stays_and_is_counted() {
    let mut book = Book::new();
    let goes = book.row(STEP, None);
    let odd_type = book.row("fixture.unheard_of", None);
    let odd_severity = book.row(STEP, None);
    book.set(odd_severity, "severity", "unheard_of");
    let unlinked = book.row(STEP, None);
    book.sql.push(format!(
        "DELETE FROM ledger_links WHERE sequence={}",
        encode(unlinked)
    ));
    let unread = book.published("fixture_unread");
    book.sql.push(format!(
        "UPDATE ledger_events SET canonical_record=X'00' WHERE sequence={}",
        encode(unread)
    ));
    let plan = book.finish().plan();

    assert!(plan.removes(goes), "{plan:?}");
    for sequence in [odd_type, odd_severity, unlinked, unread] {
        assert!(!plan.removes(sequence), "{sequence}: {plan:?}");
    }
    assert!(plan.kept.is_empty(), "{plan:?}");
    assert_eq!(
        plan.unjudged
            .iter()
            .map(|unjudged| (unjudged.class, unjudged.cause, unjudged.kept.records))
            .collect::<Vec<_>>(),
        [
            (
                LedgerReclaimClass::Steps,
                LedgerReclaimUndecided::SeverityUnknown,
                1
            ),
            (
                LedgerReclaimClass::Steps,
                LedgerReclaimUndecided::LinkRowMissing,
                1
            ),
            (
                LedgerReclaimClass::Steps,
                LedgerReclaimUndecided::RecordUnreadable,
                1
            ),
            (
                LedgerReclaimClass::Unknown,
                LedgerReclaimUndecided::TypeUnknown,
                1
            ),
        ]
    );
    assert_eq!(plan.undecided.records, 4);
}

#[test]
fn r1_a_missing_link_row_that_hides_what_a_run_began_refuses_the_plan() {
    for kind in [PRESS, "policy.dispatch_admitted", "task.failed", STARTED] {
        let mut book = Book::new();
        book.row(STEP, Some("run_fixture"));
        let hidden = book.row(kind, Some("run_fixture"));
        book.sql.push(format!(
            "DELETE FROM ledger_links WHERE sequence={}",
            encode(hidden)
        ));
        let fixture = book.finish();
        let refused = super::plan(&fixture.database, &fixture.inputs, |_| false)
            .expect_err("nothing tells whose record it was");
        assert_eq!(
            (refused.code(), refused.operation()),
            ("ledger_index_mismatch", "verify_sqlite_relations"),
            "{kind}"
        );
    }
}

#[test]
fn r1_two_plans_of_a_ledger_are_the_same_bytes_and_say_what_the_bits_say() {
    let mut framed = framed();
    framed.fixture.inputs.files.live_frames = BTreeSet::from([artifact(1)]);
    let out = [(); 2].map(|()| tempfile::tempdir().expect("an empty folder"));
    let plans = out.each_ref().map(|out| {
        let plan = framed.fixture.plan();
        let sha256 = plan.write(out.path()).expect("the three files");
        (plan, sha256)
    });
    assert_eq!(plans[0], plans[1]);
    let files = out.each_ref().map(|out| {
        ["plan.json", "plan.md", "plan.bits"]
            .map(|name| std::fs::read(out.path().join(name)).expect("a file of the plan"))
    });
    assert_eq!(files[0], files[1]);

    let (plan, sha256) = &plans[0];
    let [json, page, bits] = &files[0];
    let stored: serde_json::Value = serde_json::from_slice(json).expect("plan.json");
    assert_eq!(stored["schema"], LEDGER_RECLAIM_PLAN_SCHEMA);
    assert_eq!(stored["plan_sha256"], sha256.as_str());
    assert_eq!(stored["plan"]["bits"]["sha256"], digest(bits));
    assert_eq!(stored["plan"]["remove"]["records"], 3);
    assert_eq!(
        *sha256,
        digest(&serde_json::to_vec(plan).expect("the plan alone"))
    );
    assert!(
        String::from_utf8_lossy(page).contains(sha256.as_str()),
        "the owner's page names the plan"
    );
    assert_eq!(bits.len() as u64, plan.head_sequence.div_ceil(8));
    let set = (1..=plan.head_sequence)
        .filter(|sequence| {
            let at = usize::try_from(sequence - 1).expect("a small ledger");
            bits[at / 8] & (1 << (at % 8)) != 0
        })
        .collect::<Vec<_>>();
    assert_eq!(set, framed.fixtures_that_go());
    assert!(!plan.removes(0) && !plan.removes(plan.head_sequence + 1));

    // A plan is never written over another one.
    let refused = plan
        .write(out[0].path())
        .expect_err("the folder holds a plan");
    assert_eq!(refused.code(), "ledger_io");
    assert_eq!(refused.operation(), "write_ledger_reclaim_plan");
}

impl Framed {
    /// What goes while the file 1 is in the live store, in the ledger's order.
    fn fixtures_that_go(&self) -> Vec<u64> {
        let mut goes = self.others.to_vec();
        goes.sort_unstable();
        goes
    }
}

#[test]
fn r1_whoever_asks_can_stop_the_plan() {
    let mut framed = framed();
    framed.fixture.inputs.files.live_frames = BTreeSet::from([artifact(1)]);
    let stopped = |look: fn(LedgerReclaimProgress) -> bool| {
        super::plan(&framed.fixture.database, &framed.fixture.inputs, look).expect("an answer")
    };
    assert_eq!(stopped(|_| true), LedgerReclaimAnswer::Stopped);
    assert_eq!(
        stopped(|progress| progress.pass == LedgerReclaimPass::Named),
        LedgerReclaimAnswer::Stopped
    );
    // The connection is as it was: the next plan is whole.
    assert_eq!(framed.fixture.plan().remove.records, 3);
}

#[test]
fn r1_every_statement_of_the_plan_passes_the_plan_rule() {
    for sql in STATEMENTS {
        let check = check_plan(sql);
        assert!(check.violations.is_empty(), "{sql}: {check:?}");
        assert!(
            !check.plan.iter().any(|step| step.contains("TEMP B-TREE")),
            "nothing is sorted: {sql}: {check:?}"
        );
    }
}

#[test]
fn r1_a_list_of_files_is_read_by_their_folders_and_names() {
    let list = format!(
        "\u{feff}artifacts/00/{}.png\r\nartifacts\\01\\{}.json\r\n\r\nkept/2026-01-02/leaf/101112-131_{}.png\nkept/.moves\nartifacts/02/notes.txt\n",
        artifact_text(1),
        artifact_text(2),
        artifact_text(3)
    );
    assert_eq!(
        LedgerReclaimFiles::of_list(&list),
        Ok(LedgerReclaimFiles {
            live_frames: BTreeSet::from([artifact(1)]),
            live_documents: BTreeSet::from([artifact(2)]),
            kept_frames: BTreeSet::from([artifact(3)]),
            unrecognized: 2,
            listed: 5,
        })
    );
    // A path of another folder, or none: the list is not one of these two folders.
    assert_eq!(
        LedgerReclaimFiles::of_list("artifacts/00/a.png\nledger/writer.lock\n"),
        Err(2)
    );
    assert_eq!(LedgerReclaimFiles::of_list("notes.txt"), Err(1));
}
