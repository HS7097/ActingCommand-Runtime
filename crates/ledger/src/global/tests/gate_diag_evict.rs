// SPDX-License-Identifier: AGPL-3.0-only

// The diagnostic JSON objects of ended runs (`contracts/ledger-store.md`, "Frame cleaner"), the
// ledger's half: statement D on a real formal root. Of one diagnostic JSON object per case, it
// answers `remove` only when every condition holds: a `diagnostic.json` with its
// `artifact.verified` row and a run link, whose run ended (by its semantic terminal, or by a start
// after its first record), outside every Lab scope, named by no `published_artifact` (or
// `summary_pin`) index row, and at least the age old by its ingestion time. Each condition that
// does not hold keeps the object: a run still open (`running`), a run with a Lab use in its
// correlation (`keep_lab`), a published object (`keep_referenced`), an object younger than the
// age (`keep`, one millisecond short of it; a longer age keeps the old one too); a diagnostic
// without a run, a capture frame and an artifact this ledger does not know give no row. The
// cleaner's authenticated read of a diagnostic's own `artifact.verified` record names its
// reference, and names nothing for a capture frame. A run's end by its terminals is statement
// L's: a debug package's run by any terminal, any other run only by a semantic one (or by a
// start after its first record); a Lab use in the run's request scope alone keeps its object as
// one in its correlation does; and a capture summary pins capture frames only, so no `summary_pin`
// row names a diagnostic.

use super::gate_ln7::{Corpus, DAY_MS, Frame, RunLinks, at};
use super::missing_material::{formal_root, material_store};
use crate::global::{DiagnosticQueryAction, FrameQueryOutcome, GlobalLedger};
use actingcommand_contract::{
    ArtifactId, AuditInput, CapturePinnedEvidence, EffectDisposition, EventAction, EventActor,
    EventLinksDraft, EventOrigin, EventSeverity, EventSource, IdentifierIssuer, IssuedRequestId,
    OriginModule, PinnedFrameReason, TaskPayloadDraft,
};
use std::collections::BTreeMap;
use std::sync::Arc;

/// The age the cases are judged at: three days.
const AGE_MS: u64 = 3 * DAY_MS;

/// Statement D's action for each of `objects` at `now` with the age `max_age_ms`.
fn actions(
    ledger: &GlobalLedger,
    objects: &[ArtifactId],
    now: u64,
    max_age_ms: u64,
) -> BTreeMap<ArtifactId, DiagnosticQueryAction> {
    let mut query = ledger
        .frame_query(Arc::new(|| false))
        .expect("the writer's frame query");
    match query
        .diagnostics(objects, now, max_age_ms)
        .expect("statement D")
    {
        FrameQueryOutcome::Answered { value, .. } => value
            .into_iter()
            .map(|answer| (answer.artifact_id, answer.action))
            .collect(),
        other => panic!("statement D: {other:?}"),
    }
}

