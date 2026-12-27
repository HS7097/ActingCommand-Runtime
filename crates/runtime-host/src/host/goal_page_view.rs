// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #455 RR4b-1 (register §1.557; `contracts/runtime-interface.md`, "Goal request kinds";
//! `runtime-client` 15): `GoalPageView`, one page of one part of an application's goal page, the
//! records with their positions, a table's options or one ladder's positions, which `GoalView`
//! does not say (`GoalView` stays byte for byte as it is). The read takes:
//!
//! - from memory, before the gates, as `GoalView` does: the instance's game, what the scheduler
//!   workbench keeps of the game root (its `goals.json` and `goal-tables.json` as read, and what the
//!   needs read of it, `records_root`, the one function both call) and the digest of the procedure
//!   manifest in place;
//! - under the policy outcome gate, the policy and the fact write gate, in that order, the locks
//!   the evaluation's needs are computed under: the authoritative projection with its pools'
//!   readings, the handed runs at its position, the active catalog and the remedy table; from the
//!   fact store, under its lock, the instance's two goal records (the page's version, as
//!   `GoalView`'s) and the progress lists the walk reads, through the needs' own sources and the
//!   evaluator's projection (`NeedsProjection`);
//!
//! then answers `crate::goal_page::read_part`. Until what the page is judged by is in memory the
//! page answers `GoalView`'s word (`not_checked_yet`, `root_failing` or `no_schedule`) and no row;
//! fix round 1: a request with a cursor is then refused `goal_page_view_declaration_absent`, with
//! the word and the page's version. It records nothing and stores nothing.
//!
//! Workflow #455 RR4b-2 with RR4b-L (register §1.562; `runtime-client` 16): the parts `needs`,
//! `items` and `lines` take none of those gates, make no projection and compute no need. They read
//! the same memory before the policy, then under the policy's lock alone the catalogue in force,
//! whether the remedy table is kept (fix round 1: judged where the policy keeps it, no table
//! copied) and what the policy host keeps of the last evaluation for the part, then under the fact
//! store's lock alone the instance's two goal records (the page's version, when the records were
//! set, the stored targets), and answer `crate::goal_page_needs::read_kept_part`; a page not in
//! memory is answered as above.
//!
//! Workflow #522 BOOK-B5-3 (`runtime-client` 41): a page of `needs` asked with `with_book` also
//! says which holdings of its numbers came from the instance's resource book. That is part of what
//! the policy host keeps of the evaluation: no book is read for the page, and nothing is noted.

use super::goals::{
    StoredRecord, goal_declaration, kept_remedy_table, page_in_memory, page_sources, page_version,
    remedy_table_kept, unchecked_state,
};
use super::planning::planning_request_failure;
use super::record_needs::HostSources;
use super::request_timing::lock_for_read;
use super::standard_pack_schedule::records_root;
use super::*;
use crate::codes::{GoalPageCode, HostCode, HostLocation};
use crate::goal_page::{PageFailure, PageRead, PageState, entries_digest, page_head, read_part};
use crate::goal_page_needs::{
    KeptLines, KeptNeeds, KeptRows, KeptState, line_rows, read_kept_part,
};
use crate::goal_records::StoredGoalRecords;
use actingcommand_contract::codes::RuntimeContractCode;
use actingcommand_contract::{
    GOAL_RECORDS_FACT_KEY, GoalPageCursor, GoalPagePart, GoalPageTables, GoalPageView,
    GoalTablesRead, RESOURCE_TARGETS_FACT_KEY,
};
use actingcommand_policy::{InstanceSnapshot, NeedsProjection, stored_goal_record};

const OPERATION: HostLocation = HostLocation::GoalPageView;

/// Workflow #455 RR4b-2 fix round 1 (register §1.562): what a page of `needs` or `items`, or of
/// `lines`, reads of what the policy host keeps of the last evaluation.
enum KeptPart {
    Needs(KeptNeeds),
    Lines(KeptLines),
}

