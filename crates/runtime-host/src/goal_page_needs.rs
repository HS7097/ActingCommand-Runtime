// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #455 RR4b-2 with RR4b-L (register §1.562; `contracts/runtime-interface.md`, "The goal
//! page's needs and lines"; `runtime-client` 16): the goal page's parts `needs`, `items` and
//! `lines`, as pure functions of what the host keeps of the last evaluation and of the stored
//! targets.
//!
//! - **What is kept** ([`KeptGoalNeeds`]): the policy host keeps, beside the not-run explanation,
//!   what the last evaluation handed out of the needs it was given
//!   (`actingcommand_policy::evaluate_with_goal_needs`): for each instance whose set it stacked, the
//!   set and the numbers of each goal's `goal_records_need` with the tasks whose term carried it;
//!   fix round 1: and the lines in effect it judged by, on which the policy host noted, from the
//!   decisions that stand, the tasks whose decision carried `spend_line_pressed` for each line's
//!   pool (`actingcommand_policy::EvaluatedNeeds::note_pressed`). Each evaluation replaces it;
//!   nothing of it is stored, and a start begins with none.
//! - **`needs`** ([`needs_rows`]): the `set` row, then one `pool` row for each pool of the set (in
//!   the set's order) with its kind and need and, where a goal carries it, that goal's numbers and
//!   the tasks it lifted, then one `note` row for each note of the set, in the order computed.
//!   Nothing is computed here that the evaluation did not compute. Workflow #522 BOOK-B5-3: for a
//!   page that asks for the book, the `set` row names the pools whose holding the evaluation took
//!   from the instance's resource book ([`booked_pools_of`]); no book is read for it.
//! - **`items`** ([`item_rows`]): the items of the accepted tables that those rows name (whose pool
//!   is a pool of the set, or that a note names), in file order, with their names.
//! - **`lines`** ([`line_rows`]): each stored target that is its pool's line, as the target's
//!   instance resolves the pool in the catalogue in force, through the policy crate's one check
//!   (`actingcommand_policy::line_pool_of`). Fix round 1: with the tasks whose decision in the
//!   last evaluation carried `spend_line_pressed` for the pool, where that evaluation judged the
//!   line at its amount ([`KeptLines`]).
//! - **The cursor**: one cut from other rows (the set's identity, or the lines' digest, moved) is
//!   refused [`PageFailure::SetReplaced`]; a new evaluation that leaves the set's identity as it
//!   was is answered with the next page.
//!
//! Nothing here reads a clock, a file, a lock or the ledger, and nothing is stored.

use std::collections::{BTreeMap, BTreeSet};

use actingcommand_contract::outcome::CodeStr;
use actingcommand_contract::{
    DeclaredGoalKind, GoalNeedGoal, GoalNeedKind, GoalNeedPending, GoalPageCursor, GoalPageDigest,
    GoalPageKept, GoalPagePart, GoalPageRow, GoalPageView, MAX_GOAL_PAGE_LIFTED,
    ResourceTargetPendingReason, StandardPackGoalTables, StandardPackGoals,
};
use actingcommand_policy::{
    CompiledCatalog, EvaluatedNeeds, InstanceNeedsTaken, InstanceSnapshot, LineJudged, NeedNumbers,
    NeedPending, PoolNeedKind, RecordNeedsNote, RecordRef, StoredGoalRecord, TargetCondition,
    line_pool_of,
};

use crate::goal_page::{PageFailure, named, page, start_of};

/// What the policy host keeps of the last evaluation for the goal page: its time, and what it gave
/// of the needs of each instance whose set it stacked, by alias; fix round 1: with the lines in
/// effect it judged and the tasks its decisions say were pressed below them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct KeptGoalNeeds {
    pub(crate) evaluated_at_unix_ms: u64,
    pub(crate) taken: EvaluatedNeeds,
}

/// Fix round 1: what a page of `lines` reads of the kept copy for one instance: the time of the
/// last evaluation (none before the first) and the lines in effect it judged there, by catalogue
/// pool id (none: no line was in effect there).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct KeptLines {
    pub(crate) evaluated_at_unix_ms: Option<u64>,
    pub(crate) judged: BTreeMap<String, LineJudged>,
}

impl KeptLines {
    /// What `kept` (none: no evaluation since the start) holds of `instance_id`'s lines.
    pub(crate) fn of(kept: Option<&KeptGoalNeeds>, instance_id: &str) -> Self {
        Self {
            evaluated_at_unix_ms: kept.map(|kept| kept.evaluated_at_unix_ms),
            judged: kept
                .and_then(|kept| kept.taken.lines(instance_id))
                .cloned()
                .unwrap_or_default(),
        }
    }
}