#[test]
fn diag_evict_statement_d_removes_only_a_diagnostic_of_an_ended_run_at_its_age() {
    let root = tempfile::tempdir().expect("root");
    let (_database, ledger) = formal_root(root.path());
    let artifacts = material_store(root.path());
    let corpus = Corpus::new(&ledger, &artifacts);
    corpus.start(at(0));
    corpus.owner_recorded(at(1));
    let run_diagnostic = |run: &RunLinks, seconds: u64| -> Frame {
        corpus.diagnostic(
            run.links.clone(),
            run.correlation,
            Some(run.id),
            at(seconds),
        )
    };

    // A run ended by its summary and semantic terminal.
    let ended_run = corpus.run(at(10));
    let ended = run_diagnostic(&ended_run, 11);
    let ended_frame = corpus.run_frame(&ended_run, at(11));
    corpus.close(&ended_run.links, &[&ended_frame], at(12));
    // A run cut short: no terminal, and a start ends its owner epoch.
    let cut_run = corpus.run(at(20));
    let cut = run_diagnostic(&cut_run, 21);
    corpus.start(at(30));
    // A run still open in the current epoch.
    let open_run = corpus.run(at(40));
    let open = run_diagnostic(&open_run, 41);
    // A run ended, with a Lab use in its correlation.
    let lab_run = corpus.run(at(50));
    corpus.lab_anchor(
        EventLinksDraft::default()
            .with_request_id(corpus.request())
            .with_correlation_id(lab_run.correlation),
        at(50),
    );
    let lab = run_diagnostic(&lab_run, 51);
    let lab_frame = corpus.run_frame(&lab_run, at(51));
    corpus.close(&lab_run.links, &[&lab_frame], at(52));
    // A run ended, whose diagnostic a fact holds as its content (`published_artifact`).
    let published_run = corpus.run(at(60));
    let published = run_diagnostic(&published_run, 61);
    let published_frame = corpus.run_frame(&published_run, at(61));
    corpus.close(&published_run.links, &[&published_frame], at(62));
    corpus.publish_artifact(&published, corpus.correlation(), at(63));
    // A diagnostic without a run.
    let request = corpus.request();
    let correlation = corpus.correlation();
    let runless = corpus.diagnostic(
        corpus.scoped_in(request, correlation),
        correlation,
        None,
        at(70),
    );
    // An artifact this ledger does not know.
    let unknown = *IdentifierIssuer::new()
        .expect("issuer")
        .mint_artifact_id()
        .expect("artifact")
        .transport();

    let objects = [
        ended.id(),
        cut.id(),
        open.id(),
        lab.id(),
        published.id(),
        runless.id(),
        ended_frame.id(),
        unknown,
    ];
    use DiagnosticQueryAction::{Keep, KeepLab, KeepReferenced, Remove, Running};

    // At the age of the youngest: only the diagnostics of the ended runs outside every Lab scope
    // and every reference go; the open run's waits for its end.
    let old = at(70) + AGE_MS;
    assert_eq!(
        actions(&ledger, &objects, old, AGE_MS),
        BTreeMap::from([
            (ended.id(), Remove),
            (cut.id(), Remove),
            (open.id(), Running),
            (lab.id(), KeepLab),
            (published.id(), KeepReferenced),
        ]),
        "no row for a diagnostic without a run, a capture frame or an unknown artifact"
    );

    // One millisecond short of its age the ended run's diagnostic stays; at its age it goes.
    let ingested = ended.reference.created_at_unix_ms;
    assert_eq!(
        actions(&ledger, &[ended.id()], ingested + AGE_MS - 1, AGE_MS),
        BTreeMap::from([(ended.id(), Keep)])
    );
    assert_eq!(
        actions(&ledger, &[ended.id()], ingested + AGE_MS, AGE_MS),
        BTreeMap::from([(ended.id(), Remove)])
    );
    // A Lab scope and a reference keep their objects at any age; a longer age keeps the others.
    assert_eq!(
        actions(&ledger, &objects, old, 10 * DAY_MS),
        BTreeMap::from([
            (ended.id(), Keep),
            (cut.id(), Keep),
            (open.id(), Keep),
            (lab.id(), KeepLab),
            (published.id(), KeepReferenced),
        ])
    );

    // The cleaner's authenticated read names the diagnostic's own reference, and no frame.
    let mut query = ledger
        .frame_query(Arc::new(|| false))
        .expect("the writer's frame query");
    assert_eq!(
        query
            .diagnostic(ended.id())
            .expect("the diagnostic's record"),
        Some(ended.reference.clone())
    );
    assert_eq!(
        query
            .diagnostic(ended_frame.id())
            .expect("a frame's record"),
        None
    );
    assert_eq!(query.diagnostic(unknown).expect("no record"), None);
    drop(query);
    ledger.close().expect("close the writer");
}

/// The Runtime's origin of a task record.
fn runtime() -> EventOrigin {
    EventOrigin::new(
        EventSource::Runtime,
        OriginModule::Runtime,
        EventActor::Runtime,
    )
}

