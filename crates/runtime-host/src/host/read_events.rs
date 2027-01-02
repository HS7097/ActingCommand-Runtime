// SPDX-License-Identifier: AGPL-3.0-only

use super::*;
use crate::codes::{HostCode, HostLocation};
use crate::project_interface::{
    MAX_PROJECT_DIAGNOSTICS, ProjectDiagnosticProjection, ProjectInterfaceProjection,
    retain_recent_diagnostics,
};
use actingcommand_contract::codes::{ContractLocation, SharedCode};
use actingcommand_contract::{RuntimeHandsetBinding, SecretField, SecretFingerprinter};
use actingcommand_execution_kernel::HandsetEndpoint;

/// Since 0.12.193 (`contracts/ledger-observer.md` §15): closes the Runtime's ledger and hands what
/// the background copy of its write-ahead log said last to the daemon's log, a copy the close left
/// behind included (`ledger_close_timeout`, its `stage` `ledger_wal_checkpoint`), which fails no
/// close.
pub(super) fn close_ledger(
    ledger: GlobalLedger,
    fatal: &FatalState,
) -> Result<(), actingcommand_ledger::GlobalLedgerError> {
    let (closed, said) = ledger.close_reporting();
    for report in &said {
        fatal.report_ledger_storage(report);
    }
    closed
}

impl HostShared {
    /// #422 QR-1: a ledger whose reader pool could not open reads its view pages on the writer
    /// thread, as before the pool. That is safe but not what the Runtime is built for, so it is
    /// said at the start: one warning in the daemon's log with the code and operation of the
    /// failure that kept the pool's connections from opening, and the developer line
    /// `actingd ledger reader_pool fallback=writer`. A Runtime with its pool says nothing.
    pub(super) fn report_ledger_reader_pool_fallback(&self) {
        if let Some(finding) = self.ledger.reader_pool_finding() {
            self.report_ledger_reader_pool_finding("fallback=writer", finding);
        }
    }

    /// #422 QR-1 fix 1 (review L-6): what the ledger's reader pool found while the Runtime runs
    /// is said as its start fallback is, once each: one warning and the developer line
    /// `actingd ledger reader_pool reader_ended`, for the first reader that ended unexpectedly
    /// and, once no reader is left, for the writer reading the pages again (`fallback=writer`
    /// in its detail). Nothing is latched: the Runtime keeps running. #422 RB-1: a failed build
    /// of the pool's Lab relations is said the same way, its developer line `lab_relations`.
    pub(super) fn report_ledger_reader_pool_findings(&self) {
        for finding in self.ledger.take_reader_pool_findings() {
            let what = if finding.operation()
                == actingcommand_ledger::LedgerLocation::BuildLabRelations.as_str()
            {
                "lab_relations"
            } else {
                "reader_ended"
            };
            self.report_ledger_reader_pool_finding(what, &finding);
        }
    }

    /// Workflow #468 S2a (`contracts/ledger-observer.md` §11.9): what the ledger's run index fill
    /// and its writer handed out, in order: a line of its own for each (`actingd ledger
    /// run_facts=building|complete|stalled …`), and each non-fatal finding of the fill in the line
    /// of a ledger index finding. Nothing is latched: the Runtime keeps running.
    pub(super) fn report_ledger_run_facts(&self) {
        for report in self.ledger.take_run_facts_reports() {
            match report {
                actingcommand_ledger::LedgerRunFactsReport::Line(line) => {
                    println!("actingd ledger {}", line.line());
                }
                actingcommand_ledger::LedgerRunFactsReport::Finding(finding) => {
                    self.fatal.report_run_facts_finding(&finding);
                }
            }
        }
    }

    /// Workflow #285 M1 (`contracts/ledger-observer.md` §11.10): what the ledger's writer said about
    /// its usage tally, in order, each a line of its own (`actingd ledger
    /// usage_tally=failed|uncounted …`). No record was held up by it and nothing is latched.
    pub(super) fn report_ledger_usage_tally(&self) {
        for line in self.ledger.take_usage_tally_lines() {
            println!("actingd ledger {}", line.line());
        }
    }

    /// Since 0.12.193 (`contracts/ledger-observer.md` §15): what the ledger's storage threads said,
    /// in order, each to the daemon's log: a whole-file check that gave its read snapshot back
    /// (`ledger_whole_file_check_stopped`), and the edges of a write-ahead log that is not copied
    /// (`ledger_wal_checkpoint_failed`) or stays too long (`ledger_wal_over_limit`), which are
    /// records of the ledger too. Since 0.12.196 also where the scrub stood at the open
    /// (`ledger_check_progress`), a round's end (`ledger_check_round_ended`) and a round missing for
    /// too long (`ledger_check_overdue`). Nothing is latched: the Runtime keeps running.
    pub(super) fn report_ledger_storage(&self) {
        for report in self.ledger.take_storage_reports() {
            self.fatal.report_ledger_storage(&report);
        }
    }

    fn report_ledger_reader_pool_finding(
        &self,
        what: &str,
        finding: &actingcommand_ledger::GlobalLedgerError,
    ) {
        println!(
            "actingd ledger reader_pool {what} code={} operation={} detail={:?}",
            finding.code(),
            finding.operation(),
            finding.detail()
        );
        if let Some(code) = actingcommand_contract::outcome::Code::relayed(finding.code()) {
            let mut outcome = actingcommand_contract::outcome::Outcome::new(code);
            if let Some(operation) =
                actingcommand_contract::outcome::Location::relayed(finding.operation())
            {
                outcome = outcome.operation(operation);
            }
            self.fatal.report_warning(&outcome);
        }
    }