/// What a page of `needs` or `items` reads of the kept copy for one instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum KeptNeeds {
    /// No evaluation has run since the start.
    NotEvaluated,
    /// The last evaluation, at that time, had no set of the instance's records.
    NoRecords { evaluated_at_unix_ms: u64 },
    /// The last evaluation, at that time, gave the instance's set and its goals' numbers.
    Set {
        evaluated_at_unix_ms: u64,
        taken: Box<InstanceNeedsTaken>,
    },
}

impl KeptNeeds {
    /// What `kept` (none: no evaluation since the start) holds of `instance_id`.
    pub(crate) fn of(kept: Option<&KeptGoalNeeds>, instance_id: &str) -> Self {
        match kept {
            None => Self::NotEvaluated,
            Some(kept) => match kept.taken.get(instance_id) {
                None => Self::NoRecords {
                    evaluated_at_unix_ms: kept.evaluated_at_unix_ms,
                },
                Some(taken) => Self::Set {
                    evaluated_at_unix_ms: kept.evaluated_at_unix_ms,
                    taken: Box::new(taken.clone()),
                },
            },
        }
    }
}

/// What a cursor of the three parts is compared with besides the rows: the root's accepted
/// tables' sha256 and the digest of its records entries, as for every part.
pub(crate) struct KeptState {
    pub(crate) tables_sha256: Option<String>,
    pub(crate) entries_sha256: String,
}

/// The rows of one of the three parts, the digest a cursor of them carries (`set_sha256`), and
/// the page members that say where they come from.
pub(crate) struct KeptRows {
    pub(crate) rows: Vec<GoalPageRow>,
    pub(crate) set_sha256: Option<String>,
    pub(crate) evaluated_at_unix_ms: Option<u64>,
    pub(crate) kept_state: Option<GoalPageKept>,
}

impl KeptRows {
    /// The rows of `needs` (`items` false) or `items` (`items` true) of `kept`, the stored records
    /// set at `records_set_at_unix_ms` now (none without a record) and the accepted tables in force
    /// `tables` of the sha256 `tables_sha256`; Workflow #522 BOOK-B5-3: `with_book` whether the page
    /// asks for the book, which only the rows of `needs` answer.
    pub(crate) fn of_needs(
        kept: &KeptNeeds,
        items: bool,
        records_set_at_unix_ms: Option<u64>,
        tables: Option<&StandardPackGoalTables>,
        tables_sha256: Option<&str>,
        with_book: bool,
    ) -> Self {
        let empty = |evaluated_at_unix_ms, kept_state| Self {
            rows: Vec::new(),
            set_sha256: None,
            evaluated_at_unix_ms,
            kept_state: Some(kept_state),
        };
        match kept {
            KeptNeeds::NotEvaluated => empty(None, GoalPageKept::NotEvaluated),
            KeptNeeds::NoRecords {
                evaluated_at_unix_ms,
            } => empty(Some(*evaluated_at_unix_ms), GoalPageKept::NoRecords),
            KeptNeeds::Set {
                evaluated_at_unix_ms,
                taken,
            } => {
                let current = records_set_at_unix_ms
                    == Some(taken.set.records_observed_at_unix_ms())
                    && taken.set.tables_sha256() == tables_sha256;
                let rows = if items {
                    item_rows(taken, tables)
                } else {
                    needs_rows(*evaluated_at_unix_ms, taken, current, tables, with_book)
                };
                Self {
                    rows,
                    set_sha256: Some(set_digest(taken)),
                    evaluated_at_unix_ms: Some(*evaluated_at_unix_ms),
                    kept_state: None,
                }
            }
        }
    }

    /// The rows of `lines`, with their digest; fix round 1: and the time of the evaluation whose
    /// pressed tasks they carry (none before the first).
    pub(crate) fn of_lines(rows: Vec<GoalPageRow>, evaluated_at_unix_ms: Option<u64>) -> Self {
        let set_sha256 = Some(lines_digest(&rows));
        Self {
            rows,
            set_sha256,
            evaluated_at_unix_ms,
            kept_state: None,
        }
    }
}

/// The digest a cursor of `needs` or `items` carries: `sha256:` and the set's identity.
fn set_digest(taken: &InstanceNeedsTaken) -> String {
    format!("sha256:{}", taken.set.identity())
}