impl HostShared {
    /// `GoalPageView` (Workflow #455 RR4b-1): see the module's description. An alias no instance
    /// has is Denied `instance_unknown`; every refusal is Denied and records nothing. Workflow
    /// #455 RR4b-2: the parts `needs`, `items` and `lines` are read apart
    /// ([`Self::goal_page_kept_read`]). Workflow #522 BOOK-B5-3: `with_book` is asked of `needs`;
    /// every other part answers as without it.
    pub(super) fn goal_page_view(
        &self,
        instance_alias: &str,
        part: &GoalPagePart,
        cursor: Option<&GoalPageCursor>,
        limit: Option<u32>,
        with_book: bool,
    ) -> Result<OperationSuccess, RequestFailure> {
        self.resolve_instance(instance_alias)?;
        let read = if part.pages_set() {
            self.goal_page_kept_read(instance_alias, part, cursor, limit, with_book)
        } else {
            self.goal_page_view_read(instance_alias, part, cursor, limit)
        };
        read.map(|page| OperationSuccess {
            state: RuntimeReceiptState::Completed,
            terminal: None,
            result: RuntimeResult::GoalPageViewed {
                page: Box::new(page),
            },
            failure_outcome: None,
        })
        .map_err(planning_request_failure)
    }

    /// Workflow #455 RR4b-2 with RR4b-L (register §1.562; module doc): one page of `needs`,
    /// `items` or `lines`. Before the policy, as `records` reads them: the instance as the policy
    /// inputs configure it (an alias they do not configure is
    /// `resource_target_view_instance_unconfigured`, as for every part), what the workbench keeps
    /// of its game root and the procedure manifest's digest. Then the policy's lock alone, then the
    /// fact store's lock alone, one after the other; no gate, no projection, no need computed.
    fn goal_page_kept_read(
        &self,
        instance_alias: &str,
        part: &GoalPagePart,
        cursor: Option<&GoalPageCursor>,
        limit: Option<u32>,
        with_book: bool,
    ) -> RuntimeHostResult<GoalPageView> {
        let sample = self.runtime_clock_sample()?;
        let instance = self.page_instance(instance_alias)?;
        let goal_roots = self.standard_pack_goal_roots()?;
        let manifest_digest = lock(&self.procedure_manifest, OPERATION)?
            .as_ref()
            .map(|manifest| manifest.digest());
        let root = goal_roots
            .as_ref()
            .and_then(|roots| roots.roots.get(&instance.game_id));
        let needs_root = root.map(records_root);
        let tables = page_tables(root);
        let scope = FactScope::Instance {
            instance_id: instance_alias.to_owned(),
        };
        // The catalogue in force, whether the remedy table is kept (judged on the table where the
        // policy keeps it: fix round 1, no table is copied) and the copy of what the last
        // evaluation handed out for the part, under the policy's lock alone.
        let (catalog, table_kept, kept) = {
            let policy = lock_for_read(self.policy()?, OPERATION)?;
            let catalog = policy.active_loaded();
            let table_kept = policy.remedy_table().is_some_and(|table| {
                remedy_table_kept(table, catalog.as_ref(), manifest_digest.as_deref())
            });
            let kept = if matches!(part, GoalPagePart::Lines) {
                KeptPart::Lines(policy.kept_goal_lines(instance_alias))
            } else {
                KeptPart::Needs(policy.kept_goal_needs(instance_alias))
            };
            (catalog, table_kept, kept)
        };
        // The two goal records, under the fact store's lock alone.
        let (record, records, records_set_at_unix_ms) = {
            let store = lock_for_read(&self.facts, OPERATION)?;
            (
                StoredRecord::of(&store, &scope, RESOURCE_TARGETS_FACT_KEY),
                StoredRecord::of(&store, &scope, GOAL_RECORDS_FACT_KEY),
                store
                    .active_record(&scope, GOAL_RECORDS_FACT_KEY)
                    .map(|stored| stored.observed_at_unix_ms),
            )
        };
        let version = page_version(&record, &records).1;
        let Some(catalog) =
            catalog.filter(|_| page_in_memory(table_kept, goal_roots.as_ref(), root.is_some()))
        else {
            let unread = goal_roots
                .as_ref()
                .and_then(|roots| roots.unread.get(&instance.game_id));
            let (problem, declaration) = unchecked_state(unread);
            if cursor.is_some() {
                return Err(self.page_refused(PageFailure::DeclarationAbsent { problem }, version));
            }
            return Ok(page_head(
                instance_alias,
                &instance.game_id,
                version,
                declaration,
                tables,
                sample.unix_ms,
            ));
        };
        let (declaration, accepted) = goal_declaration(root.map(|root| &root.goals));
        let needs_tables = needs_root.as_ref().and_then(|root| root.tables.as_ref());
        let now = KeptState {
            tables_sha256: needs_tables.map(|(_, sha256)| sha256.clone()),
            entries_sha256: entries_digest(accepted.as_ref()),
        };
        let rows = match kept {
            KeptPart::Lines(kept) => {
                let stored = stored_goal_record(
                    record.rows.as_deref(),
                    record.expires_at_unix_ms,
                    instance_alias,
                );
                KeptRows::of_lines(
                    line_rows(
                        catalog.compiled(),
                        &instance,
                        &stored,
                        accepted.as_ref(),
                        &kept.judged,
                    ),
                    kept.evaluated_at_unix_ms,
                )
            }
            KeptPart::Needs(kept) => KeptRows::of_needs(
                &kept,
                matches!(part, GoalPagePart::Items),
                records_set_at_unix_ms,
                needs_tables.map(|(tables, _)| tables.as_ref()),
                now.tables_sha256.as_deref(),
                with_book,
            ),
        };
        let head = page_head(
            instance_alias,
            &instance.game_id,
            version,
            declaration,
            tables,
            sample.unix_ms,
        );
        read_kept_part(head, &now, rows, part, cursor, limit)
            .map_err(|failure| self.page_refused(failure, version))
    }