    pub(super) fn project_interface(
        &self,
        request: &ProjectInterfaceRequest,
    ) -> Result<OperationSuccess, RequestFailure> {
        request.negotiate().map_err(|error| {
            project_interface_failure(RuntimeHostError::request(
                error.code(),
                HostLocation::NegotiateProjectInterface,
                RuntimeErrorCode::ProtocolInvalid,
            ))
        })?;
        // #411 A51 (R3): a read the writer did not answer in time fails only this request.
        let current_ledger_position = self
            .ledger
            .latest_sequence()
            .map_err(|error| ledger_read_failure(&error, HostLocation::ProjectRuntimePosition))?;
        let decision_page = request
            .decision_page()
            .cloned()
            .unwrap_or_else(ProjectDecisionPageRequest::default);
        let ledger_position = decision_page
            .cursor()
            .map_or(current_ledger_position, |cursor| {
                cursor.snapshot_ledger_position()
            });
        if ledger_position == 0 || ledger_position > current_ledger_position {
            return Err(project_interface_failure(RuntimeHostError::request(
                SharedCode::ProjectDecisionCursorInvalid,
                HostLocation::ProjectRuntimeInterface,
                RuntimeErrorCode::ProtocolInvalid,
            )));
        }
        // The live fact store answers the position it has replayed exactly through (Workflow
        // #317 item E); any other position replays the ledger's fact records, and a read of that
        // replay the writer did not answer in time fails only this request (incident 12-27).
        // Workflow #285 R3: so does a position whose facts can no longer be told, denied.
        let live_facts = lock(&self.facts, HostLocation::ProjectRuntimeFacts)?
            .active_records_if_at(ledger_position);
        let facts = match live_facts {
            Some(facts) => facts,
            None => {
                InstanceFactStore::active_records_at(&self.ledger, &self.state, ledger_position)
                    .map_err(|error| {
                        if unanswered_ledger_read(&error) {
                            request_failure(error)
                        } else {
                            project_interface_failure(error)
                        }
                    })?
            }
        };
        let approvals = lock(
            &self.approval_records,
            HostLocation::ProjectRuntimeApprovals,
        )?
        .records_at(&self.ledger, Arc::clone(&self.state), ledger_position)
        // #419 LN-WS-F (R1): a read of the approvals, the catalog's transitions or the dispatch
        // history the writer did not answer in time, or stopped at its budget, fails only this
        // request, `failed` with the ledger's code; any other failure is handled as before.
        .map_err(unanswered_or_poison)?;
        // Every policy dispatch writer appends and applies under the policy guard (Workflow
        // #191 U5-F1), so taking it after reading the position sees every event up to it.
        let (catalog, decisions) = {
            let policy = lock(self.policy()?, HostLocation::ProjectRuntimePolicy)?;
            (
                policy
                    .active_loaded_at(&self.ledger, ledger_position)
                    .map_err(|error| {
                        if unanswered_ledger_read(&error) {
                            request_failure(error)
                        } else {
                            project_interface_failure(error)
                        }
                    })?,
                policy
                    .project_dispatches(&self.ledger, current_ledger_position, &decision_page)
                    .map_err(unanswered_or_poison)?,
            )
        };
        if decisions.snapshot_ledger_position != ledger_position {
            return Err(RequestFailure::poison_without_terminal(
                RuntimeHostError::fatal(
                    HostCode::ProjectSnapshotPositionMismatch,
                    HostLocation::ProjectRuntimeInterface,
                    RuntimeErrorCode::RuntimeHalted,
                ),
            ));
        }
        let diagnostics = self.recent_project_diagnostics(ledger_position)?;
        let (state, source) = self.observe_runtime_state(|| {
            // The project interface carries neither a pause's deadline nor handset bindings.
            let status = self.control_plane_status_projection(false, false)?;
            let fatal = self
                .fatal
                .current()
                .map_err(RequestFailure::poison_without_terminal)?
                .is_some();
            Ok(actingcommand_contract::RuntimeObservedState::ProjectCurrent { status, fatal })
        })?;
        let actingcommand_contract::RuntimeObservedState::ProjectCurrent { status, fatal } = state
        else {
            return Err(RequestFailure::poison_without_terminal(ledger_error(
                HostLocation::ProjectStateObservationKind,
            )));
        };
        let current_ledger_position = source.ledger_committed_head;
        let status = status.with_source(source).map_err(|_| {
            RequestFailure::poison_without_terminal(ledger_error(HostLocation::ProjectStateSource))
        })?;
        let response = ProjectInterfaceProjection {
            ledger_position,
            current_ledger_position,
            catalog,
            instances: status,
            facts,
            decisions,
            approvals,
            diagnostics: retain_recent_diagnostics(diagnostics),
            fatal,
        }
        .into_response(request)
        .map_err(project_interface_failure)?;
        Ok(OperationSuccess {
            state: RuntimeReceiptState::Completed,
            terminal: None,
            result: RuntimeResult::ProjectInterface {
                response: Box::new(response),
            },
            failure_outcome: None,
        })
    }