/// One page of `part` (`needs`, `items` or `lines`) of `kept` after `cursor`, at most `limit`
/// rows (`None`: the part's default), on `head`, cut as every part's page is. A cursor over
/// another declaration is [`PageFailure::DeclarationMoved`], one cut from other rows
/// [`PageFailure::SetReplaced`], one past the rows [`PageFailure::Invalid`].
pub(crate) fn read_kept_part(
    mut head: GoalPageView,
    now: &KeptState,
    kept: KeptRows,
    part: &GoalPagePart,
    cursor: Option<&GoalPageCursor>,
    limit: Option<u32>,
) -> Result<GoalPageView, PageFailure> {
    let KeptRows {
        rows,
        set_sha256,
        evaluated_at_unix_ms,
        kept_state,
    } = kept;
    let after = match cursor {
        None => 0,
        Some(cursor) => {
            if cursor.tables_sha256 != now.tables_sha256
                || cursor.entries_sha256 != now.entries_sha256
            {
                return Err(PageFailure::DeclarationMoved);
            }
            if cursor.set_sha256 != set_sha256 {
                return Err(PageFailure::SetReplaced);
            }
            cursor.after
        }
    };
    head.evaluated_at_unix_ms = evaluated_at_unix_ms;
    head.kept_state = kept_state;
    let total = rows.len();
    let start = start_of(after, total)?;
    let limit = limit.unwrap_or_else(|| part.default_limit());
    let next_at = |answered: u32| GoalPageCursor {
        records_version: None,
        tables_sha256: now.tables_sha256.clone(),
        entries_sha256: now.entries_sha256.clone(),
        part_sha256: part.digest(),
        after: answered,
        set_sha256: set_sha256.clone(),
    };
    page(
        head,
        total,
        after,
        limit,
        rows.into_iter().skip(start).map(Ok),
        next_at,
    )
}

/// The rows of `needs` of `taken`, the set the evaluation at `evaluated_at_unix_ms` gave (`current`
/// whether it is the set of the records and tables now), the items named from `tables`, the
/// accepted tables in force: the `set` row, the `pool` rows, the `note` rows. Workflow #522
/// BOOK-B5-3: the `set` row says the pools whose holding came from the book exactly when the page
/// asks for it (`with_book`).
pub(crate) fn needs_rows(
    evaluated_at_unix_ms: u64,
    taken: &InstanceNeedsTaken,
    current: bool,
    tables: Option<&StandardPackGoalTables>,
    with_book: bool,
) -> Vec<GoalPageRow> {
    let set = &taken.set;
    let mut rows = vec![GoalPageRow::Set {
        evaluated_at_unix_ms,
        identity: set.identity().to_owned(),
        tables_sha256: set.tables_sha256().map(str::to_owned),
        records_set_at_unix_ms: set.records_observed_at_unix_ms(),
        fresh_until_unix_ms: set.fresh_until_unix_ms(),
        current,
        booked_pools: with_book.then(|| booked_pools_of(taken)),
    }];
    for (pool_id, need) in set.pools() {
        let goal = taken.goals.iter().find(|goal| goal.pool_id == *pool_id);
        let lifted = goal.map(|goal| goal.lifted.as_slice()).unwrap_or_default();
        let (kind, made) = kind_of(need.kind);
        rows.push(GoalPageRow::Pool {
            pool_id: pool_id.clone(),
            item: tables
                .and_then(|tables| {
                    tables
                        .items
                        .iter()
                        .find(|item| item.pool.as_deref() == Some(pool_id.as_str()))
                })
                .map(|item| item.name.clone()),
            kind,
            need: need.need,
            made,
            goal: goal.map(|goal| goal_of(&goal.numbers)),
            lifted: lifted.iter().take(MAX_GOAL_PAGE_LIFTED).cloned().collect(),
            lifted_total: u32::try_from(lifted.len()).unwrap_or(u32::MAX),
        });
    }
    rows.extend(set.notes().iter().map(note_row));
    rows
}

/// Workflow #522 BOOK-B5-3: the pools whose holding the evaluation that gave `taken` took from the
/// instance's resource book, each once, in the order of the `pool` rows: those the taking apart of the
/// needs read (`InstanceRecordNeeds::booked_pools`), a recipe's items among them, and those whose
/// goal's holding is one (`GoalNeedTaken::held_by_book`).
fn booked_pools_of(taken: &InstanceNeedsTaken) -> Vec<String> {
    let mut pools = taken.set.booked_pools().clone();
    pools.extend(
        taken
            .goals
            .iter()
            .filter(|goal| goal.held_by_book)
            .map(|goal| goal.pool_id.clone()),
    );
    pools.into_iter().collect()
}