/// A run of the corpus's instance in `request`, its `task.requested` and `task.started` of
/// `action` at `at`, as the Runtime records a debug package's run.
fn requested_run(
    corpus: &Corpus<'_>,
    request: IssuedRequestId,
    action: EventAction,
    at: u64,
) -> RunLinks {
    let id = corpus.ids.mint_run_id().expect("run");
    let correlation = corpus.correlation();
    let links = corpus
        .scoped_in(request, correlation)
        .with_task_id(corpus.ids.mint_task_id().expect("task"))
        .with_run_id(id);
    for payload in [
        TaskPayloadDraft::requested(action, AuditInput::new()),
        TaskPayloadDraft::started(action, AuditInput::new()),
    ] {
        corpus.append(
            at,
            EventSeverity::Info,
            runtime(),
            links.clone(),
            payload.into(),
        );
    }
    RunLinks {
        id,
        links,
        correlation,
    }
}

/// A terminal of `run` that is not semantic: a `task.completed` of `action`, as the Runtime
/// records the end of a Lab run of a debug package.
fn completed(corpus: &Corpus<'_>, run: &RunLinks, action: EventAction, at: u64) {
    corpus.append(
        at,
        EventSeverity::Info,
        runtime(),
        run.links.clone(),
        TaskPayloadDraft::completed(action, EffectDisposition::Performed, AuditInput::new()).into(),
    );
}

#[test]
fn diag_evict_statement_d_ends_runs_by_statement_ls_terminals_and_keeps_a_lab_request_scope() {
    let root = tempfile::tempdir().expect("root");
    let (_database, ledger) = formal_root(root.path());
    let artifacts = material_store(root.path());
    let corpus = Corpus::new(&ledger, &artifacts);
    corpus.start(at(0));
    corpus.owner_recorded(at(1));
    let run_diagnostic = |run: &RunLinks, seconds: u64| -> Frame {
        corpus.diagnostic(
            run.links.clone(),
            run.correlation,
            Some(run.id),
            at(seconds),
        )
    };

    // A debug package's run whose only terminal is not semantic has ended. (The Runtime's debug
    // package runs are asked for by the Lab, so their objects are `keep_lab`; this run has no Lab
    // record, to judge its end alone.)
    let debug_run = requested_run(
        &corpus,
        corpus.request(),
        EventAction::RuntimeDebugPackage,
        at(10),
    );
    let debug = run_diagnostic(&debug_run, 11);
    completed(&corpus, &debug_run, EventAction::RuntimeDebugLabRun, at(12));
    // Any other run with only such a terminal has not.
    let task_run = corpus.run(at(20));
    let task = run_diagnostic(&task_run, 21);
    completed(&corpus, &task_run, EventAction::RuntimeTaskRun, at(22));
    // An ended run with a Lab use in its request scope alone (another correlation).
    let request = corpus.request();
    let lab_run = requested_run(&corpus, request, EventAction::RuntimeTaskRun, at(30));
    corpus.lab_anchor(
        EventLinksDraft::default()
            .with_request_id(request)
            .with_correlation_id(corpus.correlation()),
        at(30),
    );
    let lab = run_diagnostic(&lab_run, 31);
    let lab_frame = corpus.run_frame(&lab_run, at(31));
    corpus.close(&lab_run.links, &[&lab_frame], at(32));

    use DiagnosticQueryAction::{KeepLab, Remove, Running};
    let objects = [debug.id(), task.id(), lab.id()];
    let old = at(40) + AGE_MS;
    assert_eq!(
        actions(&ledger, &objects, old, AGE_MS),
        BTreeMap::from([
            (debug.id(), Remove),
            (task.id(), Running),
            (lab.id(), KeepLab),
        ])
    );
    // A start ends the owner epoch, and with it the run without a semantic terminal.
    corpus.start(at(50));
    assert_eq!(
        actions(&ledger, &[task.id()], old, AGE_MS),
        BTreeMap::from([(task.id(), Remove)])
    );

    // A capture summary pins capture frames only: no `summary_pin` row can name a diagnostic.
    assert!(
        CapturePinnedEvidence::new(
            Some(0),
            PinnedFrameReason::PreInput,
            Some(debug.reference.clone())
        )
        .is_err(),
        "a summary pin of a diagnostic is refused"
    );
    ledger.close().expect("close the writer");
}