    /// The most recent diagnostics at or before `ledger_position`, in ledger order. They are
    /// read backwards in doubling sequence windows and the read stops once the projection cap
    /// is filled (Workflow #317 item C); fewer diagnostics than the cap read every window.
    fn recent_project_diagnostics(
        &self,
        ledger_position: u64,
    ) -> Result<Vec<ProjectDiagnosticProjection>, RequestFailure> {
        let query = EventQuery {
            to_sequence: Some(ledger_position),
            minimum_severity: Some(EventSeverity::Warning),
            ..EventQuery::default()
        };
        let mut recent = VecDeque::new();
        let mut upper = ledger_position;
        let mut window = MAX_PROJECT_DIAGNOSTICS as u64;
        while upper > 0 && recent.len() < MAX_PROJECT_DIAGNOSTICS {
            let lower = upper.saturating_sub(window);
            let mut older = Vec::new();
            let mut after = lower;
            loop {
                let page = self
                    .ledger
                    .query_page(query.clone(), after, upper, MAX_PROJECT_DIAGNOSTICS)
                    .map_err(|error| {
                        ledger_read_failure(&error, HostLocation::ProjectRuntimeDiagnostics)
                    })?;
                let exhausted = page.len() < MAX_PROJECT_DIAGNOSTICS;
                if let Some(last) = page.last() {
                    after = last.sequence();
                }
                older.extend(page.into_iter().map(|event| {
                    ProjectDiagnosticProjection {
                        sequence: event.sequence(),
                        timestamp_unix_ms: event.timestamp_unix_ms(),
                        severity: event.severity(),
                        event_type: event.event_type(),
                        code: event
                            .payload()
                            .outcome()
                            .map(|outcome| outcome.code().clone()),
                    }
                }));
                if older.len() > MAX_PROJECT_DIAGNOSTICS {
                    older.drain(..older.len() - MAX_PROJECT_DIAGNOSTICS);
                }
                if exhausted {
                    break;
                }
            }
            for diagnostic in older.into_iter().rev() {
                recent.push_front(diagnostic);
            }
            upper = lower;
            window = window.saturating_mul(2);
        }
        Ok(retain_recent_diagnostics(recent.into()))
    }

    pub(super) fn subscribe_events(
        &self,
        request: &RuntimeSubscriptionRequest,
    ) -> Result<OperationSuccess, RequestFailure> {
        // Workflow #383 AO7-c: tests count the subscriptions served.
        #[cfg(any(test, feature = "test-hooks"))]
        self.event_subscriptions_for_test
            .fetch_add(1, Ordering::AcqRel);
        let mut subscription = self.ledger.subscribe(request.cursor()).map_err(|error| {
            ledger_read_failure(&error, ContractLocation::SubscribeRuntimeEvents)
        })?;
        // #419 SUB-LAG-1, tests: the subscription is registered and has received nothing yet.
        #[cfg(test)]
        let _after_subscribe = super::around_read_for_test(&AFTER_SUBSCRIBE_FOR_TEST);
        let deadline = Instant::now()
            .checked_add(Duration::from_millis(request.wait_ms()))
            .ok_or_else(|| {
                RequestFailure::poison(
                    protocol_error(ContractLocation::SubscribeRuntimeEvents),
                    None,
                )
            })?;
        let mut events = Vec::with_capacity(usize::from(request.max_events()));
        let mut first_receive = true;
        let mut post_match_receive_budget = usize::from(request.max_events());
        let timed_out = loop {
            if events.len() == usize::from(request.max_events()) {
                break false;
            }
            let now = Instant::now();
            if events.is_empty() && !first_receive && now >= deadline {
                break true;
            }
            if !events.is_empty() {
                if post_match_receive_budget == 0 {
                    break false;
                }
                post_match_receive_budget -= 1;
            }
            let timeout = if events.is_empty() {
                deadline.saturating_duration_since(now)
            } else {
                Duration::ZERO
            };
            first_receive = false;
            match subscription.recv_timeout(timeout) {
                Ok(event) => {
                    let projected =
                        if request.query().view == Some(actingcommand_contract::LedgerView::Lab) {
                            // Lab membership needs the ledger's request/correlation/run context.
                            let mut query = request.query().clone();
                            query.view = None;
                            if project_subscription_event(
                                &event,
                                &query,
                                actingcommand_contract::ProjectionProfile::Concise,
                            )
                            .is_none()
                            {
                                continue;
                            }
                            query.view = request.query().view;
                            query.from_sequence =
                                Some(query.from_sequence.unwrap_or(0).max(event.sequence()));
                            query.to_sequence =
                                Some(query.to_sequence.unwrap_or(u64::MAX).min(event.sequence()));
                            let page = RuntimeEventQueryPageRequest::new(1, None)
                                .and_then(|page| page.at_snapshot(event.sequence()))
                                .map_err(|_| {
                                    RequestFailure::poison(
                                        protocol_error(HostLocation::ProjectRuntimeSubscription),
                                        None,
                                    )
                                })?;
                            self.ledger
                                .project_view_page(query, request.profile(), page)
                                .map_err(|error| {
                                    if error.is_fatal() {
                                        RequestFailure::poison(
                                            ledger_error(HostLocation::ProjectRuntimeSubscription),
                                            None,
                                        )
                                    } else {
                                        RequestFailure::request(
                                            RuntimeHostError::relayed_request(
                                                error.code(),
                                                HostLocation::ProjectRuntimeSubscription.as_str(),
                                                RuntimeErrorCode::ProtocolInvalid,
                                            ),
                                            RuntimeReceiptState::Denied,
                                            None,
                                        )
                                    }
                                })?
                                .events()
                                .first()
                                .cloned()
                        } else {
                            project_subscription_event(&event, request.query(), request.profile())
                        };
                    if let Some(projected) = projected {
                        events.push(projected);
                    }
                }
                Err(error)
                    if error.code()
                        == actingcommand_ledger::LedgerCode::SubscriptionTimeout.as_str() =>
                {
                    break events.is_empty();
                }
                // #419 SUB-LAG-1: this subscriber fell behind. Only its subscription and this
                // request end; the events it gathered are not answered, so it resumes before the
                // first of them, or where its subscription had read to when it gathered none.
                Err(error) if lagged_subscription(&error) => {
                    let resume_after_sequence = events
                        .first()
                        .map_or(subscription.resume_cursor().after_sequence, |first| {
                            first.sequence.saturating_sub(1)
                        });
                    return Err(lagged_subscription_failure(&error, resume_after_sequence));
                }
                Err(error) => {
                    return Err(ledger_read_failure(
                        &error,
                        HostLocation::ReceiveRuntimeSubscription,
                    ));
                }
            }
        };
        let batch = RuntimeEventBatch::new(events, subscription.resume_cursor(), timed_out)
            .map_err(|_| {
                RequestFailure::poison(protocol_error(HostLocation::BuildRuntimeEventBatch), None)
            })?;
        Ok(OperationSuccess {
            state: RuntimeReceiptState::Completed,
            terminal: None,
            result: RuntimeResult::EventBatch { batch },
            failure_outcome: None,
        })
    }

