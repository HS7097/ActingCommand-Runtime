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
//
// Viewed diagnostics ("what was read may go now, what was not stays its days"): a read confirmation
// of the run (`client.action`, control `evidence_read_run`) recorded after the object's own
// `artifact.verified` ends its age, from `actinglab`'s command line (Lab, Lab) as from the Lab's MCP
// server (Cli, Cli): `remove` once the run ended, `running` before. By the ledger's order, never by
// time: one recorded while the run still wrote its diagnostic, whose ingestion time is the run's
// start, does not count for it. So it is judged object by object: of a run's two diagnostics with a
// confirmation between them, the one before it goes and the one after it stays its days. A
// confirmation of another run, or of one frame of the run, changes nothing, nor does any
// confirmation of an object of a Lab run or of one an index row names.

use super::gate_ln7::{Corpus, DAY_MS, Frame, RunLinks, at};
use super::missing_material::{formal_root, material_store};
use crate::global::{DiagnosticQueryAction, FrameQueryOutcome, GlobalLedger};
use actingcommand_contract::{
    ArtifactId, AuditInput, CapturePinnedEvidence, ClientActionKind, ClientActionRecord,
    ClientActionValue, ClientPayloadDraft, EVIDENCE_READ_FRAME_CONTROL, EVIDENCE_READ_RUN_CONTROL,
    EffectDisposition, EventAction, EventActor, EventLinksDraft, EventOrigin, EventSeverity,
    EventSource, IdentifierIssuer, IssuedRequestId, OriginModule, PinnedFrameReason,
    TaskPayloadDraft,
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

/// The envelopes of the two entries a read confirmation comes through: `actinglab`'s command line
/// and the Lab's MCP server.
const COMMAND_LINE: (EventSource, EventActor) = (EventSource::Lab, EventActor::Lab);
const MCP: (EventSource, EventActor) = (EventSource::Cli, EventActor::Cli);

/// A read confirmation of `target` (`client.action`, control `control`) from one entry, recorded at
/// `at` in a request and a correlation of its own.
fn confirm(
    corpus: &Corpus<'_>,
    (source, actor): (EventSource, EventActor),
    control: &str,
    target: &impl serde::Serialize,
    at: u64,
) {
    let target = match serde_json::to_value(target) {
        Ok(serde_json::Value::String(text)) => text,
        other => panic!("identifier text: {other:?}"),
    };
    let record = ClientActionRecord::new(
        "cli",
        control,
        ClientActionKind::Command,
        None,
        Some(ClientActionValue::PathSafeString(target)),
    )
    .expect("a read confirmation");
    corpus.append(
        at,
        EventSeverity::Info,
        EventOrigin::new(source, OriginModule::Governance, actor),
        corpus.scoped(),
        ClientPayloadDraft::action(record, AuditInput::new()).into(),
    );
}

/// A run of `corpus` that starts at `seconds` and ends two seconds later, with one frame and its
/// diagnostic.
fn ended_run(corpus: &Corpus<'_>, seconds: u64) -> (RunLinks, Frame, Frame) {
    let run = corpus.run(at(seconds));
    let diagnostic = corpus.diagnostic(
        run.links.clone(),
        run.correlation,
        Some(run.id),
        at(seconds),
    );
    let frame = corpus.run_frame(&run, at(seconds + 1));
    corpus.close(&run.links, &[&frame], at(seconds + 2));
    (run, diagnostic, frame)
}

#[test]
fn viewed_diag_statement_d_removes_a_young_diagnostic_once_its_run_is_confirmed_after_it() {
    let root = tempfile::tempdir().expect("root");
    let (_database, ledger) = formal_root(root.path());
    let artifacts = material_store(root.path());
    let corpus = Corpus::new(&ledger, &artifacts);
    corpus.start(at(0));
    corpus.owner_recorded(at(1));
    use DiagnosticQueryAction::{Keep, Remove, Running};

    // Four ended runs, all younger than the age: one confirmed from each entry, one of which only a
    // frame is confirmed, and one nobody confirmed.
    let (by_command_line, viewed_a, _) = ended_run(&corpus, 10);
    let (by_mcp, viewed_b, _) = ended_run(&corpus, 20);
    let (_, frame_only, one_frame) = ended_run(&corpus, 30);
    let (_, unviewed, _) = ended_run(&corpus, 40);
    let objects = [viewed_a.id(), viewed_b.id(), frame_only.id(), unviewed.id()];
    let now = at(200);
    assert_eq!(
        actions(&ledger, &objects, now, AGE_MS),
        BTreeMap::from(objects.map(|id| (id, Keep))),
        "no confirmation yet"
    );
    confirm(
        &corpus,
        COMMAND_LINE,
        EVIDENCE_READ_RUN_CONTROL,
        by_command_line.id.transport(),
        at(50),
    );
    confirm(
        &corpus,
        MCP,
        EVIDENCE_READ_RUN_CONTROL,
        by_mcp.id.transport(),
        at(51),
    );
    confirm(
        &corpus,
        COMMAND_LINE,
        EVIDENCE_READ_FRAME_CONTROL,
        &one_frame.id(),
        at(52),
    );
    assert_eq!(
        actions(&ledger, &objects, now, AGE_MS),
        BTreeMap::from([
            (viewed_a.id(), Remove),
            (viewed_b.id(), Remove),
            (frame_only.id(), Keep),
            (unviewed.id(), Keep),
        ]),
        "only the diagnostics of the confirmed runs go before their age"
    );

    // Confirmed while the run still wrote its diagnostic: the confirmation is later than the
    // object's ingestion time, the run's start, and earlier in the ledger than its verified record.
    let midway_run = corpus.run(at(60));
    let midway_frame = corpus.run_frame(&midway_run, at(61));
    confirm(
        &corpus,
        COMMAND_LINE,
        EVIDENCE_READ_RUN_CONTROL,
        midway_run.id.transport(),
        at(65),
    );
    let midway = corpus.diagnostic(
        midway_run.links.clone(),
        midway_run.correlation,
        Some(midway_run.id),
        at(60),
    );
    corpus.close(&midway_run.links, &[&midway_frame], at(70));
    assert!(midway.reference.created_at_unix_ms < at(65));
    assert_eq!(
        actions(&ledger, &[midway.id()], now, AGE_MS),
        BTreeMap::from([(midway.id(), Keep)]),
        "nobody can have read it whole"
    );
    // It keeps its age, and a confirmation after it ends that.
    assert_eq!(
        actions(&ledger, &[midway.id()], at(60) + AGE_MS, AGE_MS),
        BTreeMap::from([(midway.id(), Remove)])
    );
    confirm(
        &corpus,
        COMMAND_LINE,
        EVIDENCE_READ_RUN_CONTROL,
        midway_run.id.transport(),
        at(71),
    );
    assert_eq!(
        actions(&ledger, &[midway.id()], now, AGE_MS),
        BTreeMap::from([(midway.id(), Remove)])
    );

    // A diagnostic whole before its run ended, confirmed then: it waits for the end of the run.
    let open_run = corpus.run(at(80));
    let open = corpus.diagnostic(
        open_run.links.clone(),
        open_run.correlation,
        Some(open_run.id),
        at(81),
    );
    let open_frame = corpus.run_frame(&open_run, at(82));
    confirm(
        &corpus,
        MCP,
        EVIDENCE_READ_RUN_CONTROL,
        open_run.id.transport(),
        at(83),
    );
    assert_eq!(
        actions(&ledger, &[open.id()], now, AGE_MS),
        BTreeMap::from([(open.id(), Running)])
    );
    corpus.close(&open_run.links, &[&open_frame], at(84));
    assert_eq!(
        actions(&ledger, &[open.id(), unviewed.id()], now, AGE_MS),
        BTreeMap::from([(open.id(), Remove), (unviewed.id(), Keep)])
    );
    ledger.close().expect("close the writer");
}

#[test]
fn viewed_diag_statement_d_judges_each_of_a_runs_two_diagnostics_against_a_confirmation_between() {
    let root = tempfile::tempdir().expect("root");
    let (_database, ledger) = formal_root(root.path());
    let artifacts = material_store(root.path());
    let corpus = Corpus::new(&ledger, &artifacts);
    corpus.start(at(0));
    corpus.owner_recorded(at(1));
    use DiagnosticQueryAction::{Keep, Remove, Running};

    // A small diagnostic the run finished on its way, the confirmation, then the run's main one,
    // whose ingestion time is the run's start: by time the confirmation is after both.
    let run = corpus.run(at(10));
    let run_diagnostic = |seconds: u64| -> Frame {
        corpus.diagnostic(
            run.links.clone(),
            run.correlation,
            Some(run.id),
            at(seconds),
        )
    };
    let early = run_diagnostic(12);
    let frame = corpus.run_frame(&run, at(13));
    confirm(
        &corpus,
        COMMAND_LINE,
        EVIDENCE_READ_RUN_CONTROL,
        run.id.transport(),
        at(14),
    );
    let main = run_diagnostic(10);
    let objects = [early.id(), main.id()];
    let now = at(200);
    assert_eq!(
        actions(&ledger, &objects, now, AGE_MS),
        BTreeMap::from([(early.id(), Running), (main.id(), Keep)]),
        "neither goes while the run goes on"
    );
    corpus.close(&run.links, &[&frame], at(20));
    assert_eq!(
        actions(&ledger, &objects, now, AGE_MS),
        BTreeMap::from([(early.id(), Remove), (main.id(), Keep)]),
        "the run ended: the one whole before the confirmation goes, the other stays its days"
    );
    // A confirmation after both ends the other's days too.
    confirm(
        &corpus,
        COMMAND_LINE,
        EVIDENCE_READ_RUN_CONTROL,
        run.id.transport(),
        at(21),
    );
    assert_eq!(
        actions(&ledger, &objects, now, AGE_MS),
        BTreeMap::from([(early.id(), Remove), (main.id(), Remove)])
    );
    ledger.close().expect("close the writer");
}

#[test]
fn viewed_diag_statement_d_keeps_a_lab_runs_diagnostic_confirmed_or_not() {
    let root = tempfile::tempdir().expect("root");
    let (_database, ledger) = formal_root(root.path());
    let artifacts = material_store(root.path());
    let corpus = Corpus::new(&ledger, &artifacts);
    corpus.start(at(0));
    corpus.owner_recorded(at(1));
    let in_lab_scope = |run: &RunLinks, seconds: u64| {
        corpus.lab_anchor(
            EventLinksDraft::default()
                .with_request_id(corpus.request())
                .with_correlation_id(run.correlation),
            at(seconds),
        );
    };
    use DiagnosticQueryAction::{KeepLab, KeepReferenced};

    let (viewed_run, viewed, _) = ended_run(&corpus, 10);
    in_lab_scope(&viewed_run, 13);
    let (unviewed_run, unviewed, _) = ended_run(&corpus, 20);
    in_lab_scope(&unviewed_run, 23);
    // A Lab run still open.
    let open_run = corpus.run(at(30));
    in_lab_scope(&open_run, 30);
    let open = corpus.diagnostic(
        open_run.links.clone(),
        open_run.correlation,
        Some(open_run.id),
        at(31),
    );
    // A Lab run's and another run's, each held by a fact as its content.
    let (lab_published_run, lab_published, _) = ended_run(&corpus, 40);
    in_lab_scope(&lab_published_run, 43);
    corpus.publish_artifact(&lab_published, corpus.correlation(), at(44));
    let (published_run, published, _) = ended_run(&corpus, 50);
    corpus.publish_artifact(&published, corpus.correlation(), at(53));
    let objects = [
        viewed.id(),
        unviewed.id(),
        open.id(),
        lab_published.id(),
        published.id(),
    ];
    let kept = BTreeMap::from([
        (viewed.id(), KeepLab),
        (unviewed.id(), KeepLab),
        (open.id(), KeepLab),
        (lab_published.id(), KeepLab),
        (published.id(), KeepReferenced),
    ]);
    // Far past the age: a Lab run's diagnostic has none.
    let old = at(60) + 100 * AGE_MS;
    assert_eq!(
        actions(&ledger, &objects, old, AGE_MS),
        kept,
        "no confirmation yet"
    );
    for run in [&viewed_run, &open_run, &lab_published_run, &published_run] {
        confirm(
            &corpus,
            COMMAND_LINE,
            EVIDENCE_READ_RUN_CONTROL,
            run.id.transport(),
            at(60),
        );
    }
    // Young or old: a confirmation ends neither the Lab keep nor a reference's.
    for now in [at(61), old] {
        assert_eq!(
            actions(&ledger, &objects, now, AGE_MS),
            kept,
            "confirmed, every answer is as before"
        );
    }
    ledger.close().expect("close the writer");
}
