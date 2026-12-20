// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #468 S5 (the coordinator's ruling of 12-20; `contracts/global-ledger-query.md`,
//! "QueryRuns by the run index", "The Lab's readers"): how the Lab's run readers ask the Runtime's
//! run index. `runs`, the run sections of `diagnose` and the run listing of `report export` ask one
//! page of `QueryRuns` first (runtime-client `query_runs`), and one question is read one way:
//! - a first page the index covers whole (`complete`) answers it, and the pages after it continue
//!   it at its snapshot;
//! - a first page the index covers in part or not at all (`partial`, `unavailable`), or a Runtime
//!   that does not know the request (`runtime_operation_unsupported`: an older Runtime), sends the
//!   whole question the old way, run by run, with the warning `run_index_not_covering`; so does a
//!   first page the Runtime denies, still answering, with one of the two refusals of an index that
//!   cannot answer where the old way can (the coordinator's ruling of 12-20 on the review, the
//!   second): `ledger_index_mismatch` (a row of the index does not match the record it names, until
//!   the ledger's scrub has the index reset) and `writer_unavailable` (no reader pool serves the
//!   index's pages, while event pages are read on the writer), the refusal its `caused_by`;
//! - a later page of a question the index answered that it no longer covers whole, that the
//!   Runtime no longer knows or that it denies so is refused, `run_index_coverage_changed`: never
//!   fewer rows than the window holds, and never the rest of the question the other way, whose
//!   order may repeat or skip a run.
//!
//! Any other refusal or failure of the Runtime, `query_runs_window_too_wide` among them and the
//! fatal failure of a ledger whose writer ended (the Runtime stops, `ledger_failure`), is the
//! caller's as it came: the Lab narrows no window.

use crate::codes::ActingctlCode;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    QueryRunsCoverage, QueryRunsCoverageState, QueryRunsPage, QueryRunsRequest, RuntimeReceiptState,
};
use actingcommand_ledger::LedgerCode;
use actingcommand_runtime_client::{ClientCode, RuntimeClient, RuntimeClientError};

/// The coordinator's ruling of 12-20 on the review (the second): the ledger's two refusals of a
/// `QueryRuns` page that say the run index cannot answer it while the old way can, each denied by
/// a Runtime that goes on answering. `ledger_index_mismatch`: a row of the index the page met does
/// not match the record it names (the scrub finds it and has the fill reset the index; until then
/// every page that meets the row is refused). `writer_unavailable` of a ledger whose reader pool
/// does not serve: the index's pages are read on that pool only, the event pages of the old way
/// on the writer then.
const INDEX_REFUSALS: [LedgerCode; 2] = [
    LedgerCode::LedgerIndexMismatch,
    LedgerCode::WriterUnavailable,
];

/// What the first page of a question answered.
pub(crate) enum First {
    /// The index covers the window: the page, which the question goes on from.
    Covered(QueryRunsPage),
    /// The index does not answer the question: `run_index_not_covering`, the warning of the answer
    /// read the old way.
    NotCovering(Outcome),
}

/// Why a later page of a question the index answered was not answered.
pub(crate) enum Later {
    /// The Runtime refused it or the read failed: as it came.
    Runtime(RuntimeClientError),
    /// The index no longer covers the window: `run_index_coverage_changed`.
    CoverageChanged(Outcome),
}

/// The first page of a question, `request` without a cursor: [`First::Covered`] when the index
/// covers the window whole; [`First::NotCovering`] when it covers it in part or not at all, the
/// Runtime does not know `QueryRuns`, or it denies the page with one of [`INDEX_REFUSALS`] (the
/// coordinator's ruling of 12-20 on the review, the second; the client's failure or the denial is
/// the warning's `caused_by`). Any other failure is the client's.
pub(crate) fn first_page(
    client: &RuntimeClient,
    request: QueryRunsRequest,
) -> Result<First, RuntimeClientError> {
    match client.query_runs(request) {
        Ok(page) if page.coverage.state == QueryRunsCoverageState::Complete => {
            Ok(First::Covered(page))
        }
        Ok(page) => Ok(First::NotCovering(not_covering(Some(page.coverage), None))),
        Err(error) if unknown_request(&error) || index_refused(&error) => Ok(First::NotCovering(
            not_covering(None, Some(error.outcome())),
        )),
        Err(error) => Err(error),
    }
}