    pub(super) fn query_events(
        &self,
        query: &EventQuery,
        profile: actingcommand_contract::ProjectionProfile,
        request: &RuntimeEventQueryPageRequest,
    ) -> Result<OperationSuccess, RequestFailure> {
        let page = self
            .ledger
            .project_view_page(query.clone(), profile, request.clone())
            .map_err(|error| {
                if error.is_fatal() {
                    RequestFailure::poison(ledger_error(ContractLocation::QueryRuntimeEvents), None)
                } else if UNANSWERED_LEDGER_READS
                    .iter()
                    .any(|code| code.as_str() == error.code())
                {
                    // #422 IDLE-OV (R3): a page the writer did not answer in time, or whose read
                    // its budget stopped outside the page's selection, was not read: it fails
                    // this request only, `runtime_unavailable` with the ledger's code, as every
                    // other Runtime read relays it (#411 A51 R3). It is not a protocol error.
                    ledger_read_failure(&error, ContractLocation::QueryRuntimeEvents)
                } else {
                    RequestFailure::request(
                        RuntimeHostError::relayed_request(
                            error.code(),
                            ContractLocation::QueryRuntimeEvents.as_str(),
                            RuntimeErrorCode::ProtocolInvalid,
                        ),
                        RuntimeReceiptState::Denied,
                        None,
                    )
                }
            })?;
        Ok(OperationSuccess {
            state: RuntimeReceiptState::Completed,
            terminal: None,
            result: RuntimeResult::EventPage { page },
            failure_outcome: None,
        })
    }

    /// Workflow #468 S4b (`runtime-client` 32; `contracts/runtime-interface.md`, `QueryRuns`): one
    /// page of a window's runs, read by the ledger's run index on its reader pool as a
    /// `QueryEvents` page is read (`GlobalLedger::query_runs_within`), the window bounded by the
    /// contract's `MAX_QUERY_RUNS_WINDOW_INDEX_ROWS` rows of the index. The page is answered as the
    /// ledger read it, its coverage and `next` included: an index that cannot answer is the page
    /// `unavailable` with no row, a page its read budget ended has fewer rows and `next`, neither a
    /// failure. The ledger's failures are answered as a `QueryEvents` page's, their code as the
    /// ledger gave it: a fatal one poisons the Runtime; a read the writer did not answer in time,
    /// or whose budget stopped it, fails this request alone (`runtime_unavailable`); any other (a
    /// request or cursor `invalid_query_runs`, a run `ledger_run_inconsistent`, a window
    /// `query_runs_window_too_wide`, a ledger without its reader pool `writer_unavailable`) denies
    /// it. Records nothing.
    pub(super) fn query_runs(
        &self,
        request: &actingcommand_contract::QueryRunsRequest,
    ) -> Result<OperationSuccess, RequestFailure> {
        #[cfg(test)]
        let max_window_rows = self
            .query_runs_window_rows_for_test
            .unwrap_or(actingcommand_contract::MAX_QUERY_RUNS_WINDOW_INDEX_ROWS);
        #[cfg(not(test))]
        let max_window_rows = actingcommand_contract::MAX_QUERY_RUNS_WINDOW_INDEX_ROWS;
        let page = self
            .ledger
            .query_runs_within(request.clone(), max_window_rows)
            .map_err(|error| {
                if error.is_fatal() {
                    RequestFailure::poison(ledger_error(ContractLocation::QueryRuntimeRuns), None)
                } else if UNANSWERED_LEDGER_READS
                    .iter()
                    .any(|code| code.as_str() == error.code())
                {
                    ledger_read_failure(&error, ContractLocation::QueryRuntimeRuns)
                } else {
                    RequestFailure::request(
                        RuntimeHostError::relayed_request(
                            error.code(),
                            ContractLocation::QueryRuntimeRuns.as_str(),
                            RuntimeErrorCode::ProtocolInvalid,
                        ),
                        RuntimeReceiptState::Denied,
                        None,
                    )
                }
            })?;
        Ok(OperationSuccess {
            state: RuntimeReceiptState::Completed,
            terminal: None,
            result: RuntimeResult::RunsQueried {
                page: Box::new(page),
            },
            failure_outcome: None,
        })
    }

    /// Workflow #285 R9a (`runtime-client` 58; `contracts/ledger-observer.md` §11.12): of `runs`, those
    /// the ledger says some records of were reclaimed (`GlobalLedger::reclaimed_runs`, read apart from
    /// the writer). A run whose own row does not read is in the answer with the code of why; a read that
    /// fails as a whole fails this request alone, with the ledger's code. Records nothing.
    pub(super) fn reclaimed_runs(
        &self,
        runs: &[actingcommand_contract::RunId],
    ) -> Result<OperationSuccess, RequestFailure> {
        let runs = self.ledger.reclaimed_runs(runs).map_err(|error| {
            RequestFailure::request(
                RuntimeHostError::relayed_request(
                    error.code(),
                    ContractLocation::ReclaimedRuns.as_str(),
                    RuntimeErrorCode::RuntimeUnavailable,
                ),
                RuntimeReceiptState::Failed,
                None,
            )
        })?;
        Ok(OperationSuccess {
            state: RuntimeReceiptState::Completed,
            terminal: None,
            result: RuntimeResult::ReclaimedRunsRead {
                view: actingcommand_contract::ReclaimedRunsView { runs },
            },
            failure_outcome: None,
        })
    }