/// The rows of `items` of `taken`: each item of `tables` (in file order) whose pool is a pool of
/// the set or that a note of the set names, with its name, its pool and whether it has a recipe.
/// None without accepted tables.
pub(crate) fn item_rows(
    taken: &InstanceNeedsTaken,
    tables: Option<&StandardPackGoalTables>,
) -> Vec<GoalPageRow> {
    let Some(tables) = tables else {
        return Vec::new();
    };
    let set = &taken.set;
    let noted = set
        .notes()
        .iter()
        .filter_map(|note| match note {
            RecordNeedsNote::HoldingUnknown { item, .. }
            | RecordNeedsNote::HoldingUnread { item, .. }
            | RecordNeedsNote::ItemUnweighed { item, .. } => Some(item.as_str()),
            _ => None,
        })
        .collect::<BTreeSet<_>>();
    tables
        .items
        .iter()
        .filter(|item| {
            noted.contains(item.name.as_str())
                || item
                    .pool
                    .as_ref()
                    .is_some_and(|pool| set.pools().contains_key(pool))
        })
        .map(|item| GoalPageRow::Item {
            item: item.name.clone(),
            name: named(tables.names.item(&item.name)),
            pool: item.pool.clone(),
            recipe: item.recipe.is_some(),
        })
        .collect()
}

/// The rows of `lines`: each target of `stored`, the instance's stored record, in its order, whose
/// pool `catalog` resolves for `instance` to one that writes `spend_line`
/// (`actingcommand_policy::line_pool_of`): its id, its pool as stored, the first `resource` entry of
/// `declaration` on that pool, and its `at_least`, the line. Fix round 1: where `judged`, the lines
/// the last evaluation judged on the instance (by catalogue pool id), holds the target's pool at
/// the same amount, the tasks it pressed below it (at most [`MAX_GOAL_PAGE_LIFTED`], in catalogue
/// order) and how many; elsewhere (a line stored or set again since, one not in effect then, no
/// evaluation yet) neither.
pub(crate) fn line_rows(
    catalog: &CompiledCatalog,
    instance: &InstanceSnapshot,
    stored: &StoredGoalRecord,
    declaration: Option<&StandardPackGoals>,
    judged: &BTreeMap<String, LineJudged>,
) -> Vec<GoalPageRow> {
    stored
        .targets()
        .into_iter()
        .filter_map(|line| {
            let pool_id = &line_pool_of(catalog, &line.target.resource, instance)?.id;
            let TargetCondition::AtLeast { amount } = line.target.condition;
            let entry = declaration
                .into_iter()
                .flat_map(|declared| declared.entries.iter())
                .find(|goal| {
                    matches!(&goal.kind, DeclaredGoalKind::Resource { pool, .. }
                        if *pool == line.target.resource)
                })
                .map(|goal| goal.name.clone());
            let pressed = judged
                .get(pool_id)
                .filter(|kept| kept.at_least == amount)
                .map(|kept| kept.pressed.as_slice());
            Some(GoalPageRow::Line {
                target_id: line.target.id.clone(),
                pool: line.target.resource.clone(),
                entry,
                at_least: amount,
                pressed: pressed
                    .map(|tasks| tasks.iter().take(MAX_GOAL_PAGE_LIFTED).cloned().collect()),
                pressed_total: pressed.map(|tasks| u32::try_from(tasks.len()).unwrap_or(u32::MAX)),
            })
        })
        .collect()
}

/// The digest a cursor of `lines` carries: of each line row's id, pool, entry and amount, in order
/// (fix round 1: not its pressed tasks, which are those of the evaluation that answers each page).
fn lines_digest(rows: &[GoalPageRow]) -> String {
    let mut digest = GoalPageDigest::new();
    for row in rows {
        if let GoalPageRow::Line {
            target_id,
            pool,
            entry,
            at_least,
            ..
        } = row
        {
            digest.text(target_id);
            digest.text(pool);
            match entry {
                Some(entry) => {
                    digest.tag(1);
                    digest.text(entry);
                }
                None => digest.tag(0),
            }
            digest.number(*at_least);
        }
    }
    digest.finish()
}

/// The word of a pool's need's kind, with the made part of `making`.
fn kind_of(kind: PoolNeedKind) -> (GoalNeedKind, Option<u64>) {
    match kind {
        PoolNeedKind::Lands => (GoalNeedKind::Lands, None),
        PoolNeedKind::Covered => (GoalNeedKind::Covered, None),
        PoolNeedKind::Unsplit => (GoalNeedKind::Unsplit, None),
        PoolNeedKind::Making { made } => (GoalNeedKind::Making, Some(made)),
    }
}