/// A later page of a question the index answered, `request` with its cursor: the page when the
/// index still covers the window whole, else [`Later::CoverageChanged`]; so too when the Runtime
/// no longer knows `QueryRuns` or denies the page with one of [`INDEX_REFUSALS`] (the
/// coordinator's ruling of 12-20 on the review, the second), its failure the `caused_by`.
pub(crate) fn later_page(
    client: &RuntimeClient,
    request: QueryRunsRequest,
) -> Result<QueryRunsPage, Later> {
    match client.query_runs(request) {
        Ok(page) if page.coverage.state == QueryRunsCoverageState::Complete => Ok(page),
        Ok(page) => Err(Later::CoverageChanged(coverage_changed(
            Some(page.coverage),
            None,
        ))),
        Err(error) if unknown_request(&error) || index_refused(&error) => Err(
            Later::CoverageChanged(coverage_changed(None, Some(error.outcome()))),
        ),
        Err(error) => Err(Later::Runtime(error)),
    }
}

/// `run_index_not_covering`: `ledger_sequence` the first sequence the index covers when it covers
/// the window in part, none when it covers none of it; `cause` the client's failure when the
/// Runtime does not know the request, or the Runtime's denial of the page (one of
/// [`INDEX_REFUSALS`]).
pub(crate) fn not_covering(coverage: Option<QueryRunsCoverage>, cause: Option<Outcome>) -> Outcome {
    with_coverage(
        Outcome::new(ActingctlCode::RunIndexNotCovering),
        coverage,
        cause,
    )
}

/// `run_index_coverage_changed`, with the coverage the later page was answered under as
/// [`not_covering`] gives it.
fn coverage_changed(coverage: Option<QueryRunsCoverage>, cause: Option<Outcome>) -> Outcome {
    with_coverage(
        Outcome::new(ActingctlCode::RunIndexCoverageChanged),
        coverage,
        cause,
    )
}

fn with_coverage(
    outcome: Outcome,
    coverage: Option<QueryRunsCoverage>,
    cause: Option<Outcome>,
) -> Outcome {
    let outcome = match coverage.and_then(|coverage| coverage.from_sequence) {
        Some(from) => outcome.ledger_sequence(from),
        None => outcome,
    };
    match cause {
        Some(cause) => outcome.caused_by(cause),
        None => outcome,
    }
}

/// The one failure that says the Runtime does not know `QueryRuns`: it dropped the connection
/// before the receipt and answers again in the same owner epoch (runtime-client's
/// `runtime_operation_unsupported`), which the ruling reads as an index that covers nothing.
fn unknown_request(error: &RuntimeClientError) -> bool {
    error.code() == ClientCode::RuntimeOperationUnsupported.code()
}

/// The coordinator's ruling of 12-20 on the review (the second): whether the Runtime, still
/// answering, denied the page with one of [`INDEX_REFUSALS`]. A request's denial is read as
/// runtime-client reads any: its receipt arrived `denied`, its error projection is not fatal, and
/// the receipt's outcome names the ledger's code (`host_failure`). The fatal failure of a ledger
/// whose writer ended stops the Runtime (`ledger_failure`, a fatal projection) and is not one.
fn index_refused(error: &RuntimeClientError) -> bool {
    !error.is_fatal()
        && error
            .received_receipt()
            .is_some_and(|receipt| receipt.state() == RuntimeReceiptState::Denied)
        && error.host_failure().is_some_and(|(code, _)| {
            INDEX_REFUSALS
                .iter()
                .any(|refusal| refusal.as_str() == code)
        })
}