    /// The `Status` answer of a request that came on `channel`. Workflow #511 HOSTDESK-1: after
    /// the sampled projection, its member `emulator_host` ([`Self::emulator_host_status`]); FGBG-1:
    /// with `pending_move` when the request asked it (`with_pending_move`). Workflow #526 standby
    /// read: with the instances' `standby` when it asked that (`with_standby`), read inside the same
    /// sampling ([`Self::standby_statuses`]), or, when an idle check kept them longer than a status
    /// waits, with why in their place (`standby_unread`) and everything else as it is; a request that
    /// does not ask takes none of its locks.
    pub(super) fn control_plane_status(
        &self,
        channel: Option<actingcommand_contract::ChannelBinding>,
        with_pending_move: bool,
        with_pause_expiry: bool,
        with_handset_bindings: bool,
        with_standby: bool,
    ) -> Result<OperationSuccess, RequestFailure> {
        // Older consoles refuse the deadline. Only this Status can opt in; other connections
        // (including the Lab's via the UI) already receive it under revision 28.
        let show_expiry = with_pause_expiry || !bound_to_console(channel.as_ref());
        let (state, source) = self.observe_runtime_state(|| {
            let status =
                self.control_plane_status_projection(show_expiry, with_handset_bindings)?;
            let status = if with_standby {
                let standbys = self
                    .standby_statuses(status.instances())
                    .map_err(RequestFailure::poison_without_terminal)?;
                match standbys {
                    Some(standbys) => status.with_standby(standbys),
                    None => status
                        .with_standby_unread(actingcommand_contract::StandbyUnread::IdleCheckBusy),
                }
            } else {
                status
            };
            Ok(actingcommand_contract::RuntimeObservedState::ControlPlane { status })
        })?;
        let actingcommand_contract::RuntimeObservedState::ControlPlane { status } = state else {
            return Err(RequestFailure::poison_without_terminal(ledger_error(
                HostLocation::RuntimeStateObservationKind,
            )));
        };
        let status = status
            .with_source(source)
            .map_err(|_| {
                RequestFailure::poison_without_terminal(ledger_error(
                    HostLocation::RuntimeStateSource,
                ))
            })?
            .with_emulator_host(self.emulator_host_status(channel, with_pending_move)?);
        Ok(OperationSuccess {
            state: RuntimeReceiptState::Completed,
            terminal: None,
            result: RuntimeResult::Status { status },
            failure_outcome: None,
        })
    }

    /// Workflow #511 HOSTDESK-1 (since 0.12.114, `runtime-client` 18;
    /// `contracts/emulator-control.md`, "Where the emulator host runs"): one bounded, read-only
    /// read of where the emulator host program runs, made for this answer, on the request's own
    /// thread (no thread of its own) and stamped with the Runtime's clock when it ended; `None`
    /// where the provider has no emulator host to read, and on a connection bound to no channel.
    /// HOSTDESK-2: beside the read, the `emulator_host` section in effect (`next_start`,
    /// `background_desktop`) and why the read differs from it (`mismatch`). The answer records
    /// nothing and holds nothing: a start decision reads for itself.
    ///
    /// FGBG-1 (`runtime-client` [18, 25]; `emulator_host_move.rs`): the read made for an answer is
    /// kept as the latest one. A connection bound to `ui`, or one that came `via` the UI, is not
    /// read for: it is answered the latest read a poll of the emulator watch or another answer
    /// kept (`None` before the first), in revision 18's shape unless it asked more. Whatever the
    /// channel, `pending_move` is answered only to a request that asked it (`with_pending_move`),
    /// from the read the answer carries, while the host program runs on another desktop than the
    /// setting's; a request without the member gets `emulator_host` in revision 18's shape alone.
    fn emulator_host_status(
        &self,
        channel: Option<actingcommand_contract::ChannelBinding>,
        with_pending_move: bool,
    ) -> Result<Option<actingcommand_contract::EmulatorHostStatus>, RequestFailure> {
        let Some(binding) = channel else {
            return Ok(None);
        };
        let console = binding.channel == actingcommand_contract::RuntimeChannel::Ui
            || binding.via == Some(actingcommand_contract::ChannelVia::Ui);
        let read = if console {
            self.kept_emulator_host_read()
                .map_err(RequestFailure::poison_without_terminal)?
        } else {
            let Some(placement) = self.execution()?.read_emulator_host() else {
                self.keep_emulator_host_read(None)
                    .map_err(RequestFailure::poison_without_terminal)?;
                return Ok(None);
            };
            let observed_at_unix_ms = self
                .clock
                .sample()
                .map_err(RequestFailure::poison_without_terminal)?
                .unix_ms;
            let read = super::emulator_host_move::KeptHostRead {
                placement,
                observed_at_unix_ms,
            };
            self.keep_emulator_host_read(Some(read.clone()))
                .map_err(RequestFailure::poison_without_terminal)?;
            Some(read)
        };
        let Some(super::emulator_host_move::KeptHostRead {
            placement,
            observed_at_unix_ms,
        }) = read
        else {
            return Ok(None);
        };
        let settings = self
            .emulator_host_settings()
            .map_err(RequestFailure::poison_without_terminal)?;
        let mismatch = actingcommand_device::placement_mismatch(
            &placement,
            actingcommand_device::target_desktop(settings.next_start, &settings.background_desktop),
        );
        let pending_move = if with_pending_move {
            self.pending_move(&placement, settings.next_start, mismatch)
                .map_err(RequestFailure::poison_without_terminal)?
        } else {
            None
        };
        Ok(Some(actingcommand_contract::EmulatorHostStatus {
            observed_at_unix_ms,
            placement,
            next_start: settings.next_start,
            background_desktop: settings.background_desktop,
            mismatch,
            pending_move,
        }))
    }

