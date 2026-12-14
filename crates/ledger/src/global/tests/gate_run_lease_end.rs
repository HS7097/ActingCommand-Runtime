// SPDX-License-Identifier: AGPL-3.0-only

// RUN-LEASE-END (O1, the frame cleaner's half): a run of the current owner epoch whose lease
// ended without a terminal is no open run. On a real formal root with the case fixture of
// `gate_ln7.rs`, one instance: a run whose lease was granted, that captured one frame and has no
// capture summary and no terminal, then three run-less frames of the instance captured after it,
// marked as a similar burst (the middle one an interior near-duplicate), read two days later:
// - its lease released by the run's own records, or expired by records that link the lease and
//   not the run: statement W names no open run, and the later frames are settled as if the run
//   had ended: the first and the last removed at their 1-day age, the middle one removed as a
//   duplicate;
// - its lease still held: W names the run, with its instance and its first frame's time, and
//   the later frames are held (running);
// - its terminal committed while its lease is still held: W names no open run and the later
//   frames are settled, as before.
// In every case the full view (the reference of `ledger-maintenance verify`) classes each later
// frame as the query does, with the query's action.

use super::gate_ln7::{
    Corpus, DAY_MS, RunLinks, SWITCHES, T0, at, expected_action, query_decisions,
};
use super::missing_material::{formal_root, material_store};
use crate::global::{
    FrameQueryAction, FrameQueryOutcome, FrameRetentionClass, FrameRetentionView, KeptFrameFolder,
    LiveFrameAnswer, OpenRun,
};
use crate::{GlobalLedger, GlobalLedgerEvidenceConfig};
use actingcommand_contract::{
    ArtifactId, AuditInput, EffectDisposition, EventAction, EventActor, EventOrigin, EventSeverity,
    EventSource, InstanceId, LeasePayloadDraft, OriginModule, RunId, TaskPayloadDraft,
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// The later frames are read two days after the last of them (`at(102)`): past their settle age
/// and their 1-day due time.
const NOW: u64 = T0 + 102_000 + 2 * DAY_MS;

/// A frame's class and action.
type Decision = (FrameRetentionClass, FrameQueryAction);

fn scheduler() -> EventOrigin {
    EventOrigin::new(
        EventSource::Scheduler,
        OriginModule::Scheduler,
        EventActor::Scheduler,
    )
}

fn runtime() -> EventOrigin {
    EventOrigin::new(
        EventSource::Runtime,
        OriginModule::Runtime,
        EventActor::Runtime,
    )
}

/// How the run under test stands at the read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    /// Its lease released, by a record of the run's own links (a boundary failure's lease end).
    Released,
    /// Its lease expired, by a record that links the lease and not the run (the sweep's).
    Expired,
    /// Its lease still held.
    Held,
    /// Its capture summary and its terminal committed, its lease still held.
    Terminal,
}

/// What one case reads: W's open runs, the run under test, the query's answers for the later
/// frames, the full view and the later frames in capture order.
struct Case {
    open: Vec<OpenRun>,
    run: RunId,
    instance: InstanceId,
    first_at: u64,
    decided: BTreeMap<ArtifactId, (LiveFrameAnswer, Option<KeptFrameFolder>)>,
    view: FrameRetentionView,
    later: [ArtifactId; 3],
}