    /// Workflow #455 RR4b-L: the instance `instance_alias` as the policy inputs configure it, which
    /// the goal page's game is read from too (`page_game`): the scope a stored target's pool is
    /// resolved by.
    fn page_instance(&self, instance_alias: &str) -> RuntimeHostResult<InstanceSnapshot> {
        lock(&self.policy_inputs, OPERATION)?
            .as_ref()
            .and_then(|inputs| {
                inputs
                    .facts()
                    .instances
                    .iter()
                    .find(|instance| instance.instance_id == instance_alias)
                    .cloned()
            })
            .ok_or_else(|| {
                RuntimeHostError::request(
                    HostCode::ResourceTargetViewInstanceUnconfigured,
                    OPERATION,
                    RuntimeErrorCode::InstanceUnknown,
                )
            })
    }

    fn goal_page_view_read(
        &self,
        instance_alias: &str,
        part: &GoalPagePart,
        cursor: Option<&GoalPageCursor>,
        limit: Option<u32>,
    ) -> RuntimeHostResult<GoalPageView> {
        let sample = self.runtime_clock_sample()?;
        let time = EvaluationTime {
            unix_ms: sample.unix_ms,
            monotonic_ms: sample.monotonic_ms,
        };
        let game_id = self.page_game(instance_alias, OPERATION)?;
        // Read before the policy, as the goal page reads the roots (the workbench's check holds
        // its state while it locks the policy).
        let goal_roots = self.standard_pack_goal_roots()?;
        let manifest_digest = lock(&self.procedure_manifest, OPERATION)?
            .as_ref()
            .map(|manifest| manifest.digest());
        let root = goal_roots
            .as_ref()
            .and_then(|roots| roots.roots.get(&game_id));
        let needs_root = root.map(records_root);
        let tables = page_tables(root);
        let scope = FactScope::Instance {
            instance_id: instance_alias.to_owned(),
        };
        // The gates the evaluation computes the needs under (lock order: policy_outcome_gate ->
        // policy -> fact_write_gate -> the fact store).
        let _outcome_gate = lock_for_read(&self.policy_outcome_gate, OPERATION)?;
        let mut policy = lock_for_read(self.policy()?, OPERATION)?;
        let outcome_keys = policy.outcome_key_snapshot()?;
        let _fact_gate = lock_for_read(&self.fact_write_gate, OPERATION)?;
        let (facts, _, readings) = self.project_authoritative_policy_inputs_under_gate(
            &mut policy,
            OPERATION,
            &outcome_keys,
            None,
        )?;
        let handed = policy.handed_runs(facts.ledger_position);
        let catalog = policy.active_loaded();
        let table = kept_remedy_table(
            policy.built_table(),
            catalog.as_ref(),
            manifest_digest.as_deref(),
        );
        let store = lock(&self.facts, OPERATION)?;
        let record = StoredRecord::of(&store, &scope, RESOURCE_TARGETS_FACT_KEY);
        let records = StoredRecord::of(&store, &scope, GOAL_RECORDS_FACT_KEY);
        let version = page_version(&record, &records).1;
        let Some(sources) =
            page_sources(catalog, table.as_ref(), goal_roots.as_ref(), root.is_some())
        else {
            let unread = goal_roots
                .as_ref()
                .and_then(|roots| roots.unread.get(&game_id));
            let (problem, declaration) = unchecked_state(unread);
            // Fix round 1: such a page holds nothing of its part, so the pages before a cursor
            // cannot go on over it; its declaration did not move (the tables' sha256 is still the
            // cursor's), which is a cause of its own.
            if cursor.is_some() {
                return Err(self.page_refused(PageFailure::DeclarationAbsent { problem }, version));
            }
            return Ok(page_head(
                instance_alias,
                &game_id,
                version,
                declaration,
                tables,
                sample.unix_ms,
            ));
        };
        let (declaration, accepted) = goal_declaration(root.map(|root| &root.goals));
        let projection =
            NeedsProjection::new(sources.catalog.compiled(), &facts, &readings, time, &handed)
                .map_err(|error| {
                    RuntimeHostError::request(
                        HostCode::PolicyEvaluationRejected,
                        OPERATION,
                        RuntimeErrorCode::InvalidRequest,
                    )
                    .with_native_detail(error.to_string())
                })?;
        let host_sources = HostSources {
            store: &store,
            scope,
            instance_id: instance_alias,
            projection: &projection,
        };
        let stored = StoredGoalRecords::read(records.rows.as_deref(), instance_alias);
        let needs_tables = needs_root.as_ref().and_then(|root| root.tables.as_ref());
        let read = PageRead {
            declaration: accepted.as_ref(),
            tables: needs_tables.map(|(tables, _)| tables.as_ref()),
            root: needs_root.as_ref(),
            stored: &stored,
            now: PageState {
                records_version: records.version,
                tables_sha256: needs_tables.map(|(_, sha256)| sha256.clone()),
                entries_sha256: entries_digest(accepted.as_ref()),
            },
        };
        let head = page_head(
            instance_alias,
            &game_id,
            version,
            declaration,
            tables,
            sample.unix_ms,
        );
        read_part(head, &read, &host_sources, part, cursor, limit)
            .map_err(|failure| self.page_refused(failure, version))
    }