    /// Samples a status read from memory (Workflow #383 AO-4q). It appends no ledger record:
    /// the source names the ledger's committed head, read inside the sampling interval, and the
    /// interval itself (register W1). The two stores' (lineage, revision) stay absent until
    /// AO-3 gives the stores their revisions. Workflow #389 MCP-4: the instance fact read samples
    /// its answer the same way.
    pub(super) fn observe_runtime_state<T>(
        &self,
        sample: impl FnOnce() -> Result<T, RequestFailure>,
    ) -> Result<(T, actingcommand_contract::RuntimeStateSource), RequestFailure> {
        let sampled_started_at_unix_ms = self
            .clock
            .sample()
            .map_err(RequestFailure::poison_without_terminal)?
            .unix_ms;
        let state = sample()?;
        // #422 W1-8 (P30; #422 6463703245): the head the writer last published, read without a
        // writer command, so a status, a monitor status or a project read never waits behind the
        // writer's work. #411 A51 (R3): a ledger without a published point reads the writer's
        // head, and a head the writer did not answer in time fails only this read; the next
        // status reads it again.
        let ledger_committed_head = self
            .ledger
            .published_head()
            .map_err(|error| ledger_read_failure(&error, HostLocation::RuntimeStateSource))?;
        let sampled_completed_at_unix_ms = self
            .clock
            .sample()
            .map_err(RequestFailure::poison_without_terminal)?
            .unix_ms;
        let source = actingcommand_contract::RuntimeStateSource {
            instance_facts: None,
            runtime_facts: None,
            ledger_committed_head,
            sampled_started_at_unix_ms,
            sampled_completed_at_unix_ms,
        };
        source.validate().map_err(|_| {
            RequestFailure::poison_without_terminal(ledger_error(HostLocation::RuntimeStateSource))
        })?;
        Ok((state, source))
    }