fn case(end: End) -> Case {
    let root = tempfile::tempdir().expect("root");
    let (_database, ledger) = formal_root(root.path());
    let artifacts = material_store(root.path());
    let corpus = Corpus::new(&ledger, &artifacts);
    corpus.start(at(0));
    corpus.owner_recorded(at(1));
    // The run under test: its lease granted, its start and one frame, every record of the run
    // linking its lease, as the Runtime's records of a run do.
    let lease = corpus.ids.mint_lease_id().expect("lease");
    let id = corpus.ids.mint_run_id().expect("run");
    let correlation = corpus.correlation();
    let links = corpus
        .scoped_in(corpus.request(), correlation)
        .with_task_id(corpus.ids.mint_task_id().expect("task"))
        .with_run_id(id)
        .with_lease_id(lease);
    corpus.append(
        at(10),
        EventSeverity::Info,
        scheduler(),
        links
            .clone()
            .with_action_id(corpus.ids.mint_action_id().expect("action")),
        LeasePayloadDraft::granted(
            EventAction::LeaseAcquire,
            EffectDisposition::Performed,
            AuditInput::new(),
        )
        .into(),
    );
    corpus.append(
        at(10),
        EventSeverity::Info,
        runtime(),
        links.clone(),
        TaskPayloadDraft::started(EventAction::RuntimeTaskRun, AuditInput::new()).into(),
    );
    let run = RunLinks {
        id,
        links,
        correlation,
    };
    let own = corpus.run_frame(&run, at(11));
    match end {
        End::Released => {
            corpus.append(
                at(20),
                EventSeverity::Info,
                scheduler(),
                run.links
                    .clone()
                    .with_action_id(corpus.ids.mint_action_id().expect("action")),
                LeasePayloadDraft::released(
                    EventAction::LeaseRelease,
                    EffectDisposition::Performed,
                    AuditInput::new(),
                )
                .into(),
            );
        }
        End::Expired => {
            corpus.append(
                at(20),
                EventSeverity::Info,
                scheduler(),
                corpus
                    .scoped()
                    .with_lease_id(lease)
                    .with_action_id(corpus.ids.mint_action_id().expect("action")),
                LeasePayloadDraft::expired(
                    EventAction::LeaseExpire,
                    EffectDisposition::Performed,
                    AuditInput::new(),
                )
                .into(),
            );
        }
        End::Held => {}
        End::Terminal => corpus.close(&run.links, &[&own], at(20)),
    }
    // Three run-less frames of the instance after it, a similar burst: the middle one is an
    // interior near-duplicate.
    let later = [
        corpus.observe(at(100)),
        corpus.observe(at(101)),
        corpus.observe(at(102)),
    ];
    corpus.marker(&later[0], &later[1], at(101));
    corpus.marker(&later[1], &later[2], at(102));

    let mut query = ledger
        .frame_query(Arc::new(|| false))
        .expect("the writer's frame query");
    let FrameQueryOutcome::Answered { value: waits, .. } = query.waits().expect("statement W")
    else {
        panic!("statement W answered nothing");
    };
    drop(query);
    let later = later.map(|frame| frame.id());
    let live = later.iter().copied().collect::<BTreeSet<_>>();
    let decided = query_decisions(&ledger, &live, NOW);
    let instance = *corpus.instance.transport();
    ledger.close().expect("close the writer");
    let view = GlobalLedger::open_evidence(
        GlobalLedgerEvidenceConfig::new(root.path()).sqlite_material_not_read(),
        |_| None,
    )
    .expect("the whole opening")
    .frame_retention_view(NOW, SWITCHES)
    .expect("the full view");
    Case {
        open: waits.open_runs().to_vec(),
        run: *run.id.transport(),
        instance,
        first_at: own.reference.created_at_unix_ms,
        decided,
        view,
        later,
    }
}

impl Case {
    /// The query's class and action for `frame`, and the full view's class and its action.
    fn answers(&self, frame: ArtifactId) -> (Decision, Decision) {
        let (answer, _) = self
            .decided
            .get(&frame)
            .expect("the query answers every later frame");
        let reference = self
            .view
            .frames
            .iter()
            .find(|candidate| candidate.reference.artifact_id == frame)
            .expect("the full view lists every later frame");
        (
            (answer.class, answer.action),
            (reference.class, expected_action(reference, NOW)),
        )
    }

    /// The later frames are settled as if the run had ended, by the query and the full view
    /// alike.
    fn assert_settled(&self, row: &str) {
        assert!(self.open.is_empty(), "{row}: no open run: {:?}", self.open);
        for (index, expected) in [
            (FrameRetentionClass::Default, FrameQueryAction::Remove),
            (
                FrameRetentionClass::Duplicate,
                FrameQueryAction::RemoveDuplicate,
            ),
            (FrameRetentionClass::Default, FrameQueryAction::Remove),
        ]
        .into_iter()
        .enumerate()
        {
            let (query, reference) = self.answers(self.later[index]);
            assert_eq!(query, expected, "{row}: the query, later frame {index}");
            assert_eq!(
                reference, expected,
                "{row}: the full view, later frame {index}"
            );
        }
    }
}

#[test]
fn run_lease_end_t1_a_run_whose_lease_was_released_without_a_terminal_holds_no_later_frame() {
    case(End::Released).assert_settled("released");
}

#[test]
fn run_lease_end_t2_a_run_whose_lease_expired_without_a_terminal_holds_no_later_frame() {
    case(End::Expired).assert_settled("expired");
}

#[test]
fn run_lease_end_t3_a_run_whose_lease_is_still_held_holds_its_instances_later_frames() {
    let held = case(End::Held);
    let [open] = held.open.as_slice() else {
        panic!("one open run: {:?}", held.open);
    };
    assert_eq!(open.run_id, held.run);
    assert_eq!(open.instance_id, Some(held.instance));
    assert_eq!(open.first_at_unix_ms, held.first_at);
    for (index, frame) in held.later.iter().enumerate() {
        let running = (FrameRetentionClass::Running, FrameQueryAction::Running);
        assert_eq!(
            held.answers(*frame),
            (running, running),
            "later frame {index} is held by the query and the full view"
        );
    }
}

#[test]
fn run_lease_end_t4_a_run_with_its_terminal_and_its_lease_held_holds_nothing_as_before() {
    case(End::Terminal).assert_settled("terminal");
}