    /// The refusal of a page `read_part` did not answer, the goal page's version being `version`:
    /// a cursor of more rows than the part holds `invalid_goal_page_view`; a part that names what
    /// the root does not have `goal_page_view_refused` with its word and pointer; a cursor over
    /// other stored records `goal_page_view_records_moved`, over another declaration
    /// `goal_page_view_declaration_moved`, each with `current_version`; a cursor sent to a page not
    /// in memory `goal_page_view_declaration_absent` with its state's word (`goal_problem`) and
    /// `current_version` (fix round 1); a stored row the reader took that gives back no setter or
    /// target `goal_records_record_invalid` (its daemon line written, as a composed record not read
    /// back is); a page that does not serialize `runtime_frame_encode_failed`. Workflow #455
    /// RR4b-2: a cursor of `needs`, `items` or `lines` cut from rows replaced since
    /// `goal_page_view_set_replaced` with `current_version`. Each is Denied and records nothing.
    fn page_refused(&self, failure: PageFailure, version: u64) -> RuntimeHostError {
        let refused = |code: GoalPageCode| {
            RuntimeHostError::request(code, OPERATION, RuntimeErrorCode::InvalidRequest)
        };
        match failure {
            PageFailure::Invalid => RuntimeHostError::request(
                RuntimeContractCode::InvalidGoalPageView,
                OPERATION,
                RuntimeErrorCode::InvalidRequest,
            ),
            PageFailure::Refused { problem, pointer } => refused(GoalPageCode::Refused)
                .with_outcome_values(move |outcome| {
                    outcome.goal_problem(problem).json_pointer(pointer)
                }),
            PageFailure::RecordsMoved => refused(GoalPageCode::RecordsMoved)
                .with_outcome_values(move |outcome| outcome.current_version(version)),
            PageFailure::DeclarationMoved => refused(GoalPageCode::DeclarationMoved)
                .with_outcome_values(move |outcome| outcome.current_version(version)),
            PageFailure::DeclarationAbsent { problem } => refused(GoalPageCode::DeclarationAbsent)
                .with_outcome_values(move |outcome| {
                    outcome.goal_problem(problem).current_version(version)
                }),
            PageFailure::SetReplaced => refused(GoalPageCode::SetReplaced)
                .with_outcome_values(move |outcome| outcome.current_version(version)),
            PageFailure::RecordUnread => {
                let refusal = RuntimeHostError::request(
                    HostCode::GoalRecordsRecordInvalid,
                    OPERATION,
                    RuntimeErrorCode::InvalidRequest,
                );
                self.fatal.report_warning(&refusal.daemon_outcome());
                refusal
            }
            PageFailure::Unencodable => RuntimeHostError::request(
                HostCode::RuntimeFrameEncodeFailed,
                OPERATION,
                RuntimeErrorCode::InvalidRequest,
            ),
        }
    }
}