    /// The control plane's status. Only a direct Status can opt in to handset bindings.
    pub(super) fn control_plane_status_projection(
        &self,
        with_pause_expiry: bool,
        with_handset_bindings: bool,
    ) -> Result<RuntimeControlPlaneStatus, RequestFailure> {
        let now = self
            .monotonic_ms()
            .map_err(RequestFailure::poison_without_terminal)?;
        // The game of each configured policy identity (Workflow #308 slice 4a-2), read and
        // released before the registry lock; a host without policy inputs names no game.
        let configured_games = lock(
            &self.policy_inputs,
            HostLocation::ReadRuntimeStatusPolicyGames,
        )?
        .as_ref()
        .map(|inputs| {
            inputs
                .instance_identities()
                .map(|identity| (identity.instance_id.to_owned(), identity.game_id.to_owned()))
                .collect::<BTreeMap<_, _>>()
        })
        .unwrap_or_default();
        // Workflow #191 ps1: the scheduling pauses, read and released before the registry lock.
        let scheduling_pause = lock(
            &self.scheduling_pause,
            HostLocation::ReadRuntimeStatusSchedulingPause,
        )?
        .clone();
        // Workflow #403: the resource fences, read and released before the registry lock.
        let resource_fences = self
            .resource_fence_statuses()
            .map_err(RequestFailure::poison_without_terminal)?;
        // #411 A35-S5: the ladders whose hold waits, read and released before the registry lock.
        let ladder_busy_holds = self
            .ladder_busy_hold_statuses(now)
            .map_err(RequestFailure::poison_without_terminal)?;
        // Workflow #429 R-0b (register §1.238): what each instance does now, from memory only (no
        // ledger read), read and released before the registry lock.
        let mut activities = self
            .instance_activities_shown()
            .map_err(RequestFailure::poison_without_terminal)?;
        // Workflow #432 AGT-1b: the delivery of the Runtime's messages, from memory only; absent
        // with no `agent_wake` section.
        let agent_wake = self
            .agent_wake_status()
            .map_err(RequestFailure::poison_without_terminal)?;
        // Slice #324-r1: the admitted resource packages, by alias; Workflow #513 B1-0: read from
        // the instance table before the registry lock.
        let resource_packages = self
            .instance_resource_packages()
            .map_err(RequestFailure::poison_without_terminal)?;
        // Resolve only metadata before taking the scheduler lock. Identity checks and the
        // registered instance set are shared with device-facing admission; they run under
        // the registry lock so an endpoint rebinding is never observed half-applied.
        let registered = lock(
            &self.registered_instances,
            HostLocation::ReadRuntimeStatusRegistry,
        )?;
        let instances = registered
            .values()
            .map(|instance| {
                let resolved = self.resolve_registered_backend(instance)?;
                Ok((instance.clone(), resolved))
            })
            .collect::<Result<Vec<_>, RequestFailure>>()?;
        // Group membership changes under this same lock. Take the names from the instance
        // table (a leaf) before releasing it, but fingerprint only the copies, outside both locks.
        let groups = with_handset_bindings
            .then(|| self.device_group_names())
            .transpose()?;
        drop(registered);
        let handset_bindings = groups
            .map(|groups| self.status_handset_bindings(&instances, groups))
            .transpose()?;
        // Workflow #437 G1 fix round 1 (`contracts/device-group.md`, "A failure stays where it
        // belongs"): the member each member's device is held for (its alias), read from the fences
        // before the scheduler lock; an instance alone on its device has none.
        let aliases = instances
            .iter()
            .map(|(instance, _)| (instance.instance_id(), instance.instance_alias.clone()))
            .collect::<BTreeMap<_, _>>();
        let mut device_holds = BTreeMap::new();
        for instance_id in aliases.keys() {
            if let Some(alias) = self
                .device_held_for(*instance_id)
                .map_err(RequestFailure::poison_without_terminal)?
                .and_then(|fenced| aliases.get(&fenced))
            {
                device_holds.insert(*instance_id, alias.clone());
            }
        }
        let scheduler = lock(&self.scheduler, HostLocation::ReadRuntimeStatusScheduler)?;
        let mut projected = Vec::with_capacity(instances.len());
        for (instance, resolved) in instances {
            let instance_id = instance.instance_id();
            let active = scheduler.active_lease(instance_id);
            let queued_request_count =
                u32::try_from(scheduler.queued_count(instance_id)).map_err(|_| {
                    RequestFailure::poison_without_terminal(RuntimeHostError::fatal(
                        HostCode::RuntimeStatusQueueCountOverflow,
                        HostLocation::ProjectRuntimeControlPlaneStatus,
                        RuntimeErrorCode::RuntimeHalted,
                    ))
                })?;
            // The port identifies the instance in the ledger only when it was configured as
            // HOST:PORT; a serial-configured target, a pending discovery binding or no ADB
            // endpoint carries no port.
            let adb_port = instance
                .bound_adb_endpoint()
                .filter(|endpoint| !endpoint.serial_configured())
                .map(ResolvedAdbEndpoint::port);
            let resource_package = resource_packages.get(&instance.instance_alias).cloned();
            let game_id = configured_games.get(&instance.instance_alias).cloned();
            // #480 PG-2e (register §1.485): the instance's pause with its mode and, before stage
            // `released`, what its own latest check noted in its way, from the copy of the pause
            // table read above: no check runs here and no other lock is taken.
            let pause = scheduling_pause
                .answered_instance_state(&instance.instance_alias, with_pause_expiry);
            let resource_fence = resource_fences.get(&instance_id).cloned();
            let device_held = device_holds.remove(&instance_id).map(|alias| {
                actingcommand_contract::InstanceDeviceHeld {
                    device_group_wait: actingcommand_contract::DeviceHeldWait::CloseUnconfirmed,
                    alias,
                }
            });
            // Workflow #390 九处-1: the emulator as the Runtime last read it.
            let emulator_state = instance.emulator_state;
            let ladder_busy_hold = ladder_busy_holds.get(&instance_id).copied();
            let activity = activities.remove(&instance_id);
            projected.push(
                RuntimeInstanceStatus::new(
                    instance.instance_alias,
                    instance_id,
                    active.is_some(),
                    queued_request_count,
                    scheduler.cooldown_active(instance_id, now),
                    active
                        .as_ref()
                        .is_some_and(|lease| lease.destructive_step_active()),
                    active
                        .as_ref()
                        .is_some_and(|lease| lease.preempt_requested()),
                )
                .map_err(|_| {
                    RequestFailure::poison_without_terminal(RuntimeHostError::fatal(
                        HostCode::RuntimeStatusProjectionInvalid,
                        HostLocation::ProjectRuntimeControlPlaneStatus,
                        RuntimeErrorCode::RuntimeHalted,
                    ))
                })?
                .with_backend_metadata(resolved.provenance(), resolved.capabilities().cloned())
                .with_adb_port(adb_port)
                .with_resource_package(resource_package)
                .with_game_id(game_id)
                .and_then(|status| status.with_pause(pause))
                .map(|status| {
                    status
                        .with_resource_fence(resource_fence)
                        .with_device_held(device_held)
                        .with_emulator_state(emulator_state)
                        .with_ladder_busy_hold(ladder_busy_hold)
                        .with_activity(activity)
                })
                .map_err(|_| {
                    RequestFailure::poison_without_terminal(RuntimeHostError::fatal(
                        HostCode::RuntimeStatusProjectionInvalid,
                        HostLocation::ProjectRuntimeControlPlaneStatus,
                        RuntimeErrorCode::RuntimeHalted,
                    ))
                })?,
            );
        }
        drop(scheduler);
        let status = RuntimeControlPlaneStatus::new(self.owner_epoch, projected)
            .and_then(|status| status.with_scheduling_pause(scheduling_pause.global_state()))
            .map(|status| status.with_agent_wake(agent_wake))
            .map_err(|_| {
                RequestFailure::poison_without_terminal(RuntimeHostError::fatal(
                    HostCode::RuntimeStatusProjectionInvalid,
                    HostLocation::ProjectRuntimeControlPlaneStatus,
                    RuntimeErrorCode::RuntimeHalted,
                ))
            })?;
        match handset_bindings {
            Some(rows) => status
                .with_handset_bindings(rows)
                .map_err(|_| bindings_unavailable(HostCode::RuntimeStatusProjectionInvalid)),
            None => Ok(status),
        }
    }

    /// All registered handsets, including those with no phone or no link. A handset's audit
    /// label does not change on rebinding, so compare the actual provider and registration
    /// bindings too. Neither a missing endpoint nor a failed fingerprint means unbound.
    pub(super) fn status_handset_bindings(
        &self,
        instances: &[(RegisteredInstance, crate::ResolvedExecutionInstance)],
        mut groups: BTreeMap<String, String>,
    ) -> Result<Vec<RuntimeHandsetBinding>, RequestFailure> {
        let mut rows = Vec::new();
        for (instance, resolved) in instances {
            if instance.provenance() == ExecutionBackendProvenance::FixtureSimulation {
                continue;
            }
            let (Some(registered), Some(actual)) =
                (instance.adb_endpoint.as_ref(), resolved.adb_endpoint())
            else {
                return Err(bindings_unavailable(
                    HostCode::RuntimeInstanceRegistryIncomplete,
                ));
            };
            let handset = registered.bound().and_then(ResolvedAdbEndpoint::handset);
            if handset != actual.bound().and_then(ResolvedAdbEndpoint::handset) {
                return Err(bindings_unavailable(
                    HostCode::RuntimeInstanceIdentityMismatch,
                ));
            }
            let Some(handset) = handset else {
                continue;
            };
            let device_key = match handset {
                HandsetEndpoint::Bound(phone) => {
                    let serial = phone.serial().adb_arg();
                    if !actingcommand_contract::device_serial_valid(serial) {
                        return Err(bindings_unavailable(
                            HostCode::RuntimeStatusProjectionInvalid,
                        ));
                    }
                    let key = self
                        .events
                        .fingerprinter()
                        .fingerprint(SecretField::DeviceSerial, serial)
                        .map_err(|_| bindings_unavailable(HostCode::EventFingerprinterFailed))?;
                    Some(key.as_str().to_owned())
                }
                HandsetEndpoint::Ios(Some(phone)) => Some(phone.device_key().as_str().to_owned()),
                HandsetEndpoint::Unbound | HandsetEndpoint::Ios(None) => None,
            };
            rows.push(RuntimeHandsetBinding {
                instance_id: instance.instance_id(),
                instance_alias: instance.instance_alias.clone(),
                system: handset.system(),
                device_group: groups.remove(&instance.instance_alias),
                device_key,
            });
        }
        Ok(rows)
    }