/// A goal's `goal_records_need` numbers as the page says them.
fn goal_of(numbers: &NeedNumbers) -> GoalNeedGoal {
    let (held, to_characters, gap, pending) = match numbers.held {
        Ok(known) => (
            Some(known.held),
            Some(known.to_characters),
            Some(known.gap),
            None,
        ),
        Err(why) => (None, None, None, Some(pending_of(why))),
    };
    GoalNeedGoal {
        needed: numbers.needed,
        made: numbers.made,
        stock: numbers.stock,
        held,
        to_characters,
        gap,
        pending,
    }
}

/// The page's word of why a goal's holding is not known.
fn pending_of(why: NeedPending) -> GoalNeedPending {
    match why {
        NeedPending::Observation(ResourceTargetPendingReason::Missing) => GoalNeedPending::Missing,
        NeedPending::Observation(ResourceTargetPendingReason::Expired) => GoalNeedPending::Expired,
        NeedPending::Observation(ResourceTargetPendingReason::LowConfidence) => {
            GoalNeedPending::LowConfidence
        }
        NeedPending::Observation(ResourceTargetPendingReason::InvalidValue) => {
            GoalNeedPending::InvalidValue
        }
        NeedPending::Unresolved => GoalNeedPending::Unresolved,
    }
}

/// What a `note` row names besides its code.
#[derive(Default)]
struct NoteNames {
    entry: Option<String>,
    key: Option<String>,
    column: Option<String>,
    fact_key: Option<String>,
    reading: Option<String>,
    goal_problem: Option<String>,
    item: Option<String>,
    pool_id: Option<String>,
    condition: Option<String>,
    need: Option<u64>,
}

impl NoteNames {
    /// The names of a note of the stored record `record`.
    fn of(record: &RecordRef) -> Self {
        Self {
            entry: Some(record.entry.clone()),
            key: Some(record.key.clone()),
            ..Self::default()
        }
    }
}

/// The `note` row of `note`: the code the decisions say it with (`RecordNeedsNote::code`, the
/// policy crate's one mapping, fix round 1) and what it names, its `unknown_reason` the token its
/// reason carries (`RecordNeedsNote::reason_token`).
fn note_row(note: &RecordNeedsNote) -> GoalPageRow {
    let names = match note {
        RecordNeedsNote::NotApplied { record, problem } => NoteNames {
            goal_problem: Some(problem.as_str().to_owned()),
            ..record.as_ref().map(NoteNames::of).unwrap_or_default()
        },
        RecordNeedsNote::NotHeld { record } => NoteNames::of(record),
        RecordNeedsNote::ProgressUnknown {
            record,
            column,
            fact_key,
            ..
        } => NoteNames {
            column: column.clone(),
            fact_key: Some(fact_key.clone()),
            ..NoteNames::of(record)
        },
        RecordNeedsNote::RowMissing {
            record,
            column,
            fact_key,
        } => NoteNames {
            column: Some(column.clone()),
            fact_key: Some(fact_key.clone()),
            ..NoteNames::of(record)
        },
        RecordNeedsNote::ReadingMissing {
            record,
            column,
            fact_key,
            reading,
        } => NoteNames {
            column: Some(column.clone()),
            fact_key: Some(fact_key.clone()),
            reading: Some(reading.clone()),
            ..NoteNames::of(record)
        },
        RecordNeedsNote::PositionUnknown { record, column } => NoteNames {
            column: Some(column.clone()),
            ..NoteNames::of(record)
        },
        RecordNeedsNote::HoldingUnknown { item, pool_id, .. }
        | RecordNeedsNote::HoldingUnread { item, pool_id } => NoteNames {
            item: Some(item.clone()),
            pool_id: Some(pool_id.clone()),
            ..NoteNames::default()
        },
        RecordNeedsNote::ItemUnweighed { item, need } => NoteNames {
            item: Some(item.clone()),
            need: Some(*need),
            ..NoteNames::default()
        },
        RecordNeedsNote::Condition {
            record,
            column,
            condition,
        } => NoteNames {
            column: Some(column.clone()),
            condition: Some(condition.clone()),
            ..NoteNames::of(record)
        },
    };
    GoalPageRow::Note {
        code: CodeStr::from(note.code().code()),
        entry: names.entry,
        key: names.key,
        column: names.column,
        fact_key: names.fact_key,
        reading: names.reading,
        unknown_word: note.reason_token().map(str::to_owned),
        goal_problem: names.goal_problem,
        item: names.item,
        pool_id: names.pool_id,
        condition: names.condition,
        need: names.need,
    }
}