/// What the workbench holds of the game root's `goal-tables.json` (`root`, none: nothing read of
/// it), as the page says it: absent, accepted with its sha256, refused with its sha256 and its first
/// problem at its pointer, unreadable, or not read.
fn page_tables(root: Option<&StandardPackGoalRoot>) -> GoalPageTables {
    let plain = |state| GoalPageTables {
        state,
        sha256: None,
        standard_pack_problem: None,
        json_pointer: None,
    };
    match root.map(|root| &root.goal_tables) {
        None => plain(GoalTablesRead::NotRead),
        Some(RootGoalTables::Absent) => plain(GoalTablesRead::Absent),
        Some(RootGoalTables::Accepted { sha256, .. }) => GoalPageTables {
            sha256: Some(sha256.clone()),
            ..plain(GoalTablesRead::Accepted)
        },
        Some(RootGoalTables::Refused { sha256, issues }) => {
            let first = issues.first();
            GoalPageTables {
                state: GoalTablesRead::Refused,
                sha256: Some(sha256.clone()),
                standard_pack_problem: first.map(|issue| issue.problem.as_str().to_owned()),
                json_pointer: first.map(|issue| issue.pointer.clone()),
            }
        }
        Some(RootGoalTables::Unreadable(_)) => plain(GoalTablesRead::Unreadable),
    }
}