    pub(super) fn monitor_status(&self) -> Result<OperationSuccess, RequestFailure> {
        let (state, source) = self.observe_runtime_state(|| {
            let status = lock(self.monitor_registry()?, HostLocation::ReadMonitorRegistry)?
                .status(self.owner_epoch)
                .map_err(RequestFailure::poison_without_terminal)?;
            Ok(actingcommand_contract::RuntimeObservedState::Monitor { status })
        })?;
        let actingcommand_contract::RuntimeObservedState::Monitor { status } = state else {
            return Err(RequestFailure::poison_without_terminal(ledger_error(
                HostLocation::MonitorStateObservationKind,
            )));
        };
        let status = status.with_source(source).map_err(|_| {
            RequestFailure::poison_without_terminal(ledger_error(HostLocation::MonitorStateSource))
        })?;
        Ok(OperationSuccess {
            state: RuntimeReceiptState::Completed,
            terminal: None,
            result: RuntimeResult::MonitorStatus { status },
            failure_outcome: None,
        })
    }
}

/// A read that cannot establish all bindings fails as a whole, without any device detail.
fn bindings_unavailable(code: HostCode) -> RequestFailure {
    RequestFailure::request(
        RuntimeHostError::request(
            code,
            HostLocation::ProjectRuntimeControlPlaneStatus,
            RuntimeErrorCode::RuntimeUnavailable,
        ),
        RuntimeReceiptState::Failed,
        None,
    )
}

fn project_interface_failure(error: RuntimeHostError) -> RequestFailure {
    if error.is_fatal() {
        RequestFailure::poison_without_terminal(error)
    } else {
        RequestFailure::request(error, RuntimeReceiptState::Denied, None)
    }
}

/// #419 SUB-LAG-1: whether `error` ended a subscription because its subscriber fell behind
/// (`subscription_lagged`, which the ledger never makes fatal). Every other end of a subscription
/// is handled as before: a writer failure stays fatal.
fn lagged_subscription(error: &actingcommand_ledger::GlobalLedgerError) -> bool {
    !error.is_fatal()
        && error.code() == actingcommand_ledger::LedgerCode::SubscriptionLagged.as_str()
}

/// #419 SUB-LAG-1 (register §1.261): a subscription whose subscriber fell behind ends only its
/// request. It is answered `failed`, not fatal, with `subscription_lagged` on top
/// (`runtime_unavailable` its Runtime code), the ledger's values (`ledger_sequence`, the event its
/// live queue could not take), this request's operation and `resume_after_sequence`, the cursor to
/// subscribe again from. Nothing latches: the writer, the other subscribers and the Runtime go on.
fn lagged_subscription_failure(
    error: &actingcommand_ledger::GlobalLedgerError,
    resume_after_sequence: u64,
) -> RequestFailure {
    let lagged = RuntimeHostError::relayed_request(
        error.code(),
        HostLocation::ReceiveRuntimeSubscription.as_str(),
        RuntimeErrorCode::RuntimeUnavailable,
    )
    .with_outcome_values(|outcome| {
        error
            .outcome_values()
            .cloned()
            .map_or(outcome, |ledger| {
                ledger.operation(HostLocation::ReceiveRuntimeSubscription)
            })
            .resume_after_sequence(resume_after_sequence)
    });
    RequestFailure::request(lagged, RuntimeReceiptState::Failed, None)
}

/// PAUSE-EXPIRY (`runtime-client` 28; `contracts/scheduling-pause.md`, "Status"): whether a request
/// came on a connection bound to `ui` (the console's). It gets a deadline only in a Status that
/// asks for it (revision 49), never in the values of the refusal `scheduling_pause_held_until_deadline`.
/// Fix round 2 (the review's G3): a connection of the Lab channel that came `via` the UI is the
/// Lab's (`via` is taken on that channel alone), whose reader of the same build reads the member,
/// so it is answered as every other Lab connection, and a recording the console starts through the
/// Lab sees the deadline and refuses to borrow the pause.
pub(super) fn bound_to_console(channel: Option<&actingcommand_contract::ChannelBinding>) -> bool {
    channel.is_some_and(|binding| binding.channel == actingcommand_contract::RuntimeChannel::Ui)
}

#[cfg(test)]
thread_local! {
    /// #419 SUB-LAG-1, tests: the hook run on this thread right after the next event subscription
    /// registered and before it receives anything (a test commits more events in it than the
    /// subscriber's live queue holds, so the subscriber falls behind).
    pub(crate) static AFTER_SUBSCRIBE_FOR_TEST: super::AroundReadForTest =
        const { std::cell::RefCell::new(None) };
}
